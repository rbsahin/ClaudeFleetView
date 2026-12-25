<script lang="ts">
  import { call, isRemote, subscribe } from "./rpc";
  import {
    copyText,
    hasClipboardImage,
    imageRef,
    pasteImage,
    pasteText,
  } from "./clip";
  import { t } from "./i18n";
  import { pickFiles } from "./pick";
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
   *  flag that makes the panel hold Shift down. Reachable from the right-click
   *  menu, and only while the input line is off — with the line on, the panel
   *  holds Shift down the whole time. Not persisted, like maximized: it is a
   *  thing you turn on to grab a line, not a mode to live in. */
  let selecting = $state(false);

  /** Whether the mouse belongs to the panel rather than to the session right
   *  now. The input line implies it: with typing moved out of the screen
   *  there is nothing left for a press inside it to do but select, which is
   *  the whole reason the line exists. `selecting` is the manual switch for
   *  when the line is off. */
  const selectMouse = $derived(prefs.termInputBar || selecting);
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

  /** The live terminal, for the menu and the input line to act on. Null
   *  between panels. */
  let view = $state<Terminal | null>(null);
  /** Flashed in the header instead of an error line: copying is not the kind
   *  of thing that needs a report when it works. */
  let copied = $state(false);
  let flash: ReturnType<typeof setTimeout> | undefined;

  /** To the clipboard, with the flash. False when there was nothing to copy,
   *  which is what lets the input line's Ctrl+C fall through to the
   *  interrupt. */
  function copyNow(text: string): boolean {
    if (!text) return false;
    void copyText(text)
      .then(() => {
        copied = true;
        clearTimeout(flash);
        flash = setTimeout(() => (copied = false), 1200);
      })
      .catch((err) => {
        detail = String(err);
      });
    return true;
  }

  /** The screen's selection, and nothing else. */
  function copySelection(): boolean {
    return copyNow(view?.getSelection() ?? "");
  }

  /** A few bytes straight to the pty. Everything the input line and the menu
   *  send goes through here. */
  function write(data: string) {
    if (!data) return;
    call("terminal_write", { key: sessionKey, data }).catch((e) => {
      detail = String(e);
    });
  }

  const ESC = String.fromCharCode(0x1b);

  /** Keys with no character of their own, as the pty wants them. The input
   *  line forwards these while the box is empty: a TUI's menus are driven
   *  with the arrows and Esc, and a box sitting in front of the screen that
   *  swallowed them would make the session unreachable. */
  const KEYS: Record<string, string> = {
    Escape: ESC,
    Tab: "\t",
    ArrowUp: ESC + "[A",
    ArrowDown: ESC + "[B",
    ArrowRight: ESC + "[C",
    ArrowLeft: ESC + "[D",
    Home: ESC + "[H",
    End: ESC + "[F",
    PageUp: ESC + "[5~",
    PageDown: ESC + "[6~",
  };

  // ---- the right-click menu --------------------------------------------

  /** Where the menu is open, in client coordinates, and what Copy would take;
   *  null is closed. */
  let menu = $state<{ x: number; y: number; text: string } | null>(null);
  let menuEl: HTMLElement | undefined = $state();

  /** Copy's text is decided when the menu opens, not when Copy is clicked:
   *  the box's own selection first — a right-click over the input line is
   *  about what is in it — and the screen's otherwise. Captured here because
   *  there is only one moment at which both are still true. */
  function openMenu(e: MouseEvent) {
    e.preventDefault();
    const box = input;
    const inBox = !!box && box.contains(e.target as Node);
    const mine =
      inBox && box.selectionStart !== box.selectionEnd
        ? box.value.slice(box.selectionStart, box.selectionEnd)
        : "";
    menu = {
      x: e.clientX,
      y: e.clientY,
      text: mine || view?.getSelection() || "",
    };
  }

  /** Run an item, then close. Every item goes through here, so none of them
   *  has to remember to put the menu away or to give the box its focus back —
   *  and running first leaves `menu` there for an item that reads what was
   *  captured when it opened. */
  function pick(run: () => void) {
    run();
    menu = null;
    if (prefs.termInputBar) input?.focus();
  }

  /** Closed by anything that is not the menu: a press elsewhere, Escape, the
   *  window losing focus. Capture on the press, so a handler that stops
   *  propagation cannot leave it stuck open. */
  $effect(() => {
    if (!menu) return;
    const away = (e: Event) => {
      const node = e.target as Node | null;
      if (node && menuEl?.contains(node)) return;
      menu = null;
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") menu = null;
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("blur", away);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("blur", away);
    };
  });

  /** Kept inside the window: a right-click near the bottom or the right edge
   *  would otherwise open a menu half off screen. The measurement is of the
   *  menu already in the document — the first frame is drawn from the
   *  fallbacks, which are the size it actually comes out at. */
  const menuPos = $derived.by(() => {
    if (!menu) return { left: 0, top: 0 };
    const w = menuEl?.offsetWidth || 190;
    const h = menuEl?.offsetHeight || 190;
    return {
      left: Math.max(4, Math.min(menu.x, window.innerWidth - w - 4)),
      top: Math.max(4, Math.min(menu.y, window.innerHeight - h - 4)),
    };
  });

  // ---- the input line ---------------------------------------------------

  let input: HTMLTextAreaElement | undefined = $state();
  let draft = $state("");

  /** The line takes the focus as soon as the panel has one: the panel is
   *  opened to say something to a session, and a box you have to click first
   *  is a box that loses the first thing you type. */
  $effect(() => {
    input?.focus();
  });

  /** What this panel has sent, newest last, for Alt+Up to walk back through.
   *  Panel-lived rather than stored: a terminal you have closed is a
   *  conversation you have left, and the session keeps its own history. */
  let sent = $state<string[]>([]);
  /** How far back through `sent` the box is; its length means "not walking",
   *  which is the box's own draft. */
  let back = $state(0);

  /** Bracketed paste, which is how Claude Code tells a pasted block from
   *  typing — and the only way a block with newlines in it arrives as one
   *  prompt instead of as a line each. */
  function bracketed(text: string): string {
    return `${ESC}[200~${text}${ESC}[201~`;
  }

  /** Send the box, then the return that submits it. An empty box still sends
   *  the return: confirming a prompt is a thing you do with Enter. */
  function send() {
    const text = draft;
    if (text) {
      write(text.includes("\n") ? bracketed(text) : text);
      sent = [...sent.filter((p) => p !== text), text].slice(-100);
    }
    write("\r");
    draft = "";
    back = sent.length;
    grow();
    // Back to the bottom: the screen is read and scrolled through now, so
    // sending from halfway up the scrollback is an ordinary thing to do — and
    // the answer is at the bottom.
    view?.scrollToBottom();
  }

  /** Walk what has been sent. Alt rather than a bare arrow: the bare one
   *  belongs to the session, which is where a TUI's menus are. */
  function walk(by: number) {
    if (!sent.length) return;
    back = Math.min(sent.length, Math.max(0, back + by));
    draft = back === sent.length ? "" : sent[back];
    grow();
    const caret = draft.length;
    queueMicrotask(() => input?.setSelectionRange(caret, caret));
  }

  /** One line until there is more than one, and a few at most: a prompt worth
   *  writing is worth seeing, and a box that grew without end would eat the
   *  screen it is attached to. */
  function grow() {
    const box = input;
    if (!box) return;
    box.style.height = "auto";
    box.style.height = `${Math.min(120, box.scrollHeight)}px`;
  }

  function onInputKey(e: KeyboardEvent) {
    const box = e.currentTarget as HTMLTextAreaElement;

    if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      walk(e.key === "ArrowUp" ? -1 : 1);
      return;
    }

    if (e.ctrlKey && !e.altKey && e.key.toLowerCase() === "c") {
      // A terminal's own layering, one step deeper: the box's selection
      // first, then the screen's, and the interrupt only when there was
      // nothing to copy. Without that last step the panel would have no way
      // left to interrupt a session, the screen no longer being where you
      // type.
      if (box.selectionStart !== box.selectionEnd) return;
      e.preventDefault();
      if (copySelection()) return;
      write(String.fromCharCode(0x03));
      return;
    }

    if (e.ctrlKey || e.metaKey) return;

    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
      return;
    }

    const seq = KEYS[e.key];
    if (!seq) return;
    // Esc goes on through whatever is in the box: it is how a TUI's prompt or
    // menu is backed out of, and there is nothing it could mean to the box
    // instead. The rest are forwarded only while the box is empty, so editing
    // what you have typed still works as editing.
    if (e.key !== "Escape" && box.value.length > 0) return;
    e.preventDefault();
    write(seq);
  }

  /** An image on the clipboard, pasted into a box that can only hold text.
   *
   *  Attached, the key is handed to the TUI as Alt+V — its own "paste the
   *  clipboard's image", which puts a real `[Image #1]` in the prompt instead
   *  of a path the model has to be told to read. A plain shell gets the
   *  spooled path. Text pastes are left to the browser, which does them
   *  correctly and without a round trip. */
  function onInputPaste(e: ClipboardEvent) {
    const data = e.clipboardData;
    if (!data || data.getData("text")) return;
    const image = Array.from(data.items ?? []).some((i) =>
      i.type.startsWith("image/"),
    );
    if (!image) return;
    e.preventDefault();
    if (attached) {
      write(ALT_V);
      return;
    }
    void pasteImage()
      .then((path) => {
        if (path) insert(imageRef(path));
      })
      .catch((err) => {
        detail = String(err);
      });
  }

  // ---- attaching files ---------------------------------------------------

  /** Whether the panel offers to take a file at all. Off by preference, and
   *  off for a remote client: a picker there would show the viewer's own
   *  files, and the path it produced would mean nothing to a session on the
   *  other machine. */
  const canAttach = $derived(prefs.termAttach !== "off" && !isRemote());

  /** A path as the prompt should carry it. `@path` is Claude Code's own file
   *  mention, which asks it to read the file; the quoted path is what a shell
   *  takes. Both end in a space, so the next word is not stuck to it. */
  function fileRef(path: string): string {
    if (prefs.termAttach !== "mention") return imageRef(path);
    return /[\s"]/.test(path) ? `@"${path.replace(/"/g, '\\"')}" ` : `@${path} `;
  }

  /** Into the box at the cursor, which is where a path has to land: the thing
   *  you do next with an attached file is write the sentence around it. With
   *  the line switched off it goes straight to the pty as a paste, which is
   *  the same arrival as far as the TUI is concerned. */
  function insert(text: string) {
    if (!text) return;
    const box = input;
    if (!prefs.termInputBar || !box) {
      write(bracketed(text));
      return;
    }
    const at = box.selectionStart ?? draft.length;
    const end = box.selectionEnd ?? at;
    draft = draft.slice(0, at) + text + draft.slice(end);
    const caret = at + text.length;
    grow();
    queueMicrotask(() => {
      box.focus();
      box.setSelectionRange(caret, caret);
    });
  }

  function addFiles(paths: string[]) {
    insert(paths.map(fileRef).join(""));
  }

  async function attachFiles() {
    if (!canAttach) return;
    addFiles(await pickFiles(cwd));
  }

  /** Files dropped on the panel, which is the other half of attaching one.
   *
   *  The webview never sees an ordinary HTML drop: the host swallows the drag
   *  and reports it as an event of its own, which is also the only place a
   *  real path is available — a `File` in a webview has none. The position
   *  arrives in physical pixels, so it is divided back down before being
   *  compared with the panel the user can see. */
  let dropping = $state(false);

  $effect(() => {
    if (!canAttach) return;
    let off: (() => void) | undefined;
    let gone = false;
    void (async () => {
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        const stop = await getCurrentWebview().onDragDropEvent((e) => {
          const payload = e.payload as {
            type: string;
            paths?: string[];
            position?: { x: number; y: number };
          };
          const over = () => {
            const box = panel?.getBoundingClientRect();
            const pos = payload.position;
            if (!box || !pos) return false;
            const ratio = window.devicePixelRatio || 1;
            const x = pos.x / ratio;
            const y = pos.y / ratio;
            return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
          };
          if (payload.type === "over" || payload.type === "enter") {
            dropping = over();
            return;
          }
          if (payload.type === "drop") {
            const inside = over();
            dropping = false;
            if (inside && payload.paths?.length) addFiles(payload.paths);
            return;
          }
          dropping = false;
        });
        if (gone) stop();
        else off = stop;
      } catch {
        // No host to ask — a plain browser tab, where `canAttach` is already
        // false, or a webview without the drag event. The attach button is
        // the route that always works.
      }
    })();
    return () => {
      gone = true;
      dropping = false;
      off?.();
    };
  });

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
    holder.addEventListener("contextmenu", openMenu);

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
      if (!selectMouse || e.shiftKey) return;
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

    // A press inside the screen moves focus to xterm's own hidden textarea,
    // and from then on typing would go to the session instead of to the line
    // the panel just told the user to type in. The selection is kept — it
    // lives on the screen, not on the focus — so taking focus back after the
    // drag costs nothing and keeps one place to type.
    const onMouseUp = () => {
      if (prefs.termInputBar) input?.focus();
    };
    holder.addEventListener("mouseup", onMouseUp);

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
      clearTimeout(flash);
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      media.removeEventListener("change", schedule);
      holder?.removeEventListener("contextmenu", openMenu);
      holder?.removeEventListener("mousedown", onMouseDown, true);
      holder?.removeEventListener("mouseup", onMouseUp);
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

  /** The menu's Paste, which is the panel's one paste either way: into the
   *  box when the input line is on, into the session when it is not. */
  function pasteHere() {
    const term = view;
    if (!term) return;
    if (!prefs.termInputBar || !input) {
      void paste(term);
      return;
    }
    void (async () => {
      try {
        const text = await pasteText();
        if (text) {
          insert(text);
          return;
        }
        if (attached && (await hasClipboardImage())) {
          write(ALT_V);
          return;
        }
        const image = attached ? "" : await pasteImage();
        if (image) insert(imageRef(image));
      } catch (err) {
        detail = String(err);
      }
    })();
  }

  function selectAll() {
    view?.selectAll();
  }

  /** Empties the scrollback and leaves the line the session is on. The
   *  session is not told: this clears what the panel is showing, which is not
   *  the same as sending it `clear`. */
  function clearScreen() {
    view?.clear();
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
    {#if copied}<span class="copied">{t("term.copied")}</span>{/if}
    <span class="spacer"></span>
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
  <div class="screen" class:selecting={selectMouse} bind:this={holder}></div>

  <!-- Typing, moved out of the screen. The screen above is then only ever
       read and selected from, which is what makes an ordinary drag, an
       ordinary Ctrl+C and a right-click menu possible in a session that
       reports every click to itself. -->
  {#if prefs.termInputBar}
    <div class="input" class:dropping>
      {#if canAttach}
        <button
          class="attach"
          onclick={attachFiles}
          title={t("term.input.attachHint")}
          aria-label={t("term.input.attach")}
        >
          +
        </button>
      {/if}
      <textarea
        bind:this={input}
        bind:value={draft}
        rows="1"
        spellcheck="false"
        autocapitalize="off"
        autocomplete="off"
        placeholder={dropping ? t("term.drop") : t("term.input.placeholder")}
        title={t("term.input.hint")}
        disabled={status === "exited" || status === "failed"}
        onkeydown={onInputKey}
        onpaste={onInputPaste}
        oninput={grow}
        oncontextmenu={openMenu}
      ></textarea>
      <button
        class="send"
        onclick={() => {
          send();
          input?.focus();
        }}
        title={t("term.input.hint")}
        disabled={status === "exited" || status === "failed"}
      >
        {t("term.input.send")}
      </button>
    </div>
  {/if}

  <!-- The right-click menu, over both the screen and the input line. A div
       with a menu role rather than the host's own context menu: a webview
       does not get to put items in that one. -->
  {#if menu}
    <div
      class="menu"
      role="menu"
      tabindex="-1"
      bind:this={menuEl}
      style:left={`${menuPos.left}px`}
      style:top={`${menuPos.top}px`}
    >
      <button
        role="menuitem"
        disabled={!menu.text}
        title={t(menu.text ? "term.menu.copyHint" : "term.menu.copyNothing")}
        onclick={() => pick(() => copyNow(menu?.text ?? ""))}
      >
        {t("term.menu.copy")}
      </button>
      <button role="menuitem" onclick={() => pick(pasteHere)}>
        {t("term.menu.paste")}
      </button>
      <button role="menuitem" onclick={() => pick(selectAll)}>
        {t("term.menu.selectAll")}
      </button>
      {#if canAttach}
        <button role="menuitem" onclick={() => pick(attachFiles)}>
          {t("term.menu.attach")}
        </button>
      {/if}
      <hr />
      <button role="menuitem" onclick={() => pick(clearScreen)}>
        {t("term.menu.clear")}
      </button>
      {#if !prefs.termInputBar}
        <button
          role="menuitemcheckbox"
          aria-checked={selecting}
          title={t("term.menu.mouseHint")}
          onclick={() => pick(() => (selecting = !selecting))}
        >
          <span class="tick" aria-hidden="true">{selecting ? "✓" : ""}</span>
          {t("term.menu.mouse")}
        </button>
      {/if}
    </div>
  {/if}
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

  /* Said once, where the copy happened, and gone again. */
  .copied {
    color: var(--state-working);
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

  /* The input line. Sits below the screen, inside the panel, and keeps its
     own height: the screen takes the slack, as it did before the line was
     there. */
  .input {
    flex: none;
    display: flex;
    align-items: flex-end;
    gap: 6px;
    padding: 6px 8px;
    border-top: 1px solid var(--border);
    background: var(--bg-raised);
  }

  /* A drop lands on the whole panel, so the whole line says so. */
  .input.dropping {
    border-top-color: var(--accent);
    box-shadow: inset 0 1px 0 var(--accent);
  }

  .input textarea {
    flex: 1;
    min-width: 0;
    height: 24px;
    max-height: 120px;
    padding: 3px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
    font-family: var(--font-mono);
    font-size: 12px;
    line-height: 16px;
    resize: none;
    overflow-y: auto;
  }

  .input textarea:focus {
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }

  .input textarea:disabled {
    color: var(--text-faint);
  }

  /* The attach button is a plus and nothing else: a word here would be read
     as part of the prompt being typed next to it. */
  .attach {
    flex: none;
    width: 24px;
    height: 24px;
    padding: 0;
    font-size: 14px;
    line-height: 1;
  }

  .send {
    flex: none;
    height: 24px;
  }

  /* The right-click menu. Fixed, because it is placed at the pointer, which
     is a window coordinate — and above the maximized panel, which is fixed
     too. */
  .menu {
    position: fixed;
    z-index: 60;
    min-width: 170px;
    display: flex;
    flex-direction: column;
    padding: 4px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg-raised);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.35);
  }

  .menu button {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 4px 8px;
    border: none;
    border-radius: 4px;
    background: transparent;
    text-align: left;
    font-size: 12px;
  }

  .menu hr {
    width: 100%;
    margin: 4px 0;
    border: none;
    border-top: 1px solid var(--border);
  }

  /* A fixed column for the tick, so the labels line up whether or not one is
     showing. */
  .tick {
    flex: none;
    width: 10px;
    color: var(--accent);
  }
</style>
