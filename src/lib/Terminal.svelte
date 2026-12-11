<script lang="ts">
  import { call, subscribe } from "./rpc";
  import { copyText, pasteText } from "./clip";
  import { t } from "./i18n";
  import { clampTermHeight, persist, prefs, TERM_MIN } from "./prefs.svelte";
  import { Terminal } from "@xterm/xterm";
  import { FitAddon } from "@xterm/addon-fit";
  import "@xterm/xterm/css/xterm.css";

  interface Props {
    /** The pty's key on the Rust side: the session's job id where it has
     *  one, because `/clear` gives a session a new session id and the pty
     *  must outlive that. */
    sessionKey: string;
    /** The short job id `claude attach` takes. */
    target?: string | null;
    cwd?: string | null;
    /** A plain shell instead of `claude attach` — the escape hatch. */
    shell?: boolean;
    onclose?: () => void;
  }

  let {
    sessionKey,
    target = null,
    cwd = null,
    shell = false,
    onclose,
  }: Props = $props();

  /** Stored in the preferences, so the panel comes back the size it was left.
   *  Re-clamped on every read: the window may have been shrunk since. */
  const height = $derived(clampTermHeight(prefs.termHeight));
  let dragging = $state(false);

  function startDrag(e: PointerEvent) {
    const start = e.clientY;
    const from = height;
    const grip = e.currentTarget as HTMLElement;
    // Capture on the grip: the pointer leaves it the moment the panel follows,
    // and a drag that loses its target would stick.
    grip.setPointerCapture(e.pointerId);
    dragging = true;

    const move = (ev: PointerEvent) => setHeight(from + (start - ev.clientY));
    const done = () => {
      dragging = false;
      grip.releasePointerCapture(e.pointerId);
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", done);
      grip.removeEventListener("pointercancel", done);
      persist();
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", done);
    grip.addEventListener("pointercancel", done);
    e.preventDefault();
  }

  function gripKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 64 : 16;
    if (e.key === "ArrowUp") setHeight(height + step);
    else if (e.key === "ArrowDown") setHeight(height - step);
    else if (e.key === "Home") setHeight(TERM_MIN);
    else return;
    e.preventDefault();
    persist();
  }

  /** Written straight to the preferences: the fit addon follows through the
   *  resize observer already watching the screen. */
  function setHeight(px: number) {
    prefs.termHeight = clampTermHeight(px);
  }

  let holder: HTMLDivElement | undefined = $state();
  let status = $state<"starting" | "live" | "exited" | "failed">("starting");
  /** Fixed when the pty opens: the row can disappear under us — a stopped
   *  session leaves the list — and the header must not change its story. */
  let label = $state("");
  let detail = $state<string | null>(null);

  /** xterm needs concrete colours, so the theme is read off the document. */
  function palette() {
    const css = getComputedStyle(document.documentElement);
    const v = (name: string, fallback: string) =>
      css.getPropertyValue(name).trim() || fallback;
    return {
      background: v("--bg-raised", "#1c1c1a"),
      foreground: v("--text", "#f0efec"),
      cursor: v("--accent", "#a5a0ff"),
      selectionBackground: v("--bg-hover", "#262623"),
    };
  }

  $effect(() => {
    // Re-keying is a new terminal: capture the key this run belongs to, so a
    // late event from the previous pty cannot write into the new one.
    const key = sessionKey;
    const attachTo = target;
    const useShell = shell || !target;
    label = t(useShell ? "term.shell" : "term.attach");
    if (!holder) return;

    const term = new Terminal({
      fontFamily:
        getComputedStyle(document.documentElement)
          .getPropertyValue("--font-mono")
          .trim() || "monospace",
      fontSize: 12,
      cursorBlink: true,
      scrollback: 5000,
      allowProposedApi: true,
      theme: palette(),
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(holder);
    fit.fit();

    // Copy and paste, which xterm leaves to the embedder.
    //
    // Ctrl+C is the one key that cannot simply be reassigned: in a terminal it
    // is the interrupt, and a session that cannot be interrupted is worse than
    // one that cannot copy. So the selection decides — text selected means
    // copy, nothing selected means SIGINT — which is what every other
    // terminal on Windows does. Ctrl+Shift+C always copies, for the case where
    // a selection is live but the interrupt is what is wanted.
    term.attachCustomKeyEventHandler((e) => {
      if (e.type !== "keydown" || !e.ctrlKey || e.altKey || e.metaKey) {
        return true;
      }
      const pressed = e.key.toLowerCase();
      if (pressed === "c" && (e.shiftKey || term.hasSelection())) {
        const text = term.getSelection();
        if (!text && !e.shiftKey) return true;
        void copyText(text).catch((err) => {
          detail = String(err);
        });
        // Dropping the selection is what makes a following Ctrl+C an
        // interrupt again, instead of a second copy of the same text.
        term.clearSelection();
        return false;
      }
      if (pressed === "v") {
        void pasteText()
          .then((text) => {
            // `paste` rather than `write`: it respects bracketed paste mode,
            // which is how Claude Code tells a pasted block from typing.
            if (text) term.paste(text);
          })
          .catch((err) => {
            detail = String(err);
          });
        return false;
      }
      return true;
    });

    term.onData((data) => {
      call("terminal_write", { key, data }).catch((e) => {
        detail = String(e);
      });
    });

    // A fit changes the canvas inside the box being observed, so an
    // unguarded observer re-measures its own work: the panel twitches and the
    // session is told to resize on every frame. One fit per frame, and only
    // when the box or the grid it yields has actually changed.
    let frame = 0;
    let lastBox = "";
    let lastGrid = "";
    const observer = new ResizeObserver((entries) => {
      const box = entries[0]?.contentRect;
      const seen = box ? `${Math.round(box.width)}x${Math.round(box.height)}` : "";
      if (seen === lastBox) return;
      lastBox = seen;
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        try {
          fit.fit();
        } catch {
          // The panel can be measured mid-collapse, where a fit is meaningless.
          return;
        }
        snap(term.rows);
        const grid = `${term.cols}x${term.rows}`;
        if (grid === lastGrid) return;
        lastGrid = grid;
        call("terminal_resize", { key, cols: term.cols, rows: term.rows }).catch(
          () => {},
        );
      });
    });
    observer.observe(holder);

    let disposed = false;
    const unlisteners: (() => void)[] = [];

    (async () => {
      // Listeners before the spawn: the first frame of a TUI arrives at once,
      // and a dropped frame leaves the screen half-drawn.
      unlisteners.push(
        await subscribe<{ key: string; data: string }>("pty-output", (e) => {
          if (e.key === key && !disposed) term.write(e.data);
        }),
      );
      unlisteners.push(
        await subscribe<{ key: string; code: number | null }>("pty-exit", (e) => {
          if (e.key !== key || disposed) return;
          status = "exited";
          detail =
            e.code === 0 || e.code == null
              ? null
              : t("term.exitCode", { code: e.code });
          term.write(`\r\n\x1b[2m${t("term.detached")}\x1b[0m\r\n`);
        }),
      );

      try {
        await call<boolean>(
          useShell ? "terminal_open_shell" : "terminal_open",
          {
            key,
            target: attachTo,
            cwd,
            cols: term.cols,
            rows: term.rows,
          },
        );
        if (!disposed) status = "live";
      } catch (e) {
        if (!disposed) {
          status = "failed";
          detail = String(e);
        }
      }
    })();

    return () => {
      disposed = true;
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      unlisteners.forEach((off) => off());
      term.dispose();
      // The pty is deliberately left running: closing the panel should not
      // kill the session. `terminal_close` is the explicit kill.
    };
  });

  /** Trim the panel to a whole number of text rows.
   *
   *  Whatever is left over after `rows x cellHeight` has to go somewhere, and
   *  xterm puts it below the text while the screen is still filling and above
   *  it once the text reaches the bottom. The block of output therefore hops
   *  by that sliver — a few pixels, but every time the session prints — which
   *  is the movement seen while typing or watching a session. With no sliver
   *  there is nothing to hop by. */
  function snap(rows: number): void {
    if (!holder || dragging || rows < 1) return;
    const row = holder.querySelector(".xterm-rows")?.firstElementChild;
    const cell = row?.getBoundingClientRect().height ?? 0;
    if (cell < 2) return;
    const slack = Math.floor(holder.clientHeight - rows * cell);
    if (slack < 1) return;
    setHeight(height - slack);
    persist();
  }

  async function detach() {
    await call("terminal_close", { key: sessionKey }).catch(() => {});
    onclose?.();
  }
</script>

<section class="term" style:height="{height}px">
  <!-- The grip is the whole resize affordance: pointer for the mouse, arrow
       keys for everyone else. -->
  <button
    type="button"
    class="grip"
    class:dragging
    aria-label={t("term.resize")}
    title={t("term.resize")}
    onpointerdown={startDrag}
    onkeydown={gripKey}
  ></button>
  <header>
    <span class="label">{label}</span>
    <code>{sessionKey.slice(0, 8)}</code>
    <span class="status" data-status={status}>{t(`term.${status}`)}</span>
    {#if detail}<span class="detail">{detail}</span>{/if}
    <span class="spacer"></span>
    <button onclick={detach} title={t("term.detachHint")}>
      {t("term.detach")}
    </button>
    <button onclick={() => onclose?.()} title={t("term.hideHint")}>
      {t("term.hide")}
    </button>
  </header>
  <div class="screen" bind:this={holder}></div>
</section>

<style>
  .term {
    display: flex;
    flex-direction: column;
    flex: none;
    min-height: 0;
    /* A window shrunk below the stored height caps the panel here rather than
       rewriting what the user dragged. */
    max-height: calc(100vh - 180px);
    background: var(--bg-raised);
  }

  /* Thin to look at, tall enough to hit: the border is drawn inside it so the
     panel edge and the handle are the same line. */
  .grip {
    flex: none;
    width: 100%;
    padding: 0;
    height: 7px;
    margin-bottom: -1px;
    border-top: 1px solid var(--border-strong);
    background: transparent;
    cursor: ns-resize;
    touch-action: none;
  }

  .grip:hover,
  .grip:focus-visible,
  .grip.dragging {
    background: var(--accent);
    border-top-color: var(--accent);
    outline: none;
  }

  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-dim);
  }

  .label {
    font-weight: 600;
    color: var(--text);
  }

  code {
    font-family: var(--font-mono);
    color: var(--text-faint);
  }

  .status {
    text-transform: uppercase;
    letter-spacing: 0.04em;
    font-size: 10px;
  }

  .status[data-status="live"] {
    color: var(--state-working);
  }

  .status[data-status="failed"] {
    color: var(--state-permission);
  }

  .detail {
    color: var(--state-permission);
    font-family: var(--font-mono);
  }

  .spacer {
    flex: 1;
  }

  button {
    font: inherit;
    padding: 2px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }

  button:hover {
    background: var(--bg-hover);
  }

  .screen {
    flex: 1;
    min-height: 0;
    padding: 6px 8px;
    overflow: hidden;
  }
</style>
