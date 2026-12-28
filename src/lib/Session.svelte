<script lang="ts">
  // The session, drawn rather than echoed.
  //
  // The terminal panel beside this one shows what `claude attach` paints: a
  // TUI in a character grid, which is the session's own drawing and not
  // something a panel can restyle. This view reads the same session from its
  // transcript, where the turns are still structured — a prompt, an answer, a
  // tool call and what it returned — and draws them itself.
  //
  // Input still leaves through the pty: a session started in someone's own
  // terminal has no other door, and the one this opens is the same one the
  // terminal panel uses, so the two views are two windows onto one session
  // rather than two sessions.

  import { tick, untrack } from "svelte";
  import { call, subscribe } from "./rpc";
  import { copyText } from "./clip";
  import { t } from "./i18n";
  import { pickFiles } from "./pick";
  import { hasClipboardImage, imageRef, pasteImage } from "./clip";
  import { clampTermHeight, persist, prefs } from "./prefs.svelte";
  import {
    applyPick,
    matchCommands,
    slashQuery,
    type SlashCommand,
  } from "./slash";
  import { blocksOf, type Span } from "./md";
  import type { SessionState } from "./types";

  interface Props {
    /** The pty's key on the Rust side — the job id where there is one. */
    sessionKey: string;
    /** The session id the transcript is written under. */
    sessionId: string | null;
    /** The short job id `claude attach` takes. */
    target?: string | null;
    cwd?: string | null;
    /** Where the row says the session is, which is the only place a tool call
     *  waiting for permission can be told from one that is simply running. */
    state?: SessionState | null;
    /** What the session is doing right now, as the table's own column has it. */
    doing?: string | null;
    model?: string | null;
    onclose?: () => void;
    /** Hand the same session to the raw terminal. */
    onterminal?: () => void;
  }

  let {
    sessionKey,
    sessionId,
    target = null,
    cwd = null,
    state: sessionState = null,
    doing = null,
    model = null,
    onclose,
    onterminal,
  }: Props = $props();

  interface QuestionOption {
    label: string;
    description: string | null;
  }

  interface Question {
    header: string | null;
    question: string;
    multiSelect: boolean;
    options: QuestionOption[];
  }

  interface Block {
    id: string;
    /** `system` is the machinery around a slash command — what it printed, a
     *  background task reporting in — which nobody typed. */
    kind: "user" | "assistant" | "thinking" | "tool" | "system";
    text: string | null;
    tool: string | null;
    target: string | null;
    result: string | null;
    failed: boolean;
    at: string | null;
    /** `AskUserQuestion` only: what it is asking and what it is offering. */
    questions: Question[] | null;
  }

  interface Conversation {
    blocks: Block[];
    clipped: boolean;
    len: number;
    unchanged: boolean;
  }

  let blocks = $state<Block[]>([]);
  let clipped = $state(false);
  let detail = $state<string | null>(null);
  /** The transcript's own trouble, kept apart from `detail`: the poll runs
   *  three times a second, and clearing one field from both paths meant a
   *  failed send was wiped off the screen before it could be read. */
  let readError = $state<string | null>(null);
  let loading = $state(true);
  /** The file length the last read saw. An unchanged transcript costs a
   *  `stat` on the host and nothing here. */
  let seen = 0;

  const height = $derived(clampTermHeight(prefs.termHeight));
  let maximized = $state(false);
  let scroller: HTMLElement | undefined = $state();
  /** Stuck to the bottom until the reader scrolls up, and stuck where they
   *  left it after that: a view that yanks you back down mid-read is worse
   *  than one that never follows at all. */
  let following = $state(true);

  function onScroll() {
    const el = scroller;
    if (!el) return;
    following = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
  }

  function toBottom() {
    requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = scroller.scrollHeight;
    });
  }

  /** Read, and keep reading.
   *
   *  Polling rather than a watcher: the host already walks these files on its
   *  own scan, the cost of asking is a `stat` while nothing is written, and a
   *  poll cannot miss the write that a watcher coalesces away. */
  $effect(() => {
    const id = sessionId;
    const where = cwd;
    blocks = [];
    seen = 0;
    loading = true;
    if (!id || !where) {
      loading = false;
      return;
    }

    let gone = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const read = async () => {
      try {
        const next = await call<Conversation>("session_blocks", {
          id,
          cwd: where,
          since: seen,
        });
        if (gone) return;
        readError = null;
        seen = next.len;
        if (!next.unchanged) {
          blocks = next.blocks;
          clipped = next.clipped;
          if (following) toBottom();
        }
      } catch (e) {
        if (!gone) readError = String(e);
      } finally {
        if (!gone) {
          loading = false;
          timer = setTimeout(read, POLL_MS);
        }
      }
    };
    void read();

    return () => {
      gone = true;
      clearTimeout(timer);
    };
  });

  /** Fast enough that an answer appears as it is written, slow enough that an
   *  idle session costs one `stat` every third of a second. */
  const POLL_MS = 350;

  // ---- what the session is waiting for ----------------------------------

  /** The call the session is sitting on, if it is sitting on one. A tool with
   *  no result is either running or waiting to be allowed; which one it is
   *  comes from the row, not from the transcript. */
  const pending = $derived(
    blocks.length && blocks[blocks.length - 1].kind === "tool" &&
      blocks[blocks.length - 1].result === null
      ? blocks[blocks.length - 1]
      : null,
  );

  /** The question the session is sitting on, with everything it is offering.
   *
   *  Not gated on the row's state the way the allow/deny bar is. A tool call
   *  with no result is ambiguous in general — running, or waiting to be
   *  allowed — but an `AskUserQuestion` with no result is not ambiguous at
   *  all: it is a question, put to a person, waiting. */
  const question = $derived(
    pending?.tool === "AskUserQuestion" && pending.questions?.length
      ? pending
      : null,
  );

  /** The allow/deny bar, which the question has its own answer for: a question
   *  is not something to allow or deny.
   *
   *  `needs_you` covers both shapes now, so the open tool is what tells them
   *  apart: a question asked in prose leaves none, and leaves nothing here to
   *  allow. */
  const asking = $derived(
    sessionState === "needs_you" && pending && pending.tool !== "AskUserQuestion"
      ? pending
      : null,
  );
  const working = $derived(sessionState === "working" && !question);

  // ---- sending ----------------------------------------------------------

  const ESC = String.fromCharCode(0x1b);
  /** A request for the terminal's identity, in any of its spellings. Built
   *  rather than written out: the pattern starts with a literal escape. */
  const DA = new RegExp(`${ESC}\\[[>=]?[0-9;]*c`);
  let draft = $state("");
  let box: HTMLTextAreaElement | undefined = $state();
  let sending = $state(false);

  /** The session's own pty, which is the only door into a session someone
   *  else started.
   *
   *  Opened with the view rather than with the first message. `claude
   *  attach` takes a second or two to come up, and anything written into the
   *  pty before it does is written to nobody: the message went, the session
   *  never saw it. So the panel opens the door as soon as it is on screen,
   *  and holds anything typed before the far end answers.
   *
   *  The terminal view opens the same key, and the host answers the second
   *  caller with "already open" — two windows onto one session, not two. */
  let link = $state<"starting" | "live" | "failed" | "exited" | "noreach">(
    "starting",
  );
  /** Typed before the far end was listening. Sent in order the moment it is. */
  let held: string[] = [];

  $effect(() => {
    const key = sessionKey;
    const attachTo = target;
    const where = cwd;
    held = [];

    // No job id, no door. A session started in somebody's own terminal can be
    // read here — the transcript is the same file either way — but there is
    // nothing to type into: the only way in is that terminal's own keyboard.
    // The terminal view falls back to a plain shell in the same directory,
    // which is a useful escape hatch there and would be a trap here, where
    // everything on screen belongs to the session.
    if (!attachTo) {
      link = "noreach";
      return;
    }
    link = "starting";

    let gone = false;
    const offs: (() => void)[] = [];
    let settle: ReturnType<typeof setTimeout> | undefined;
    /** The far end has turned bracketed paste on, which a TUI does when it
     *  starts reading the keyboard: the one signal that says "listening"
     *  rather than "still drawing". */
    let listening = false;

    const live = () => {
      if (gone || link === "live") return;
      link = "live";
      const waiting = held;
      held = [];
      void (async () => {
        for (const data of waiting) await push(data);
      })();
    };

    // When the far end is ready for input, which is not when it is spawned
    // and not when it first says something.
    //
    // `claude attach` connects, dumps a screen, and only then listens. A
    // message written into the gap is written to nobody — it does not arrive
    // late, it never arrives, which is exactly what "I send it and it
    // disappears" looks like. The screen arriving is the first half of the
    // signal and the drawing stopping is the second, so readiness is the
    // prompt turning bracketed paste on — the TUI reaching for the keyboard —
    // followed by a quiet moment.
    let quiet: ReturnType<typeof setTimeout> | undefined;
    const painted = () => {
      if (gone || link === "live") return;
      clearTimeout(quiet);
      quiet = setTimeout(() => {
        if (listening) live();
      }, PAINTED_MS);
    };

    /** The half of a terminal this view does not have.
     *
     *  A pty is not a pipe: the program on the far end may ask the terminal
     *  questions and wait for the answer before it draws anything at all.
     *  `claude attach` asks for the cursor position (`CSI 6n`) as its first
     *  act and blocks until something replies — in the terminal view xterm
     *  answers it, and here nobody did, so the attach never started and every
     *  message went into a pty whose process was still waiting to be born.
     *
     *  So the queries that gate startup are answered here, with the answers
     *  any emulator gives: a cursor at the home position, and a plain VT100
     *  with Advanced Video. Nothing else is interpreted — the screen itself
     *  belongs to the terminal view. */
    const reply = (data: string) => {
      if (data.includes(`${ESC}[6n`)) void push(`${ESC}[1;1R`).catch(() => {});
      if (DA.test(data)) void push(`${ESC}[?1;2c`).catch(() => {});
    };

    (async () => {
      offs.push(
        await subscribe<{ key: string; data: string }>("pty-output", (e) => {
          if (e.key !== key) return;
          reply(e.data);
          if (e.data.includes(`${ESC}[?2004h`)) listening = true;
          painted();
        }),
      );
      offs.push(
        await subscribe<{ key: string }>("pty-exit", (e) => {
          if (e.key === key && !gone) link = "exited";
        }),
      );
      try {
        const opened = await call<boolean>("terminal_open", {
          key,
          target: attachTo,
          cwd: where,
          cols: 120,
          rows: 30,
        });
        if (gone) return;
        // Already open: whatever is on the far end has been listening for a
        // while, so there is nothing to wait for.
        if (opened === false) {
          live();
          return;
        }
        // The backstop, for an attach that comes up silent: better to send a
        // moment early than to hold a message for ever.
        settle = setTimeout(live, SILENT_MS);
      } catch (e) {
        if (!gone) {
          link = "failed";
          detail = String(e);
        }
      }
    })();

    return () => {
      gone = true;
      clearTimeout(settle);
      clearTimeout(quiet);
      offs.forEach((off) => off());
    };
  });

  /** How long the screen has to stop changing before the attach counts as
   *  ready, and how long to wait for a screen that never comes. */
  const PAINTED_MS = 450;
  /** The backstop, for an attach that never says it is listening. Generous:
   *  a sleeping session is woken before it is attached to, and that is
   *  seconds of silence that is not a failure. */
  const SILENT_MS = 20000;

  /** One write, straight through. */
  async function push(data: string): Promise<void> {
    await call("terminal_write", { key: sessionKey, data });
  }

  async function write(data: string): Promise<void> {
    if (!data || link === "noreach") return;
    if (link === "starting") {
      held.push(data);
      return;
    }
    try {
      sending = true;
      await push(data);
      detail = null;
    } catch (e) {
      detail = String(e);
    } finally {
      sending = false;
    }
  }

  /** Bracketed paste, which is how Claude Code tells a pasted block from
   *  typing — and the only way a block with newlines arrives as one prompt
   *  rather than as a line each. */
  function bracketed(text: string): string {
    return `${ESC}[200~${text}${ESC}[201~`;
  }

  /** What has been sent and not yet seen coming back.
   *
   *  A prompt typed here does not land in this view by being typed: it goes
   *  down the pty, the session writes it to its transcript, and the next read
   *  brings it back. That round trip is a second or two, and a message that
   *  is invisible for a second or two is a message the user sends again. So
   *  it is shown straight away, and kept until the transcript confirms it.
   *
   *  It is also the only honest way to report a message that did not arrive.
   *  Writing to a pty cannot fail usefully — the bytes are accepted whether
   *  or not anything on the far end is listening — so delivery is confirmed
   *  by the transcript or not at all. */
  interface Outgoing {
    id: string;
    text: string;
    /** When it went down the pipe, which is what a turn recorded after it is
     *  measured against. */
    at: number;
    stuck: boolean;
  }

  let outbox = $state<Outgoing[]>([]);

  /** Long enough for a busy session to get round to writing the record,
   *  short enough that a message that vanished is reported while the user is
   *  still looking at the panel. */
  const CONFIRM_MS = 12000;

  /** How long the prompt is given to digest a paste before the return that
   *  submits it. Measured against the slowest thing a message carries — a
   *  megabyte of PDF — rather than the quickest. */
  const PASTE_MS = 400;

  /** How many more returns a message gets, and how long the transcript is
   *  given to show it between them. Three covers a prompt that was busy
   *  with a large attachment; past that the message is reported rather
   *  than hammered at. */
  const ENTER_TRIES = 3;
  const ENTER_GAP_MS = 1500;

  const settle = (ms: number) => new Promise((done) => setTimeout(done, ms));

  /** The prompt, then the return that submits it — two writes, as a keyboard
   *  would deliver them. A TUI reads its input in chunks, and a chunk that
   *  ends in a return is one the prompt can take as text it has not finished
   *  reading. */
  function send() {
    const body = draft.trim();
    // The paths lead, on their own line when there is a sentence after them:
    // that is how the prompt reads back in the transcript, and how Claude
    // Code is told what the message is about before it is told what to do.
    const refs = attachments.map((a) => imageRef(a.path)).join("");
    const text = refs ? (body ? `${refs}
${body}` : refs.trim()) : body;
    if (!text) return;
    draft = "";
    caretAt = 0;
    attachments = [];
    grow();
    following = true;
    post(text);
  }

  function post(text: string) {
    const now = Date.now();
    const id = `out-${now}-${outbox.length}`;
    outbox = [...outbox, { id, text, at: now, stuck: false }];
    toBottom();
    void (async () => {
      const pasted = text.includes("\n");
      await write(pasted ? bracketed(text) : text);
      // A paste is not over when the bytes are: the prompt reads the files it
      // names — an image, a PDF — before it is a prompt again, and a return
      // that arrives inside that window is swallowed with the paste. The
      // message then sits in the draft, unsent, with nothing on screen to say
      // so. Typed text has no such gap and gets its return straight away.
      if (pasted) await settle(PASTE_MS);
      await write("\r");
      setTimeout(() => {
        outbox = outbox.map((o) => (o.id === id ? { ...o, stuck: true } : o));
      }, CONFIRM_MS);

      // And again, while the transcript still has not shown it.
      //
      // The prompt can be busy with the text it was just given — reading
      // the files a message names, settling a paste — and a return that
      // lands in that window is taken as part of what was pasted rather
      // than as the key that sends it. The message then sits in the
      // prompt, typed and unsent, and nothing on this side can see it.
      //
      // So the return is repeated until the message comes back. A return
      // on a prompt that has already sent is a return on an empty prompt,
      // which does nothing at all: the whole cost of being wrong here is
      // a keystroke nobody sees.
      for (let i = 0; i < ENTER_TRIES; i++) {
        await settle(ENTER_GAP_MS);
        if (!outbox.some((o) => o.id === id)) return;
        await write("\r");
      }
    })();
  }

  function retry(o: Outgoing) {
    outbox = outbox.filter((x) => x.id !== o.id);
    post(o.text);
  }

  function drop(o: Outgoing) {
    outbox = outbox.filter((x) => x.id !== o.id);
  }

  /** A sent message is confirmed by the transcript showing it back.
   *
   *  By the text where the text comes back: the record carries no id of ours,
   *  and the panel only ever has a handful of these in flight.
   *
   *  By the clock where it does not. A prompt is not always written down as
   *  it was typed — one carrying a file path comes back as
   *  `[Image: source: …]`, and a long paste as a placeholder — so a message
   *  that arrived and was answered sat here reported as lost. A user turn
   *  the transcript records after a message was sent is that message: the
   *  session heard something, and the something it heard was this. */
  $effect(() => {
    if (!outbox.length) return;
    const turns = blocks.filter((b) => b.kind === "user" && b.text);
    const echoed = new Set(outbox.map((o) => o.text.trim()));
    const left = outbox.filter(
      (o) => !turns.some((b) => (b.text ?? "").trim() === o.text.trim()),
    );
    if (!left.length) {
      outbox = [];
      return;
    }

    // What the text did not account for is confirmed by the clock: the turns
    // recorded since the oldest of these went out, taken in order, because
    // that is the order the prompt took them in. Turns that are the echo of
    // another message in flight are not counted twice.
    const sent = Math.min(...left.map((o) => o.at));
    const landed = turns.filter((b) => {
      const at = Date.parse(b.at ?? "");
      return (
        Number.isFinite(at) && at >= sent - SKEW_MS && !echoed.has((b.text ?? "").trim())
      );
    }).length;
    const kept = left.slice(landed);
    if (kept.length !== outbox.length) outbox = kept;
  });

  /** The host writes the transcript and the panel reads its own clock; they
   *  are the same machine, and this is the slack for the write landing a
   *  moment before the send is timed. */
  const SKEW_MS = 2000;

  function grow() {
    const el = box;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(160, el.scrollHeight)}px`;
  }

  /** Typing: the box grows, the caret is read, and a menu that was dismissed
   *  is given another chance — Escape shuts the list for the draft it was
   *  shut on, not for the rest of the session. */
  function onInput() {
    menuShut = false;
    grow();
    track();
  }

  function onKey(e: KeyboardEvent) {
    // The menu owns the arrows, return and escape while it is open — the same
    // keys the TUI's own menu takes, so the habit carries over.
    if (menuOpen) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        highlight = (highlight + 1) % matches.length;
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        highlight = (highlight - 1 + matches.length) % matches.length;
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        pick(matches[highlight]);
        return;
      }
      if (e.key === "Escape") {
        // Shuts the menu and nothing else: the session's own escape would
        // back out of whatever the prompt is showing, which is not what
        // closing a list means.
        e.preventDefault();
        e.stopPropagation();
        menuShut = true;
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
      return;
    }
    // Esc belongs to the session either way: it is how a prompt or a menu is
    // backed out of, and there is nothing it could mean to an empty box.
    if (e.key === "Escape") {
      e.preventDefault();
      void write(ESC);
    }
  }

  /** Allow and deny, as the keys the prompt is driven with: Enter takes the
   *  option it is already on, which is the one that allows, and Escape backs
   *  out of it. No key is guessed at — these are the two the TUI documents. */
  function allow() {
    void write("\r");
  }

  function deny() {
    void write(ESC);
  }

  // ---- answering a question ---------------------------------------------

  const UP = `${ESC}[A`;
  const DOWN = `${ESC}[B`;

  /** Where the prompt's own cursor sits in the option list, as far as this
   *  view knows.
   *
   *  It has to be tracked rather than read: the prompt on the far end is a
   *  list with a cursor on it, the arrow keys move that cursor and return
   *  takes whatever it is on, and there is no key that jumps straight to the
   *  third option. Every one of these prompts opens on the first option, so
   *  that is where the count starts, and each answer leaves it where it
   *  stopped. */
  let cursor = $state(0);
  /** The question the count above belongs to, so a new one starts at the top
   *  again. Compared by the tool call's id, which is stable across the polls
   *  that replace the blocks. */
  let counting = $state<string | null>(null);

  $effect(() => {
    const id = question?.id ?? null;
    if (id !== untrack(() => counting)) {
      counting = id;
      cursor = 0;
    }
  });

  /** Walk to one option and either take it or mark it.
   *
   *  `confirm` is the difference between the two kinds of question. A
   *  single-answer prompt is answered by landing on the option and pressing
   *  return. A multi-answer one is marked with space, one option at a time,
   *  and sent with the return the confirm button writes — which is exactly
   *  what the keys would do for someone sitting at the terminal. */
  async function choose(index: number, confirm: boolean) {
    const steps = index - cursor;
    cursor = index;
    const key = steps > 0 ? DOWN : UP;
    for (let i = 0; i < Math.abs(steps); i++) await write(key);
    await write(confirm ? "\r" : " ");
  }

  /** The return that sends a multi-answer question, once its options have
   *  been marked. */
  function commit() {
    void write("\r");
  }

  // ---- the `/` menu ------------------------------------------------------

  /** Everything `/` can offer in this directory, read once per directory.
   *
   *  The terminal panel needs none of this — the TUI there draws its own menu
   *  the moment a slash is typed. This view is a textarea, and a textarea
   *  knows nothing about the session it writes to, so the menu is assembled on
   *  the host from the same places the CLI reads. */
  let palette = $state<SlashCommand[]>([]);
  /** Where the caret is in the draft, which is what decides whether the menu
   *  is open at all. Kept in step with the box rather than guessed from the
   *  text: a caret clicked back into the middle of `/clear` is still inside
   *  the name. */
  let caretAt = $state(0);
  let highlight = $state(0);
  /** Dismissed with Escape, until the draft changes again. */
  let menuShut = $state(false);

  $effect(() => {
    const where = cwd;
    let gone = false;
    void (async () => {
      try {
        const found = await call<SlashCommand[]>("slash_commands", {
          cwd: where,
        });
        if (!gone) palette = found;
      } catch {
        // A menu is a convenience: every command it would have listed is still
        // typable without it, so a host that cannot answer costs the list and
        // says nothing.
        if (!gone) palette = [];
      }
    })();
    return () => {
      gone = true;
    };
  });

  const typing = $derived(slashQuery(draft, caretAt));
  const matches = $derived(
    typing === null ? [] : matchCommands(palette, typing),
  );
  const menuOpen = $derived(!menuShut && matches.length > 0);

  $effect(() => {
    if (highlight >= matches.length) highlight = 0;
  });

  /** The caret, after whatever just moved it. */
  function track() {
    caretAt = box?.selectionStart ?? draft.length;
  }

  function pick(command: SlashCommand) {
    const next = applyPick(draft, caretAt, command.name);
    draft = next.text;
    menuShut = false;
    highlight = 0;
    void tick().then(() => {
      box?.focus();
      box?.setSelectionRange(next.caret, next.caret);
      caretAt = next.caret;
      grow();
    });
  }

  /** What goes out with the next message.
   *
   *  A path in the draft is what the session needs and the worst thing to
   *  show a person: a line of `C:\Users\…\paste-173…png` says nothing about
   *  which picture it is. So the draft keeps the sentence, the attachments
   *  sit above it as chips with a thumbnail, and the paths are put in front
   *  of the text at the moment it is sent. */
  interface Attachment {
    id: string;
    path: string;
    name: string;
    /** The picture itself, inline; null while it is being read, and for
     *  anything that is not one. */
    url: string | null;
    failed: boolean;
  }

  let attachments = $state<Attachment[]>([]);

  function baseName(path: string): string {
    return path.split(/[\\/]/).pop() || path;
  }

  function addFiles(paths: string[]) {
    for (const path of paths) {
      if (attachments.some((a) => a.path === path)) continue;
      const item: Attachment = {
        id: `att-${Date.now()}-${path}`,
        path,
        name: baseName(path),
        url: null,
        failed: false,
      };
      attachments = [...attachments, item];
      void (async () => {
        try {
          const url = await call<string | null>("image_preview", { path });
          attachments = attachments.map((a) =>
            a.id === item.id ? { ...a, url: url ?? null } : a,
          );
        } catch {
          attachments = attachments.map((a) =>
            a.id === item.id ? { ...a, failed: true } : a,
          );
        }
      })();
    }
    box?.focus();
  }

  function unattach(item: Attachment) {
    attachments = attachments.filter((a) => a.id !== item.id);
  }

  async function attach() {
    addFiles(await pickFiles(cwd));
  }

  /** Ctrl+V with a picture on the clipboard.
   *
   *  The terminal view hands the keystroke to the TUI, which reads the
   *  clipboard itself. Nothing reads it for a textarea, so the host spools
   *  the bitmap to a file and it joins the attachments — the same place the
   *  + button puts one.
   *
   *  Text wins, and not only because it is the common case: a copy out of
   *  Excel, Word or a chat window leaves a bitmap on the clipboard beside the
   *  text, and asking about the image first would swallow every one of those
   *  pastes. Whatever can be typed is what a paste means, and the browser's
   *  own handling of it is left alone. */
  function onPaste(e: ClipboardEvent) {
    if (e.clipboardData?.getData("text")) return;
    e.preventDefault();
    void (async () => {
      try {
        if (!(await hasClipboardImage())) return;
        const path = await pasteImage();
        if (path) addFiles([path]);
      } catch (err) {
        detail = String(err);
      }
    })();
  }

  // ---- reading ----------------------------------------------------------

  let copied = $state<string | null>(null);
  let flash: ReturnType<typeof setTimeout> | undefined;

  function copy(text: string, id: string) {
    void copyText(text)
      .then(() => {
        copied = id;
        clearTimeout(flash);
        flash = setTimeout(() => (copied = null), 1200);
      })
      .catch((e) => (detail = String(e)));
  }

  /** Which long blocks the reader has opened. Thinking and tool output are
   *  shut by default: they are the bulk of a transcript and almost never the
   *  thing being looked for. */
  let open = $state<Record<string, boolean>>({});

  function toggle(id: string) {
    open = { ...open, [id]: !open[id] };
  }


  function clock(at: string | null): string {
    if (!at) return "";
    const d = new Date(at);
    return Number.isNaN(d.getTime())
      ? ""
      : d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  }

  /** The first line, for a card that is shut. */
  function head(text: string): string {
    const line = text.split("\n").find((l) => l.trim()) ?? "";
    return line.length > 120 ? `${line.slice(0, 120)}…` : line;
  }

  // ---- the panel's own height -------------------------------------------

  let dragging = $state(false);

  function setHeight(px: number) {
    prefs.termHeight = clampTermHeight(px);
  }

  function startDrag(e: PointerEvent) {
    const start = e.clientY;
    const from = height;
    const grip = e.currentTarget as HTMLElement;
    grip.setPointerCapture(e.pointerId);
    dragging = true;
    const move = (ev: PointerEvent) => setHeight(from + (start - ev.clientY));
    const done = () => {
      dragging = false;
      grip.releasePointerCapture(e.pointerId);
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", done);
      persist();
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", done);
  }

  function gripKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 48 : 16;
    if (e.key === "ArrowUp") setHeight(height + step);
    else if (e.key === "ArrowDown") setHeight(height - step);
    else return;
    e.preventDefault();
    persist();
  }
</script>

<!-- The inline marks of one run of prose. Written without a gap between the
     tags on purpose: the text of an answer is drawn with its own line breaks
     kept, so any whitespace left between two spans here would be whitespace
     the reader sees. -->
{#snippet inline(spans: Span[])}{#each spans as s}{#if s.code}<code
        class="tick"
        title={s.href}>{s.text}</code
      >{:else}<span
        class:strong={s.strong}
        class:em={s.em}
        class:del={s.del}
        class:link={s.href}
        title={s.href}>{s.text}</span
      >{/if}{/each}{/snippet}

<section
  class="session"
  class:maximized
  style:height={maximized ? undefined : `${height}px`}
>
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
    <span class="live" data-state={sessionState ?? "unknown"} aria-hidden="true"
    ></span>
    <span class="label">{t("sess.title")}</span>
    {#if link !== "live"}
      <span class="link" data-link={link}>{t(`sess.link.${link}`)}</span>
    {/if}
    {#if model}<span class="chip">{model}</span>{/if}
    {#if doing}<span class="doing" title={doing}>{doing}</span>{/if}
    <span class="spacer"></span>
    <div class="tools">
      <button
        onclick={() => onterminal?.()}
        title={t(link === "noreach" ? "sess.noreachHint" : "sess.terminalHint")}
      >
        {t("sess.terminal")}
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
    </div>
  </header>

  {#if detail}
    <p class="detail">{detail}</p>
  {/if}
  {#if readError}
    <p class="detail">{readError}</p>
  {/if}

  <div class="thread" bind:this={scroller} onscroll={onScroll}>
    {#if loading}
      <p class="empty">{t("sess.loading")}</p>
    {:else if !blocks.length}
      <p class="empty">{t("sess.empty")}</p>
    {:else}
      {#if clipped}
        <p class="earlier">{t("sess.earlier")}</p>
      {/if}

      {#each blocks as b (b.id)}
        {#if b.kind === "user"}
          <article class="turn you">
            <div class="who">
              <span class="name">{t("sess.you")}</span>
              <span class="when">{clock(b.at)}</span>
              <button class="ghost" onclick={() => copy(b.text ?? "", b.id)}>
                {copied === b.id ? t("term.copied") : t("term.menu.copy")}
              </button>
            </div>
            <div class="body">{b.text}</div>
          </article>
        {:else if b.kind === "assistant"}
          <article class="turn claude">
            <div class="who">
              <span class="name">{t("sess.claude")}</span>
              <span class="when">{clock(b.at)}</span>
              <button class="ghost" onclick={() => copy(b.text ?? "", b.id)}>
                {copied === b.id ? t("term.copied") : t("term.menu.copy")}
              </button>
            </div>
            <div class="body md">
              {#each blocksOf(b.text ?? "") as blk}
                {#if blk.kind === "code"}
                  <pre class="code"><code>{blk.text}</code></pre>
                {:else if blk.kind === "heading"}
                  <p class="head" data-level={blk.level}>{@render inline(blk.spans)}</p>
                {:else if blk.kind === "quote"}
                  <blockquote>{@render inline(blk.spans)}</blockquote>
                {:else if blk.kind === "rule"}
                  <hr />
                {:else if blk.kind === "list"}
                  <ul class="list">
                    {#each blk.items as item}<li><span class="marker" aria-hidden="true"
                          >{item.marker}</span
                        >{@render inline(item.spans)}</li>{/each}
                  </ul>
                {:else}
                  <p>{@render inline(blk.spans)}</p>
                {/if}
              {/each}
            </div>
          </article>
        {:else if b.kind === "system"}
          <!-- Not a turn: the line a slash command printed, or a background
               task reporting in. Drawn as a note so it reads as something
               that happened rather than as something somebody said. -->
          <p class="said">{b.text}</p>
        {:else if b.kind === "thinking"}
          <article class="note">
            <button class="disclose" onclick={() => toggle(b.id)}>
              <span class="caret" aria-hidden="true">{open[b.id] ? "▾" : "▸"}</span>
              {t("sess.thought")}
            </button>
            {#if open[b.id]}
              <div class="body dim">{b.text}</div>
            {/if}
          </article>
        {:else}
          <article class="tool" class:failed={b.failed} class:running={b.result === null}>
            <button class="disclose" onclick={() => toggle(b.id)}>
              <span class="caret" aria-hidden="true">{open[b.id] ? "▾" : "▸"}</span>
              <span class="name">{b.tool}</span>
              {#if b.target}<span class="target">{b.target}</span>{/if}
              <span class="spacer"></span>
              {#if b.result === null}
                <span class="tag">{t("sess.running")}</span>
              {:else if b.failed}
                <span class="tag bad">{t("sess.failed")}</span>
              {/if}
            </button>
            {#if b.result !== null}
              {#if open[b.id]}
                <pre class="out"><code>{b.result}</code></pre>
              {:else if head(b.result)}
                <p class="peek">{head(b.result)}</p>
              {/if}
            {/if}
          </article>
        {/if}
      {/each}

      {#if working && !asking}
        <p class="working">{t("sess.working")}</p>
      {/if}
    {/if}

    {#each outbox as o (o.id)}
      <article class="turn you pending" class:stuck={o.stuck}>
        <div class="who">
          <span class="name">{t("sess.you")}</span>
          <span class="when">
            {t(o.stuck ? "sess.notSeen" : "sess.sending")}
          </span>
          {#if o.stuck}
            <button class="ghost shown" onclick={() => retry(o)}>
              {t("sess.retry")}
            </button>
            <button class="ghost shown" onclick={() => drop(o)}>
              {t("sess.dismiss")}
            </button>
          {/if}
        </div>
        <div class="body">{o.text}</div>
        {#if o.stuck}
          <p class="stuckwhy">{t("sess.notSeenHint")}</p>
        {/if}
      </article>
    {/each}
  </div>

  {#if asking}
    <!-- The one moment the session cannot carry on without a person. The row
         is what says so — a tool with no result is a tool still running until
         the session list calls it a permission prompt — and the two buttons
         send the keys the prompt is already waiting for. -->
    <div class="ask">
      <span class="what">
        {t("sess.asks")}
        <strong>{asking.tool}</strong>
        {#if asking.target}<code>{asking.target}</code>{/if}
      </span>
      <span class="spacer"></span>
      <button class="deny" onclick={deny} disabled={sending}>
        {t("sess.deny")}
      </button>
      <button class="allow" onclick={allow} disabled={sending}>
        {t("sess.allow")}
      </button>
    </div>
  {/if}

  {#if question && question.questions}
    <!-- The prompt on the far end is a list with a cursor on it. These are the
         same options, drawn as buttons, and taking one sends the keys that
         would have walked the cursor there — so answering here and answering
         in the terminal are the same act, not two. -->
    <div class="choices">
      {#each question.questions.slice(0, 1) as q (q.question)}
        <div class="asked">
          {#if q.header}<span class="chip">{q.header}</span>{/if}
          <span class="text">{q.question}</span>
          {#if q.multiSelect}
            <span class="many">{t("sess.pickMany")}</span>
          {/if}
        </div>
        <div class="options">
          {#each q.options as option, i (option.label)}
            <button
              type="button"
              class="option"
              class:here={i === cursor}
              disabled={link !== "live" || sending}
              title={option.description ?? option.label}
              onclick={() => choose(i, !q.multiSelect)}
            >
              <span class="num">{i + 1}</span>
              <span class="what">
                <span class="olabel">{option.label}</span>
                {#if option.description}
                  <span class="odesc">{option.description}</span>
                {/if}
              </span>
            </button>
          {/each}
        </div>
        {#if q.multiSelect}
          <button
            type="button"
            class="confirm"
            disabled={link !== "live" || sending}
            onclick={commit}
          >
            {t("sess.confirm")}
          </button>
        {/if}
      {/each}
      {#if question.questions.length > 1}
        <p class="more">
          {t("sess.moreQuestions", { n: question.questions.length - 1 })}
        </p>
      {/if}
    </div>
  {/if}

  {#if attachments.length}
    <div class="clips" aria-label={t("sess.attachments")}>
      {#each attachments as a (a.id)}
        <div class="clip" class:bad={a.failed} title={a.path}>
          {#if a.url}
            <img src={a.url} alt={a.name} />
          {:else}
            <span class="glyph" aria-hidden="true">{a.failed ? "!" : "📎"}</span>
          {/if}
          <span class="clipname">{a.name}</span>
          <button
            class="drop"
            onclick={() => unattach(a)}
            title={t("sess.removeFile", { name: a.name })}
            aria-label={t("sess.removeFile", { name: a.name })}>×</button
          >
        </div>
      {/each}
    </div>
  {/if}

  <div class="composer">
    {#if menuOpen}
      <!-- The list the TUI draws for itself when a slash is typed. The arrow
           keys walk it and return takes the highlighted row, as they do
           there; the mouse works too, which the character grid cannot
           offer. -->
      <ul class="slash" id="slash-menu" role="listbox">
        {#each matches as command, i (command.name)}
          <li>
            <button
              type="button"
              role="option"
              aria-selected={i === highlight}
              class:on={i === highlight}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => pick(command)}
              onmouseenter={() => (highlight = i)}
            >
              <span class="cmd">/{command.name}</span>
              <span class="from" data-source={command.source}>
                {t(`slash.source.${command.source}`)}
              </span>
              {#if command.description}
                <span class="desc">{command.description}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <button
      class="attach"
      onclick={attach}
      title={t("term.menu.attach")}
      aria-label={t("term.menu.attach")}
    >
      +
    </button>
    <textarea
      bind:this={box}
      bind:value={draft}
      rows="1"
      spellcheck="false"
      placeholder={t(
        link === "starting"
          ? "sess.waking"
          : link === "noreach"
            ? "sess.noreach"
            : "sess.placeholder",
      )}
      title={link === "noreach" ? t("sess.noreachHint") : t("sess.placeholder")}
      disabled={link !== "starting" && link !== "live"}
      onkeydown={onKey}
      onkeyup={track}
      onclick={track}
      onselect={track}
      onfocus={track}
      onpaste={onPaste}
      oninput={onInput}
      role="combobox"
      aria-autocomplete="list"
      aria-expanded={menuOpen}
      aria-controls="slash-menu"
    ></textarea>
    <button
      class="send"
      onclick={send}
      disabled={(!draft.trim() && !attachments.length) ||
        sending ||
        (link !== "starting" && link !== "live")}
    >
      {t("sess.send")}
    </button>
  </div>
</section>

<style>
  .session {
    display: flex;
    flex-direction: column;
    flex: none;
    min-height: 0;
    max-height: calc(100vh - 180px);
    background: var(--bg-raised);
    box-shadow: 0 -10px 28px -18px rgb(0 0 0 / 0.55);
  }

  .session.maximized {
    position: fixed;
    inset: 0;
    z-index: 40;
    height: auto;
    max-height: none;
    box-shadow: none;
  }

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
  }

  .grip:hover,
  .grip:focus-visible,
  .grip.dragging {
    background: color-mix(in srgb, var(--accent) 35%, transparent);
    border-top-color: var(--accent);
    outline: none;
  }

  header {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    flex: none;
    padding: 0 8px 0 12px;
    border-bottom: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-dim);
    user-select: none;
  }

  .live {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--state-idle);
  }

  .live[data-state="working"] {
    background: var(--state-working);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--state-working) 22%, transparent);
  }

  .live[data-state="needs-you"] {
    background: var(--state-needs-you);
  }

  .label {
    font-weight: 600;
    color: var(--text);
  }

  .link {
    flex: none;
    font-size: 9px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--state-needs-you);
  }

  .link[data-link="failed"],
  .link[data-link="exited"],
  .link[data-link="noreach"] {
    color: var(--danger);
  }

  .chip {
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--bg-hover);
    color: var(--text-faint);
    font-size: 10px;
  }

  .doing {
    font-family: var(--font-mono);
    font-size: 10px;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 40%;
  }

  .spacer {
    flex: 1;
    min-width: 8px;
  }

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

  .tools button {
    border-color: transparent;
    background: transparent;
    color: var(--text-dim);
  }

  .tools button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .tools button[aria-pressed="true"] {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }

  .detail {
    flex: none;
    margin: 0;
    padding: 4px 12px;
    font-size: 11px;
    font-family: var(--font-mono);
    color: var(--danger);
    border-bottom: 1px solid var(--border);
  }

  /* ── the thread ───────────────────────────────────────────────────────
     One column, generous line length, and nothing floating: a conversation
     is read top to bottom, and bubbles left and right only make the eye
     travel further for the same words. */
  .thread {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px 16px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    background: var(--bg);
    scrollbar-width: thin;
    scrollbar-color: var(--border-strong) transparent;
  }

  .empty,
  .earlier,
  .working {
    margin: 0;
    font-size: 11px;
    color: var(--text-faint);
    text-align: center;
  }

  .working::after {
    content: "…";
  }

  .turn {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-width: 920px;
    width: 100%;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 10px;
    color: var(--text-faint);
  }

  .who .name {
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-dim);
  }

  .turn.you .who .name {
    color: var(--accent);
  }

  /* The copy button is there all along but invisible until the turn is
     pointed at: a button per turn, lit all the time, is a column of noise. */
  .ghost {
    margin-left: auto;
    padding: 0 6px;
    border: none;
    background: transparent;
    color: var(--text-faint);
    font-size: 10px;
    opacity: 0;
    transition: opacity 110ms ease;
  }

  .turn:hover .ghost,
  .ghost:focus-visible {
    opacity: 1;
  }

  .ghost:hover {
    color: var(--text);
  }

  .body {
    font-size: 13px;
    line-height: 1.55;
    color: var(--text);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .body p {
    margin: 0 0 8px;
  }

  .body p:last-child {
    margin-bottom: 0;
  }

  /* ── the drawn markdown ──────────────────────────────────────────────
     An answer arrives as markdown, so the container stops preserving its
     whitespace and each block takes that back: between the blocks the line
     breaks are the blocks themselves, and inside one they are the writer's. */
  .body.md {
    white-space: normal;
  }

  .body.md p,
  .body.md li,
  .body.md blockquote {
    white-space: pre-wrap;
  }

  /* A heading, as a weight and a size rather than as an `h1`: the thread is
     already a list of turns, and real heading levels inside one would claim
     an outline of the page that is not there. */
  .body.md .head {
    margin: 14px 0 6px;
    font-weight: 650;
    line-height: 1.35;
    color: var(--text);
  }

  .body.md .head:first-child {
    margin-top: 0;
  }

  .body.md .head[data-level="1"] {
    font-size: 15.5px;
  }

  .body.md .head[data-level="2"] {
    font-size: 14.5px;
  }

  .body.md .head[data-level="3"] {
    font-size: 13.5px;
  }

  /* Four and deeper: still a heading, but said with weight alone. */
  .body.md .head[data-level="4"],
  .body.md .head[data-level="5"],
  .body.md .head[data-level="6"] {
    font-size: 13px;
    color: var(--text-dim);
  }

  .body.md blockquote {
    margin: 0 0 8px;
    padding: 2px 0 2px 10px;
    border-left: 2px solid var(--border-strong);
    color: var(--text-dim);
  }

  .body.md .list {
    margin: 0 0 8px;
    padding: 0;
    list-style: none;
  }

  .body.md .list li {
    display: flex;
    gap: 7px;
    align-items: baseline;
  }

  /* The marker is the one column of a list: a fixed width keeps the text of
     every item on the same left edge, including where the numbers reach two
     digits. */
  .body.md .marker {
    flex: none;
    min-width: 1.2em;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }

  .body.md hr {
    height: 0;
    margin: 12px 0;
    border: 0;
    border-top: 1px solid var(--border);
  }

  .body.md .strong {
    font-weight: 650;
  }

  .body.md .em {
    font-style: italic;
  }

  .body.md .del {
    text-decoration: line-through;
    color: var(--text-dim);
  }

  /* Nothing here opens a link — there is no browser to hand it to — so it is
     marked as the writer's emphasis was, with the target on hover. */
  .body.md .link {
    text-decoration: underline;
    text-decoration-color: var(--border-strong);
    text-underline-offset: 2px;
  }

  /* Code inside a sentence: the mono face and a ground, without the box the
     fenced block gets. */
  .body.md .tick {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--bg-raised);
    color: var(--text);
    font-family: var(--font-mono);
    font-size: 11.5px;
  }

  .body.dim {
    color: var(--text-dim);
    font-size: 12px;
  }

  /* The prompt is the one thing in the thread with a ground of its own: it is
     what the rest of the turn is an answer to. */
  /* In flight: the same turn, said quietly, until the transcript brings it
     back as the session's own record of it. */
  .turn.pending .body {
    opacity: 0.6;
  }

  .turn.pending.stuck .body {
    opacity: 1;
    border-left-color: var(--danger);
  }

  .ghost.shown {
    opacity: 1;
    color: var(--accent);
  }

  .stuckwhy {
    margin: 4px 0 0;
    font-size: 11px;
    line-height: 1.45;
    color: var(--danger);
  }

  .turn.you .body {
    padding: 8px 10px;
    border-left: 2px solid var(--accent);
    border-radius: 0 6px 6px 0;
    background: var(--bg-raised);
  }

  .code,
  .out {
    margin: 0 0 8px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--term-bg);
    color: var(--term-fg);
    font-family: var(--font-mono);
    font-size: 11.5px;
    line-height: 1.5;
    overflow-x: auto;
    white-space: pre;
  }

  /* ── tool calls ──────────────────────────────────────────────────────
     A card that says what was run and how it went, shut by default: the
     output of a build is the bulk of a transcript and almost never the thing
     being looked for. */
  .tool,
  .note {
    display: flex;
    flex-direction: column;
    max-width: 920px;
    width: 100%;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-raised);
    overflow: hidden;
  }

  .tool.failed {
    border-color: color-mix(in srgb, var(--danger) 50%, var(--border));
  }

  .disclose {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 10px;
    border: none;
    border-radius: 0;
    background: transparent;
    color: var(--text-dim);
    font-size: 11px;
    text-align: left;
  }

  .disclose:hover {
    background: var(--bg-hover);
  }

  .caret {
    flex: none;
    width: 10px;
    color: var(--text-faint);
  }

  .tool .name {
    font-weight: 600;
    color: var(--text);
  }

  .target {
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag {
    flex: none;
    font-size: 9px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--state-working);
  }

  .tag.bad {
    color: var(--danger);
  }

  .peek {
    margin: 0;
    padding: 0 10px 8px 28px;
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .out {
    margin: 0 10px 10px 28px;
    max-height: 320px;
    overflow: auto;
  }

  /* ── the one thing that blocks ───────────────────────────────────────── */
  .ask {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-top: 1px solid var(--state-needs-you);
    background: color-mix(in srgb, var(--state-needs-you) 12%, var(--bg-raised));
    font-size: 12px;
    color: var(--text);
  }

  .ask code {
    font-family: var(--font-mono);
    font-size: 11px;
    color: var(--text-dim);
  }

  .allow {
    border-color: transparent;
    background: var(--state-working);
    color: var(--bg);
    font-weight: 600;
  }

  .deny {
    color: var(--text-dim);
  }

  /* The machinery's own line: present, quiet, and plainly not a message. */
  .said {
    display: flex;
    gap: 7px;
    margin: 2px 0;
    padding: 3px 10px 3px 8px;
    border-left: 2px solid var(--border-strong);
    font-size: 11px;
    line-height: 1.45;
    color: var(--text-dim);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  /* ── a question, with its options ─────────────────────────────────────
     The same register as the permission bar above: this is the other thing
     the session cannot carry on without. */
  .choices {
    flex: none;
    padding: 9px 12px 11px;
    border-top: 1px solid var(--state-needs-you);
    background: color-mix(in srgb, var(--state-needs-you) 10%, var(--bg-raised));
  }

  .asked {
    display: flex;
    align-items: baseline;
    gap: 7px;
    margin-bottom: 8px;
    font-size: 12px;
    color: var(--text);
  }

  .asked .text {
    font-weight: 600;
  }

  .asked .many {
    font-size: 10px;
    color: var(--text-dim);
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .option {
    display: flex;
    align-items: baseline;
    gap: 8px;
    width: 100%;
    text-align: left;
    font: inherit;
    font-size: 12px;
    padding: 6px 9px;
    border: 1px solid var(--border-strong);
    border-radius: 7px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }

  .option:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--bg-hover);
  }

  /* Where this view last left the prompt's own cursor. Shown because the
     keystrokes it sends are counted from there: a reader who can see it can
     tell what the next click will do. */
  .option.here {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border-strong));
  }

  .option:disabled {
    opacity: 0.55;
    cursor: default;
  }

  .option .num {
    flex: none;
    width: 14px;
    font-family: var(--font-mono);
    font-size: 10px;
    color: var(--text-faint);
  }

  .option .what {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .option .odesc {
    font-size: 11px;
    color: var(--text-dim);
  }

  .confirm {
    margin-top: 7px;
    font: inherit;
    font-size: 12px;
    padding: 5px 12px;
    border: 1px solid transparent;
    border-radius: 7px;
    background: var(--state-working);
    color: var(--bg);
    font-weight: 600;
    cursor: pointer;
  }

  .choices .more {
    margin: 8px 0 0;
    font-size: 11px;
    color: var(--text-dim);
  }

  /* ── the composer ─────────────────────────────────────────────────────
     One box, at the bottom, where a prompt is written. The session draws its
     own prompt too — in the terminal view, which is the other window onto
     this session; here there is only this one. */
  .composer {
    position: relative;
    flex: none;
    display: flex;
    align-items: flex-end;
    gap: 6px;
    padding: 8px 12px;
    border-top: 1px solid var(--border);
    background: var(--bg-raised);
  }

  /* ── the `/` menu ─────────────────────────────────────────────────────
     Above the box rather than below it: the box is already at the bottom of
     the panel, and a list that opened downwards would open off-screen. */
  .slash {
    position: absolute;
    left: 12px;
    right: 12px;
    bottom: calc(100% - 4px);
    z-index: 30;
    margin: 0;
    padding: 4px;
    list-style: none;
    max-height: 260px;
    overflow-y: auto;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg-raised);
    box-shadow: 0 -10px 28px rgb(0 0 0 / 0.35);
  }

  .slash button {
    display: grid;
    grid-template-columns: auto auto 1fr;
    align-items: baseline;
    gap: 8px;
    width: 100%;
    text-align: left;
    font: inherit;
    font-size: 12px;
    padding: 5px 8px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }

  .slash button.on {
    background: var(--bg-hover);
  }

  .slash .cmd {
    font-family: var(--font-mono);
  }

  /* Where the entry came from, which is the difference between a command this
     project defines and one the CLI ships with. */
  .slash .from {
    font-size: 9px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    padding: 1px 5px;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--text-faint);
  }

  .slash .from[data-source="project"],
  .slash .from[data-source="skill"] {
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
    color: var(--accent);
  }

  .slash .desc {
    font-size: 11px;
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .composer textarea {
    flex: 1;
    min-width: 0;
    height: 30px;
    max-height: 160px;
    padding: 6px 10px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font-family: var(--font-ui);
    font-size: 13px;
    line-height: 17px;
    resize: none;
    overflow-y: auto;
  }

  .composer textarea:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent);
  }

  .clips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 8px 12px 0;
  }

  .clip {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 220px;
    padding: 4px 4px 4px 6px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-raised);
    font-size: 12px;
  }

  .clip.bad {
    border-color: var(--term-red);
  }

  .clip img {
    width: 34px;
    height: 34px;
    object-fit: cover;
    border-radius: 5px;
    background: var(--bg);
  }

  .clip .glyph {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 5px;
    background: var(--bg);
  }

  .clipname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .drop {
    border: 0;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
    font-size: 15px;
    line-height: 1;
    padding: 0 2px;
  }

  .drop:hover {
    color: var(--text);
  }

  .attach {
    flex: none;
    width: 30px;
    height: 30px;
    padding: 0;
    border-radius: 8px;
    font-size: 16px;
    line-height: 1;
    color: var(--text-dim);
  }

  .send {
    flex: none;
    height: 30px;
    padding: 0 14px;
    border-radius: 8px;
    border-color: transparent;
    background: var(--accent);
    color: var(--bg-raised);
    font-weight: 600;
  }

  .send:disabled {
    background: var(--bg-hover);
    color: var(--text-faint);
  }
</style>
