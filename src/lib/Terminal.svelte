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
  import {
    clampTermHeight,
    confirmSkipped,
    persist,
    prefs,
    TERM_LINE_HEIGHT,
    TERM_MIN,
    type ConfirmKey,
  } from "./prefs.svelte";
  import Confirm from "./Confirm.svelte";
  import { untrack } from "svelte";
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
    /** Hand the same session back to the drawn conversation. Absent where
     *  there is nothing to go back to: a plain shell is not a session. */
    onsession?: () => void;
  }

  let {
    sessionKey,
    target = null,
    cwd = null,
    shell = false,
    onclose,
    onsession,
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

  /** Who the mouse belongs to: the panel, which selects text with it, or the
   *  session, which is being driven by it.
   *
   *  `claude attach` turns on mouse reporting, and from then on every press
   *  inside the screen is reported to the TUI: the drag that would have
   *  selected a line never reaches xterm, nothing is ever selected, and
   *  Ctrl+C — which copies a selection and interrupts the session when there
   *  is none — interrupts the session. That is the whole of the copy problem
   *  in an attached panel, and no amount of work on the clipboard touches it.
   *
   *  The first answer here was to hold Shift down on the panel's behalf: the
   *  one test xterm makes before letting a press through to selection. It is
   *  a trick played on an event object, it is silent in a webview that will
   *  not allow it, and nothing in the panel could tell whether it had worked
   *  — which is what "nothing can be copied" looks like from the outside. It
   *  is gone. Mouse reporting is switched off at the source instead, through
   *  xterm's own mouse service, which is exactly what the terminal does when
   *  a program stops asking for the mouse: selection comes back on, the
   *  I-beam comes back, and double- and triple-click select a word and a
   *  line again. Handing it back re-arms the session.
   *
   *  Persisted, unlike maximized: which half of the panel the mouse belongs
   *  to is a way of working, not a thing you reach for once. */
  const selectMouse = $derived(prefs.termMouse === "select");

  /** True once mouse reporting is actually off. The header reads it, so the
   *  panel can say what it did rather than leave the user to find out by
   *  dragging. */
  let mouseTaken = $state(false);

  /** What the session asked for while the panel is holding the mouse off it:
   *  the protocol it wanted and the encoding it wanted the reports in. Null
   *  when the mouse is the session's own, or when it never asked for one.
   *
   *  The wheel is handed back through this — a full-screen session scrolls
   *  its own conversation and nothing else can scroll it for it — while the
   *  press and the drag stay with the panel. */
  let sessionMouse = $state<string | null>(null);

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
  /** The box the canvas sits in: sized by the panel, not by its contents, so
   *  the leftover below the last whole row can be measured against it. */
  let screenEl: HTMLDivElement | undefined = $state();
  let status = $state<"starting" | "live" | "exited" | "failed">("starting");
  /** Fixed when the pty opens: the row can disappear under us — a stopped
   *  session leaves the list — and the header must not change its story. */
  let label = $state("");
  let detail = $state<string | null>(null);

  /** xterm needs concrete colours, so the whole theme — the surface and all
   *  sixteen ANSI slots — is read off the document tokens. Leaving the
   *  sixteen unset is what left the attached screen painting Claude Code in
   *  xterm`s stock primaries: a pure green progress bar and a pure yellow
   *  warning next to a UI that uses neither. */
  function palette() {
    const css = getComputedStyle(document.documentElement);
    const v = (name: string, fallback: string) =>
      css.getPropertyValue(name).trim() || fallback;
    return {
      background: v("--term-bg", "#121211"),
      foreground: v("--term-fg", "#e6e4df"),
      cursor: v("--term-cursor", "#a5a0ff"),
      cursorAccent: v("--term-cursor-text", "#121211"),
      selectionBackground: v("--term-sel", "#35354a"),
      selectionForeground: v("--term-sel-fg", "#f5f4f1"),
      // The same selection, dimmer, while the focus is in the input line —
      // which is where it normally is, so this is the one the user sees.
      selectionInactiveBackground: v("--term-sel", "#35354a"),
      black: v("--term-black", "#45443f"),
      red: v("--term-red", "#ef7b6d"),
      green: v("--term-green", "#7fd49a"),
      yellow: v("--term-yellow", "#e3c17c"),
      blue: v("--term-blue", "#8ab4f8"),
      magenta: v("--term-magenta", "#c3a6ff"),
      cyan: v("--term-cyan", "#6fd0c9"),
      white: v("--term-white", "#cfccc4"),
      brightBlack: v("--term-bright-black", "#6f6c66"),
      brightRed: v("--term-bright-red", "#ff9c8f"),
      brightGreen: v("--term-bright-green", "#9ee6b4"),
      brightYellow: v("--term-bright-yellow", "#f5d79a"),
      brightBlue: v("--term-bright-blue", "#a6c8ff"),
      brightMagenta: v("--term-bright-magenta", "#d7c2ff"),
      brightCyan: v("--term-bright-cyan", "#92e3dc"),
      brightWhite: v("--term-bright-white", "#f7f6f3"),
    };
  }

  /** The mono stack, in one place: xterm measures a cell from it and the
   *  input line has to be typing in the same one, or the prompt a user reads
   *  back off the screen is not the prompt they wrote. */
  function monoStack(): string {
    return (
      getComputedStyle(document.documentElement)
        .getPropertyValue("--font-mono")
        .trim() || "monospace"
    );
  }

  /** The live terminal, for the menu and the input line to act on. Null
   *  between panels. */
  let view = $state<Terminal | null>(null);
  /** Measure again and tell the session. Owned by the panel`s lifecycle
   *  effect, which is the only place the observer and the fit addon exist;
   *  null while no terminal is up. Changing the font changes the cell, and a
   *  cell the pty has not been told about is the drifting screen again. */
  let requestFit: (() => void) | null = null;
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

  /** A few bytes straight to the pty. Everything the input line and the menu
   *  send goes through here. */
  function write(data: string) {
    if (!data) return;
    call("terminal_write", { key: sessionKey, data }).catch((e) => {
      detail = String(e);
    });
  }

  const ESC = String.fromCharCode(0x1b);

  // ---- the right-click menu --------------------------------------------

  /** Where the menu is open, in client coordinates, and what Copy would take;
   *  null is closed. */
  let menu = $state<{ x: number; y: number; text: string } | null>(null);
  let menuEl: HTMLElement | undefined = $state();

  /** Copy's text is decided when the menu opens, not when Copy is clicked:
   *  the press that opens the menu is also the one that could clear the
   *  selection it is about. */
  function openMenu(e: MouseEvent) {
    e.preventDefault();
    menu = { x: e.clientX, y: e.clientY, text: view?.getSelection() ?? "" };
  }

  /** Run an item, then close. Every item goes through here, so none of them
   *  has to remember to put the menu away — and running first leaves `menu`
   *  there for an item that reads what was captured when it opened. */
  function pick(run: () => void) {
    run();
    menu = null;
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

  /** Bracketed paste, which is how Claude Code tells a pasted block from
   *  typing — and the only way a block with newlines in it arrives as one
   *  prompt instead of as a line each. */
  function bracketed(text: string): string {
    return `${ESC}[200~${text}${ESC}[201~`;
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

  /** Into the session's own prompt, as a bracketed paste: that is where the
   *  sentence around the path is being written, and a paste is how a block
   *  arrives there as one piece rather than as a line each. */
  function insert(text: string) {
    if (!text) return;
    write(bracketed(text));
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
      fontFamily: monoStack(),
      fontSize: untrack(() => prefs.termFont),
      // A TUI draws its boxes out of characters, so anything above 1 opens a
      // hairline in every border it draws. The looser steps are the user`s
      // to pick; the default stays on the grid the program expects.
      lineHeight: TERM_LINE_HEIGHT[untrack(() => prefs.termSpacing)],
      fontWeight: 400,
      fontWeightBold: 600,
      cursorStyle: untrack(() => prefs.termCursor),
      cursorBlink: untrack(() => prefs.termBlink),
      // The caret is still shown while the focus is in the input line — an
      // outline rather than a filled block, which is how a terminal says
      // "this is where typing lands, but you are not typing here".
      cursorInactiveStyle: "outline",
      // Bold is bold. Repainting it in the bright slot as well is the old
      // hardware`s workaround for having no bold, and on a screen that uses
      // bold for emphasis every other line it just washes the colour out.
      drawBoldTextInBrightColors: false,
      // An hour of a working session rather than a few minutes of it: the
      // panel is read back through, and the cost is a few megabytes.
      scrollback: 20000,
      smoothScrollDuration: 60,
      // Our own menu owns the right button; xterm selecting a word under it
      // would change the selection the menu is about to copy.
      rightClickSelectsWord: false,
      allowProposedApi: true,
      theme: palette(),
    });
    let disposed = false;
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(holder);
    fit.fit();
    view = term;

    /** The wheel goes to the session that asked for it, even while the panel
     *  is holding the mouse off that session for selection.
     *
     *  `claude attach` draws its conversation full-screen and scrolls it
     *  itself, from the wheel reports a terminal sends it. Taking the mouse
     *  away for selection takes those reports with it, and then there is no
     *  way at all to read back through the answers: xterm has no scrollback
     *  of an alternate screen to offer instead, and turns the wheel into
     *  arrow keys, which drive the session's menus rather than its scroll.
     *
     *  So the wheel alone is handed back — the press and the drag stay the
     *  panel's, which is what makes a line selectable and copyable. A session
     *  that never asked for the mouse is left to xterm, whose own wheel is
     *  the scrollback the panel keeps 20,000 rows of. */
    term.attachCustomWheelEventHandler((e) => {
      // Reporting is on at the source: xterm forwards the wheel already.
      if (hasMouse(term)) return true;
      const want = sessionMouse;
      if (!want) return true;
      const report = wheelReport(term, holder, e, want);
      if (!report) return true;
      write(report);
      return false;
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
      measureSlack();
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
    requestFit = schedule;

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
      requestFit = null;
      clearTimeout(flash);
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      media.removeEventListener("change", schedule);
      holder?.removeEventListener("contextmenu", openMenu);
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
  /** Whether the session has asked for the mouse.
   *
   *  The same service the override below reaches for, read rather than set,
   *  and guarded the same way: an xterm that has moved it answers "no", which
   *  leaves the wheel where xterm itself would have put it. */
  function hasMouse(term: Terminal): boolean {
    try {
      const protocol = (
        term as unknown as {
          _core?: { coreMouseService?: { activeProtocol?: string } };
        }
      )._core?.coreMouseService?.activeProtocol;
      return typeof protocol === "string" && protocol !== "NONE";
    } catch {
      return false;
    }
  }

  /** One wheel turn, written the way the session asked to be told about it.
   *
   *  Buttons 64 and 65 are up and down, which is how a wheel has been
   *  reported since xterm's own: SGR where the session asked for it, and the
   *  old byte form otherwise, where a column past 223 cannot be said at all
   *  and is clamped rather than sent wrong.
   *
   *  A device reports pixels, whole lines or whole pages, so the delta is
   *  turned into rows first and sent as that many turns — capped, because a
   *  flick of a trackpad is not an instruction to send fifty of them. */
  function wheelReport(
    term: Terminal,
    holder: HTMLElement | undefined,
    e: WheelEvent,
    encoding: string,
  ): string {
    if (!e.deltaY || !holder) return "";
    const box = holder.getBoundingClientRect();
    const cell = box.height / Math.max(term.rows, 1) || 17;
    const rows =
      e.deltaMode === 1
        ? e.deltaY
        : e.deltaMode === 2
          ? e.deltaY * term.rows
          : e.deltaY / cell;
    const turns = Math.min(Math.max(Math.round(Math.abs(rows)), 1), 10);
    const wide = box.width / Math.max(term.cols, 1) || 8;
    const col = Math.min(
      term.cols,
      Math.max(1, Math.ceil((e.clientX - box.left) / wide)),
    );
    const row = Math.min(
      term.rows,
      Math.max(1, Math.ceil((e.clientY - box.top) / cell)),
    );
    const button = e.deltaY < 0 ? 64 : 65;
    const one =
      encoding === "SGR"
        ? `${ESC}[<${button};${col};${row}M`
        : col > 223 || row > 223
          ? ""
          : `${ESC}[M${String.fromCharCode(32 + button, 32 + col, 32 + row)}`;
    return one.repeat(one ? turns : 0);
  }

  /** Take the mouse off the session, and give it back.
   *
   *  xterm keeps one name for the protocol the program asked for and turns
   *  selection off whenever that name is anything but NONE. Setting it to
   *  NONE is the same path the terminal takes when a program stops asking
   *  for the mouse: selection is enabled again, the mouse-events class comes
   *  off, and the screen behaves like any other terminal's.
   *
   *  The program is free to ask again at any time — a redraw, an alternate
   *  screen, a `/clear` — so the override is re-applied on every protocol
   *  change, and the last thing the session asked for is remembered to be
   *  handed back when the mouse is returned to it.
   *
   *  It reaches past the public API, which is the price: there is no option
   *  for "ignore mouse reporting", and the alternative was the Shift trick
   *  this replaces. Every access is guarded — an xterm that has moved this
   *  leaves the panel in session mode with the screen still readable, rather
   *  than broken. */
  $effect(() => {
    const term = view;
    const select = selectMouse;
    mouseTaken = false;
    sessionMouse = null;
    if (!term || !select) return;

    const mouse = (
      term as unknown as {
        _core?: {
          coreMouseService?: {
            activeProtocol: string;
            activeEncoding?: string;
            onProtocolChange: (f: () => void) => { dispose: () => void };
          };
        };
      }
    )._core?.coreMouseService;
    if (!mouse || typeof mouse.activeProtocol !== "string") return;

    // What the session wants, kept across the override so it can be restored.
    let wanted = mouse.activeProtocol;
    const take = () => {
      try {
        if (mouse.activeProtocol === "NONE") return;
        wanted = mouse.activeProtocol;
        // The encoding is read here too: the wheel is forwarded to the
        // session by hand below, and a report in the wrong encoding is text
        // printed into the conversation rather than a scroll.
        sessionMouse = mouse.activeEncoding === "SGR" ? "SGR" : "DEFAULT";
        // Setting this fires the change event again, where the test above
        // ends the recursion on the first turn.
        mouse.activeProtocol = "NONE";
      } catch {
        // Nothing to do but leave the mouse where it was.
      }
    };
    take();
    mouseTaken = true;

    let sub: { dispose: () => void } | undefined;
    try {
      sub = mouse.onProtocolChange(take);
    } catch {
      sub = undefined;
    }

    return () => {
      sub?.dispose();
      mouseTaken = false;
      sessionMouse = null;
      try {
        if (mouse.activeProtocol === "NONE" && wanted && wanted !== "NONE") {
          mouse.activeProtocol = wanted;
        }
      } catch {
        // The terminal is going away with the panel; nothing is left to tell.
      }
    };
  });

  /** Appearance, applied to the terminal that is already up rather than by
   *  building a new one: a rebuild would take the scrollback with it, and
   *  the whole point of changing the font size is to re-read what is on the
   *  screen. A frame of delay, because the theme switch writes the document
   *  attribute and the tokens are only readable after it has landed. */
  $effect(() => {
    const term = view;
    const font = prefs.termFont;
    const spacing = prefs.termSpacing;
    const cursor = prefs.termCursor;
    const blink = prefs.termBlink;
    // Read so the palette is re-taken when the user switches themes.
    void prefs.theme;
    if (!term) return;
    const frame = requestAnimationFrame(() => {
      term.options.fontFamily = monoStack();
      term.options.fontSize = font;
      term.options.lineHeight = TERM_LINE_HEIGHT[spacing];
      term.options.cursorStyle = cursor;
      term.options.cursorBlink = blink;
      term.options.theme = palette();
      requestFit?.();
    });
    return () => cancelAnimationFrame(frame);
  });

  /** The system theme moves without the preference moving: on "system" the
   *  document tokens change under us and nothing above would notice. */
  $effect(() => {
    const term = view;
    if (!term) return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const repaint = () => {
      requestAnimationFrame(() => {
        term.options.theme = palette();
      });
    };
    media.addEventListener("change", repaint);
    return () => media.removeEventListener("change", repaint);
  });

  /** The height of one row, as it is actually painted. */
  function cellHeight(): number {
    const row = holder?.querySelector(".xterm-rows")?.firstElementChild;
    return row?.getBoundingClientRect().height ?? 0;
  }

  /** The leftover below the last whole row, parked under the screen as a
   *  margin.
   *
   *  A box that is not a whole number of rows tall is what left the bottom
   *  line of the session sliced in half along the panel`s edge — the row is
   *  there, the pixels for it are not. The earlier fix trimmed the panel
   *  instead, which could not work maximized (the height is the window`s) and
   *  rewrote the height the grip was holding. Giving the slack back as a
   *  margin fixes both: the screen keeps whole rows, the stored height is
   *  left alone, and the arithmetic is a pure function of the box and the
   *  cell, so it settles in one extra frame instead of oscillating. */
  let slack = $state(0);

  function measureSlack(): void {
    if (!holder || !screenEl) return;
    const cell = cellHeight();
    if (cell < 2) return;
    const box = getComputedStyle(holder);
    const pad = parseFloat(box.paddingTop) + parseFloat(box.paddingBottom);
    const avail = screenEl.clientHeight - pad;
    if (avail < cell) return;
    const next = Math.max(0, Math.round(avail - Math.floor(avail / cell) * cell));
    if (Math.abs(next - slack) >= 1) slack = next;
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

  /** The menu's Paste. The same paste the keyboard does, so the two cannot
   *  drift apart. */
  function pasteHere() {
    const term = view;
    if (term) void paste(term);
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

  /** The one control that ends the hosted process, and the one place the two
   *  kinds of panel differ in what that means.
   *
   *  Over `claude attach` it ends the attach client: the session is a process
   *  of its own and carries on without it, which is what "detach" has always
   *  meant and what Attach undoes. Over a plain shell there is no session
   *  behind it — the pty *is* the shell, and ending it takes whatever is
   *  running inside with it. Same button, so the label, the warning and the
   *  "don't ask again" key are all chosen from which one this is: silencing
   *  the reversible question must not silence the other. */
  const closeKey = $derived<ConfirmKey>(attached ? "term.detach" : "term.kill");

  let asking = $state(false);

  function requestDetach() {
    if (confirmSkipped(closeKey)) void detach();
    else asking = true;
  }

  async function detach() {
    asking = false;
    try {
      await call("terminal_close", { key: sessionKey });
    } catch (e) {
      // The pty is still hosted and still holding its process. Closing the
      // panel here would report a kill that did not happen, and leave the
      // terminal running with nothing on screen that can reach it — so the
      // panel stays up and says what went wrong.
      status = "failed";
      detail = t("term.closeFailed", { error: String(e) });
      return;
    }
    onclose?.();
  }
</script>

<section
  class="term"
  class:dropping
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
  <!-- The title bar. One line, read left to right: what this panel is
       attached to, which session that is, and how it is doing — then the
       controls, grouped at the far end so they are never mistaken for part
       of the sentence. -->
  <header>
    <span class="live" data-status={status} aria-hidden="true"></span>
    <span class="label">{label}</span>
    <code class="id" title={sessionKey}>{sessionKey.slice(0, 8)}</code>
    <span class="status" data-status={status}>{t(`term.${status}`)}</span>
    {#if detail}<span class="detail">{detail}</span>{/if}
    <span class="spacer"></span>
    {#if copied}<span class="copied">{t("term.copied")}</span>{/if}

    <div class="tools">
      {#if onsession}
        <!-- The way back. The conversation view sends you here with its own
             Terminal button, and a door that only opens one way is a door
             nobody walks through twice. -->
        <button onclick={() => onsession?.()} title={t("term.sessionHint")}>
          {t("term.session")}
        </button>
      {/if}
      <button
        onclick={requestDetach}
        title={t(attached ? "term.detachHint" : "term.killHint")}
      >
        {t(attached ? "term.detach" : "term.kill")}
      </button>
      <button onclick={() => onclose?.()} title={t("term.hideHint")}>
        {t("term.hide")}
      </button>
      <button
        class="primary"
        onclick={() => (maximized = !maximized)}
        title={t(maximized ? "term.restoreHint" : "term.maxHint")}
        aria-pressed={maximized}
      >
        {t(maximized ? "term.restore" : "term.max")}
      </button>
    </div>
  </header>

  <!-- The screen is two boxes on purpose: the outer one is sized by the
       panel and never moves, so the leftover below the last whole row can be
       measured against it without the measurement changing what it measures. -->
  <div class="screen" class:selecting={mouseTaken} bind:this={screenEl}>
    <div
      class="canvas"
      bind:this={holder}
      style:margin-bottom={slack ? `${slack}px` : undefined}
    ></div>
  </div>

  <!-- The right-click menu. A div with a menu role rather than the host's
       own context menu: a webview does not get to put items in that one. -->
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
      <button
          role="menuitemcheckbox"
          aria-checked={selectMouse}
          title={t(selectMouse ? "term.mouseSelectHint" : "term.mouseSessionHint")}
          onclick={() =>
            pick(() => {
              prefs.termMouse = selectMouse ? "session" : "select";
              persist();
            })}
        >
          <span class="tick" aria-hidden="true">{selectMouse ? "✓" : ""}</span>
          {t("term.menu.mouse")}
        </button>
    </div>
  {/if}

  {#if asking}
    <Confirm
      title={t(attached ? "term.detachTitle" : "term.killTitle", {
        name: sessionKey.slice(0, 8),
      })}
      body={t(attached ? "term.detachBody" : "term.killBody")}
      confirmLabel={t(attached ? "term.detach" : "term.kill")}
      remember={closeKey}
      onconfirm={detach}
      oncancel={() => (asking = false)}
    />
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
    /* The panel is a surface over the table, not another band of it: one
       shadow upwards is the whole of the separation, and it is what makes
       the grip read as an edge you can take hold of. */
    box-shadow: 0 -10px 28px -18px rgb(0 0 0 / 0.55);
  }

  /* Over the table rather than squeezing it: the layout the panel came from
     is left exactly as it was for the trip back. */
  .term.maximized {
    position: fixed;
    inset: 0;
    z-index: 40;
    height: auto;
    max-height: none;
    box-shadow: none;
  }

  /* Thin to look at, tall enough to hit: the border is drawn inside it so the
     panel edge and the handle are the same line. */
  .grip {
    flex: none;
    width: 100%;
    padding: 0;
    height: 7px;
    margin-bottom: -1px;
    border: none;
    border-top: 1px solid var(--border-strong);
    border-radius: 0;
    background: transparent;
    cursor: ns-resize;
    touch-action: none;
    transition: background-color 120ms ease, border-color 120ms ease;
  }

  .grip:hover,
  .grip:focus-visible,
  .grip.dragging {
    background: color-mix(in srgb, var(--accent) 35%, transparent);
    border-top-color: var(--accent);
    outline: none;
  }

  /* ── Title bar ─────────────────────────────────────────────────────────
     A row of its own height, so the controls sit on a baseline rather than
     floating in whatever space the text left. */
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    flex: none;
    padding: 0 8px 0 12px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-raised);
    font-size: 11px;
    color: var(--text-dim);
    user-select: none;
  }

  /* The state, said in a colour before it is said in a word: a glance at the
     panel answers "is this thing still running" without reading. */
  .live {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--state-idle);
  }

  .live[data-status="live"] {
    background: var(--state-working);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--state-working) 22%, transparent);
  }

  .live[data-status="starting"] {
    background: var(--state-needs-you);
    animation: pulse 1.4s ease-in-out infinite;
  }

  .live[data-status="failed"],
  .live[data-status="exited"] {
    background: var(--danger);
  }

  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .live[data-status="starting"] {
      animation: none;
    }
  }

  .label {
    font-weight: 600;
    color: var(--text);
    letter-spacing: 0.01em;
  }

  /* The session id, set as the chip it is: a monospace run of hex in the
     middle of a sentence needs its own ground or it reads as damage. */
  .id {
    font-family: var(--font-mono);
    font-size: 10px;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--bg-hover);
    color: var(--text-faint);
  }

  .status {
    text-transform: uppercase;
    letter-spacing: 0.06em;
    font-size: 9px;
    font-weight: 600;
    color: var(--text-faint);
  }

  .status[data-status="live"] {
    color: var(--state-working);
  }

  .status[data-status="starting"] {
    color: var(--state-needs-you);
  }

  .status[data-status="failed"],
  .status[data-status="exited"] {
    color: var(--danger);
  }

  .detail {
    color: var(--danger);
    font-family: var(--font-mono);
    font-size: 10px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
    min-width: 8px;
  }

  /* One group, one border: the three controls are the same kind of thing and
     a gap between each of them said they were three unrelated ones. */
  .tools {
    display: flex;
    flex: none;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 7px;
    background: var(--bg);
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

  /* Inside the group the buttons are plain until pointed at: a row of three
     outlined boxes in the corner of a terminal is all frame and no content. */
  .tools button {
    border-color: transparent;
    background: transparent;
    color: var(--text-dim);
    border-radius: 5px;
    transition: background-color 110ms ease, color 110ms ease;
  }

  .tools button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .tools button:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }

  /* A switch says which way it is set. Three of them do: who the mouse
     belongs to, whether there is a prompt line, and whether the panel owns
     the window. */
  .tools button[aria-pressed="true"]:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }

  /* A switch that cannot move still has to read as a switch, or the panel
     looks broken rather than busy. */
  .tools button:disabled[aria-pressed="true"] {
    background: var(--bg-hover);
    color: var(--text-faint);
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
    flex: none;
    color: var(--state-working);
    font-weight: 600;
  }

  /* ── The screen ────────────────────────────────────────────────────────
     Its own surface, darker than the panel’s: the output of a session is not
     chrome, and the step down is what lets the title bar and the input line
     read as the frame around it. */
  .screen {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--term-bg);
  }

  /* The padding lives here rather than on the box above because xterm's fit
     reads the padding of the element it is mounted in, and a fit that does
     not know about the inset measures a grid that does not fit. */
  /* Flex rather than a height of its own: the leftover is handed back as a
     bottom margin, and only a flex item actually gives up the room for it. */
  .canvas {
    flex: 1;
    min-height: 0;
    padding: 8px 12px 6px;
  }

  /* The I-beam says the same thing as the lit button, where the pointer
     already is. xterm paints its own cursor on the rows, so the override has
     to reach them. */
  .screen.selecting,
  .screen.selecting :global(.xterm-screen) {
    cursor: text;
  }

  /* xterm's own scrollbar is the platform one, which on Windows is a wide
     light-grey slab with arrow buttons — on a dark screen it is the first
     thing the eye lands on. This is the same scrollbar, as a hairline that
     only shows itself while it is being used. */
  .screen :global(.xterm-viewport) {
    background: transparent !important;
    scrollbar-width: thin;
    scrollbar-color: var(--border-strong) transparent;
  }

  .screen :global(.xterm-viewport::-webkit-scrollbar) {
    width: 10px;
  }

  .screen :global(.xterm-viewport::-webkit-scrollbar-track) {
    background: transparent;
  }

  .screen :global(.xterm-viewport::-webkit-scrollbar-thumb) {
    border: 3px solid transparent;
    border-radius: 6px;
    background-clip: content-box;
    background-color: color-mix(in srgb, var(--text-faint) 45%, transparent);
  }

  .screen:hover :global(.xterm-viewport::-webkit-scrollbar-thumb) {
    background-color: color-mix(in srgb, var(--text-faint) 75%, transparent);
  }

  /* The overview ruler is a second scrollbar-width strip drawn beside the
     first. Nothing in the panel puts marks on it, so it is only width. */
  .screen :global(.xterm-decoration-overview-ruler) {
    display: none;
  }

  /* A drop lands on the panel, so the panel says so: there is no line of
     our own left to light up, and the screen belongs to the session. */
  .term.dropping {
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }

  /* The right-click menu. Fixed, because it is placed at the pointer, which
     is a window coordinate — and above the maximized panel, which is fixed
     too. */
  .menu {
    position: fixed;
    z-index: 60;
    min-width: 180px;
    display: flex;
    flex-direction: column;
    padding: 5px;
    border: 1px solid var(--border-strong);
    border-radius: 9px;
    background: var(--bg-raised);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.4);
  }

  .menu button {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 8px;
    border: none;
    border-radius: 5px;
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
