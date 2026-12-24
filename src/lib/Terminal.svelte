<script lang="ts">
  import { call, subscribe } from "./rpc";
  import {
    copyText,
    hasClipboardImage,
    imageRef,
    pasteImage,
    pasteText,
  } from "./clip";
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

  /** Alt+V as the pty sees it: the escape byte, then the key. Built rather
   *  than written as a literal, which is an invisible character in the
   *  source and does not survive every editor. */
  const ALT_V = String.fromCharCode(0x1b) + "v";

  /** A `claude attach` pane rather than a plain shell — the escape sequence
   *  for an image paste means something only to the TUI. */
  const attached = $derived(!(shell || !target));

  /** Full window instead of the panel's own height. Not persisted: a panel
   *  blown up to read one thing should not come back that way next time. */
  let maximized = $state(false);

  /** Hand the mouse to selection instead of to the session.
   *
   *  `claude attach` turns on mouse reporting, and from then on every press
   *  inside the screen is reported to the TUI: the drag that would have
   *  selected a line never reaches xterm, nothing is ever selected, and
   *  Ctrl+C — which copies a selection and interrupts the session when there
   *  is none — interrupts the session. That is the whole of the copy problem
   *  in an attached panel, and no amount of work on the clipboard touches it.
   *
   *  xterm has one override: it leaves a press alone and lets it select while
   *  Shift is held. There is no option for it, only that test, so this is the
   *  flag that makes the panel hold Shift down. Not persisted, like
   *  maximized: it is a thing you turn on to grab a line, not a mode to live
   *  in — the session gets no clicks and no scroll while it is on. */
  let selecting = $state(false);
  let panel: HTMLElement | undefined = $state();

  /** Clicking away hides the panel, when the preference says so.
   *
   *  Pointerdown rather than click: the panel is gone before the click lands,
   *  so the button or row underneath still gets it. Capture, so a handler
   *  that stops propagation cannot leave the panel open. Maximized is exempt
   *  — it covers the window, there is no outside to click. */
  $effect(() => {
    if (!prefs.termAutoHide || maximized) return;
    const away = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (!panel || !target || panel.contains(target)) return;
      onclose?.();
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });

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

  /** The live terminal, for the header's copy button. Null between panels. */
  let view = $state<Terminal | null>(null);
  /** Flashed on the button instead of an error line: copying is not the kind
   *  of thing that needs a report when it works. */
  let copied = $state(false);
  let flash: ReturnType<typeof setTimeout> | undefined;

  /** Whether anything is selected, for the button to go by. Kept as state
   *  rather than asked of the terminal on each render: a selection is made
   *  with the mouse, which is not something the markup re-reads on its own. */
  let hasSelection = $state(false);

  /** The selection, and nothing else.
   *
   *  The reason there is a button at all: `claude attach` turns on mouse
   *  reporting, so a drag over the screen goes to the TUI and never becomes a
   *  selection — and with nothing selected there is nothing for Ctrl+C to
   *  copy. Select mode is the way back to an ordinary drag, and this is the
   *  same copy for anyone who would rather press a button than a chord. */
  function copySelection() {
    const term = view;
    if (!term) return;
    const text = term.getSelection();
    if (!text) return;
    void copyText(text)
      .then(() => {
        copied = true;
        clearTimeout(flash);
        flash = setTimeout(() => (copied = false), 1200);
      })
      .catch((err) => {
        detail = String(err);
      });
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
    let disposed = false;
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(holder);
    fit.fit();
    view = term;
    // What the Copy button is enabled by. `clearSelection` fires this too, so
    // the button goes back out after a copy that dropped the selection.
    term.onSelectionChange(() => {
      hasSelection = term.hasSelection();
    });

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
        e.preventDefault();
        return false;
      }
      if (pressed === "v") {
        // Returning false only stops xterm from writing the key; the
        // browser's own paste still fires on the hidden textarea and xterm
        // pastes it a second time. Cancelling the key leaves ours the only
        // paste.
        e.preventDefault();
        void paste(term);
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
    // session is told to resize on every frame. One fit per frame, and the
    // session is told only when the grid it yields has actually changed.
    let frame = 0;
    let lastBox = "";
    let lastGrid = `${term.cols}x${term.rows}`;

    /** Measure again and tell the session, if the grid moved.
     *
     *  The grid is the only thing that matters to the far end: a pty on a
     *  different number of rows than the screen showing it is exactly what
     *  makes a TUI's redraw tear and scroll away, and it is why resizing the
     *  panel by hand puts it right — the resize is what finally agrees the
     *  two numbers. */
    const refit = () => {
      if (disposed || !holder) return;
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
    };

    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        refit();
      });
    };

    const observer = new ResizeObserver((entries) => {
      const box = entries[0]?.contentRect;
      const seen = box ? `${Math.round(box.width)}x${Math.round(box.height)}` : "";
      if (seen === lastBox) return;
      lastBox = seen;
      schedule();
    });
    observer.observe(holder);

    // The cell can change size while the box does not, and then the observer
    // never fires: the mono font arrives after the first paint, and a zoom
    // changes every metric at once. Both leave the pty on a grid measured
    // against the wrong cell — the drifting, scrolling screen that only a
    // manual resize fixed. These are the two moments to measure again.
    const fontsReady = (document as Document & { fonts?: FontFaceSet }).fonts;
    void fontsReady?.ready.then(schedule).catch(() => {});
    const media = window.matchMedia(
      `(resolution: ${window.devicePixelRatio}dppx)`,
    );
    media.addEventListener("change", schedule);

    // Bound here rather than in the markup: the screen belongs to xterm,
    // which gives its own elements their roles, and a handler on the div it
    // is mounted in would only ask for one of our own.
    const onRightClick = (e: MouseEvent) => rightClick(e, term);
    holder.addEventListener("contextmenu", onRightClick);

    // Select mode, as xterm has to be told about it: the only thing that
    // stops a press being reported to the session is `event.shiftKey`, so the
    // press arrives carrying it.
    //
    // The flag is written onto the event rather than re-dispatched as a copy:
    // `shiftKey` is a getter on the prototype, an own property shadows it,
    // and xterm then reads exactly the event the user generated with the one
    // answer changed. A synthetic copy would have to be dispatched at the
    // same target and would arrive here again.
    //
    // Capture, on the holder: xterm's own listener is on a descendant, so
    // this runs first. Mousedown alone is enough — it is the press that
    // decides whether the drag belongs to the session or to the selection,
    // and xterm's own move and release handlers never consult Shift again.
    const onMouseDown = (e: MouseEvent) => {
      if (!selecting || e.shiftKey) return;
      try {
        Object.defineProperty(e, "shiftKey", {
          value: true,
          configurable: true,
        });
      } catch {
        // A webview that will not let the property be shadowed leaves the
        // panel exactly as it was before select mode existed.
      }
    };
    holder.addEventListener("mousedown", onMouseDown, true);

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
      view = null;
      hasSelection = false;
      clearTimeout(flash);
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      media.removeEventListener("change", schedule);
      holder?.removeEventListener("contextmenu", onRightClick);
      holder?.removeEventListener("mousedown", onMouseDown, true);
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
    // Maximized, the panel's height is the window's: trimming it would only
    // rewrite the height the grip is holding for the trip back.
    if (!holder || dragging || maximized || rows < 1) return;
    const row = holder.querySelector(".xterm-rows")?.firstElementChild;
    const cell = row?.getBoundingClientRect().height ?? 0;
    if (cell < 2) return;
    const slack = Math.floor(holder.clientHeight - rows * cell);
    if (slack < 1) return;
    setHeight(height - slack);
    persist();
  }

  /** One paste for both ways in — Ctrl+V and the right button.
   *
   *  The image is tried first: a clipboard that holds one holds no text worth
   *  pasting, and an image cannot travel through a pty as bytes.
   *
   *  Attached to Claude Code, the key is simply handed on as Alt+V — the
   *  TUI's own "paste the clipboard's image", which puts a real `[Image #1]`
   *  in the prompt instead of a path the model has to be told to read. The
   *  spooled PNG is the fallback for a plain shell, where Alt+V means
   *  nothing. */
  async function paste(term: Terminal) {
    try {
      // Text first, and not only because it is the common case: a copy out of
      // Excel, Word or a chat window leaves a bitmap on the clipboard beside
      // the text, and asking about the image first sent every one of those
      // pastes down the image path — the text the user had actually selected
      // never arrived. Whatever can be typed is what a terminal paste means.
      //
      // `paste` rather than `write`: it respects bracketed paste mode, which
      // is how Claude Code tells a pasted block from typing.
      const text = await pasteText();
      if (text) {
        term.paste(text);
        return;
      }
      if (attached && (await hasClipboardImage())) {
        // Written straight to the pty: `term.paste` would wrap it in a
        // bracketed paste, and this is a keypress, not pasted text.
        await call("terminal_write", { key: sessionKey, data: ALT_V });
        return;
      }
      const image = attached ? "" : await pasteImage();
      if (image) term.paste(imageRef(image));
    } catch (err) {
      detail = String(err);
    }
  }

  /** Right-click pastes, as it does in the Windows console — and with the
   *  image path that makes a screenshot pasteable at all. A live selection
   *  copies instead, so the two buttons together are copy-then-paste without
   *  a menu. */
  function rightClick(e: MouseEvent, term: Terminal) {
    e.preventDefault();
    const selected = term.getSelection();
    if (selected) {
      void copyText(selected).catch((err) => {
        detail = String(err);
      });
      term.clearSelection();
      return;
    }
    void paste(term);
  }

  async function detach() {
    await call("terminal_close", { key: sessionKey }).catch(() => {});
    onclose?.();
  }
</script>

<section
  class="term"
  class:maximized
  bind:this={panel}
  style:height={maximized ? undefined : `${height}px`}
>
  <!-- The grip is the whole resize affordance: pointer for the mouse, arrow
       keys for everyone else. Nothing to resize once the panel owns the
       window. -->
  <button
    type="button"
    class="grip"
    hidden={maximized}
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
    <button
      onclick={copySelection}
      disabled={!hasSelection}
      title={t(hasSelection ? "term.copyHint" : "term.copyNothingHint")}
    >
      {copied ? t("term.copied") : t("term.copy")}
    </button>
    <button
      class:on={selecting}
      onclick={() => (selecting = !selecting)}
      title={t(selecting ? "term.selectOnHint" : "term.selectHint")}
      aria-pressed={selecting}
    >
      {t("term.select")}
    </button>
    <button onclick={detach} title={t("term.detachHint")}>
      {t("term.detach")}
    </button>
    <button onclick={() => onclose?.()} title={t("term.hideHint")}>
      {t("term.hide")}
    </button>
    <button
      onclick={() => (maximized = !maximized)}
      title={t(maximized ? "term.restoreHint" : "term.maxHint")}
      aria-pressed={maximized}
    >
      {t(maximized ? "term.restore" : "term.max")}
    </button>
  </header>
  <div class="screen" class:selecting bind:this={holder}></div>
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

  /* Over the table rather than squeezing it: the layout the panel came from
     is left exactly as it was for the trip back. */
  .term.maximized {
    position: fixed;
    inset: 0;
    z-index: 40;
    height: auto;
    max-height: none;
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

  button:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  /* Copy with nothing selected: the button says so rather than going away,
     because it is the answer to "where did Copy go" either way. */
  button:disabled {
    color: var(--text-faint);
    border-color: var(--border);
    cursor: default;
  }

  /* Select mode is a mode: it has to be visible that the session is not
     getting the mouse, or a click that does nothing reads as a hang. */
  button.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--bg);
  }

  .screen {
    flex: 1;
    min-height: 0;
    padding: 6px 8px;
    overflow: hidden;
  }

  /* The I-beam says the same thing as the lit button, where the pointer
     already is. xterm paints its own cursor on the rows, so the override has
     to reach them. */
  .screen.selecting,
  .screen.selecting :global(.xterm-screen) {
    cursor: text;
  }
</style>
