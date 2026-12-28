import { clampCount } from "./bulk";
import { FEED_KINDS, type FeedKind } from "./feed";
import { ROW_CONTROLS, type RowControl } from "./manage";
import { call } from "./rpc";
import type { SessionState } from "./types";

export type Theme = "system" | "light" | "dark";
/** Which panel the one drawer shows. */
export type DrawerTab = "feed" | "diff" | "queue";

export function isDrawerTab(v: unknown): v is DrawerTab {
  return v === "feed" || v === "diff" || v === "queue";
}
/** How a file picked or dropped on the terminal is written into the prompt. */
export type TermAttach = "path" | "mention" | "off";

export function isTermAttach(v: unknown): v is TermAttach {
  return v === "path" || v === "mention" || v === "off";
}

export const TERM_ATTACHES: TermAttach[] = ["path", "mention", "off"];

/** Who the mouse belongs to inside the attached screen: the panel, which
 *  selects text with it, or the session, which is being driven by it. One
 *  screen cannot do both — mouse reporting takes every press — so this is a
 *  choice, made once and kept. */
export type TermMouse = "select" | "session";

export const TERM_MICE: TermMouse[] = ["select", "session"];

/** Which of the two views a session opens in. `session` draws the
 *  conversation from the transcript; `terminal` is `claude attach` itself. */
export type SessionView = "session" | "terminal";

export const SESSION_VIEWS: SessionView[] = ["session", "terminal"];

export function isSessionView(v: unknown): v is SessionView {
  return v === "session" || v === "terminal";
}

export function isTermMouse(v: unknown): v is TermMouse {
  return v === "select" || v === "session";
}

/** The shape the caret takes in the attached screen. A bar reads as "typing
 *  happens elsewhere", which is true when the input line is on; a block is
 *  what a TUI expects to be driving. */
export type TermCursor = "bar" | "block" | "underline";

export const TERM_CURSORS: TermCursor[] = ["bar", "block", "underline"];

export function isTermCursor(v: unknown): v is TermCursor {
  return v === "bar" || v === "block" || v === "underline";
}

/** How much air the attached screen leaves between rows. A TUI draws boxes
 *  with its own characters, and anything above 1.0 opens hairlines in them —
 *  so "tight" is the honest default and the looser steps are opt-in. */
export type TermSpacing = "tight" | "normal" | "airy";

export const TERM_SPACINGS: TermSpacing[] = ["tight", "normal", "airy"];

export function isTermSpacing(v: unknown): v is TermSpacing {
  return v === "tight" || v === "normal" || v === "airy";
}

/** Line height per step, as xterm takes it: a multiple of the cell. */
export const TERM_LINE_HEIGHT: Record<TermSpacing, number> = {
  tight: 1,
  normal: 1.15,
  airy: 1.3,
};

export const TERM_FONT_MIN = 9;
export const TERM_FONT_MAX = 20;

export function clampTermFont(px: number): number {
  if (!Number.isFinite(px)) return 13;
  return Math.min(TERM_FONT_MAX, Math.max(TERM_FONT_MIN, Math.round(px)));
}

/** How much the diagnostic log writes down. The same four names `log.rs`
 *  parses, in the same order: a line is kept when its level is at or below
 *  this one. */
export type LogLevel = "error" | "warn" | "info" | "debug";

export const LOG_LEVELS: LogLevel[] = ["error", "warn", "info", "debug"];

export function isLogLevel(v: unknown): v is LogLevel {
  return v === "error" || v === "warn" || v === "info" || v === "debug";
}

export type Density = "compact" | "normal" | "relaxed" | "fit";
export type SortDir = "asc" | "desc";

export type ColumnKey =
  | "state"
  | "name"
  | "project"
  | "doing"
  | "context"
  | "cpu"
  | "mem"
  | "source"
  | "idle"
  | "uptime"
  | "model"
  | "branch"
  | "git"
  | "effort"
  | "cache"
  | "burn"
  | "spend"
  | "cost";

export interface ColumnDef {
  key: ColumnKey;
  /** Column width in the fixed table layout; `null` takes the slack. */
  width: number | null;
  align: "left" | "right";
  /** Columns the user cannot hide: without state and name a row says nothing. */
  locked?: boolean;
  /** Off until the user asks for it: useful, but not on every fleet. */
  optional?: boolean;
  /** Narrowest the grip may drag it, per column — a badge needs more room
   *  than a number. */
  min?: number;
}

export const COLUMNS: ColumnDef[] = [
  { key: "state", width: 118, align: "left", locked: true },
  { key: "name", width: 120, align: "left", locked: true },
  { key: "project", width: 190, align: "left" },
  { key: "doing", width: null, align: "left" },
  { key: "context", width: 104, align: "right" },
  { key: "cpu", width: 68, align: "right" },
  { key: "mem", width: 68, align: "right" },
  { key: "source", width: 132, align: "left" },
  { key: "idle", width: 68, align: "right" },
  { key: "uptime", width: 68, align: "right" },
  { key: "model", width: 150, align: "left", optional: true },
  { key: "branch", width: 130, align: "left", optional: true },
  { key: "git", width: 96, align: "left", optional: true, min: 72 },
  { key: "effort", width: 86, align: "left", optional: true },
  { key: "cache", width: 72, align: "right", optional: true },
  { key: "burn", width: 86, align: "right", optional: true },
  { key: "spend", width: 86, align: "right", optional: true },
  { key: "cost", width: 82, align: "right", optional: true },
];

export const COLUMN_DEF: Record<ColumnKey, ColumnDef> = Object.fromEntries(
  COLUMNS.map((c) => [c.key, c])
) as Record<ColumnKey, ColumnDef>;

/** Width bounds for the grip. The floor keeps a header label readable; the
 *  ceiling keeps one column from pushing every other off the screen. */
export const WIDTH_MIN = 48;
export const WIDTH_MAX = 720;

/** Width the slack column falls back to once it is given one of its own. */
const SLACK_DEFAULT = 320;

export function clampWidth(key: ColumnKey, px: number): number {
  const floor = Math.max(WIDTH_MIN, COLUMN_DEF[key].min ?? WIDTH_MIN);
  return Math.min(WIDTH_MAX, Math.max(floor, Math.round(px)));
}

/** The width a column is drawn at: the user's own if they set one, else the
 *  built-in — and `null` only for the slack column while it is untouched. */
export function widthOf(key: ColumnKey): number | null {
  const stored = prefs.colWidths[key];
  if (typeof stored === "number" && stored > 0) return clampWidth(key, stored);
  return COLUMN_DEF[key].width;
}

/** What a drag starts from: the slack column has no width to read off the
 *  defaults, so it starts from where it is actually drawn. */
export function widthFloor(key: ColumnKey, measured: number): number {
  return widthOf(key) ?? Math.round(measured || SLACK_DEFAULT);
}

/** The action column holds buttons, not text, so it has a floor of its own:
 *  narrower than this and the controls are clipped rather than ellipsized. */
export const ACT_MIN = 60;

/** A ceiling on auto-continue rounds. An unbounded loop is a bill, not a
 *  feature; a session that needs more can simply be armed again. */
export const ROUNDS_MAX = 50;

/** The fallback an earlier build filled in for everyone. Dropped on load. */
const LEGACY_FALLBACK =
  "Continue with the next phase. Read the plan and progress files in the repository first.";

/** Ceiling on the quiet window, matching `COOLDOWN_MAX` on the host: a typo of
 *  a few extra zeroes should not switch notifications off for the day. */
export const COOLDOWN_MAX = 3600;

/** The notification switches that answer "which event", as opposed to the
 *  ones that answer "how loud". Settings renders exactly these. */
export type NotifyEvent =
  | "needsYou"
  | "finished"
  | "died"
  | "context85";

export function clampCooldown(sec: number): number {
  if (!Number.isFinite(sec)) return 60;
  return Math.min(COOLDOWN_MAX, Math.max(0, Math.round(sec)));
}

/** Width bounds for the drawer's grip. The floor keeps a line readable; the
 *  ceiling leaves the table something to be. One width for both panels: it is
 *  one drawer, and a width that jumped when the tab changed would read as the
 *  panel resizing itself. */
export const DRAWER_WIDTH_MIN = 240;
export const DRAWER_WIDTH_MAX = 720;
export const DRAWER_WIDTH_DEFAULT = 340;

export function clampDrawerWidth(px: number): number {
  if (!Number.isFinite(px)) return DRAWER_WIDTH_DEFAULT;
  return Math.min(DRAWER_WIDTH_MAX, Math.max(DRAWER_WIDTH_MIN, Math.round(px)));
}

/** How much context a file diff is asked for. The ceiling is the host's own
 *  (`diff.rs`), which clamps the same way on the other side; 0 is allowed —
 *  changes with nothing around them is a legitimate thing to want. */
export const DIFF_CONTEXT_MAX = 20;

export function clampDiffContext(n: number): number {
  if (!Number.isFinite(n)) return 3;
  return Math.min(DIFF_CONTEXT_MAX, Math.max(0, Math.round(n)));
}

export function clampRounds(n: number): number {
  return Math.min(ROUNDS_MAX, Math.max(1, Math.round(n)));
}

export function setActWidth(px: number): void {
  prefs.actWidth = Math.min(WIDTH_MAX, Math.max(ACT_MIN, Math.round(px)));
  persist();
}

export function resetActWidth(): void {
  prefs.actWidth = null;
  persist();
}

export function setColWidth(key: ColumnKey, px: number): void {
  prefs.colWidths[key] = clampWidth(key, px);
  persist();
}

/** Back to the built-in width — for one column, or for every one of them. */
export function resetColWidth(key?: ColumnKey): void {
  if (key) {
    delete prefs.colWidths[key];
  } else {
    for (const k of Object.keys(prefs.colWidths)) delete prefs.colWidths[k as ColumnKey];
    // "Every column" includes the one holding the buttons.
    prefs.actWidth = null;
  }
  persist();
}

/** The tiers the inferred window picks between, and so the ones to pin to. */
export const WINDOW_TIERS = [200_000, 1_000_000];

/** Key under which an override applies to every model without one of its own. */
export const ANY_MODEL = "*";

/** How many queued jobs may run at once. The ceiling is the host's own
 *  (`queue.rs`), which clamps the same way on the other side; each job is a
 *  Claude session with a pty behind it, so this is not a number to let run
 *  away. One is a legitimate choice: a strictly serial queue. */
export const CONCURRENCY_MIN = 1;
export const CONCURRENCY_MAX = 8;
const CONCURRENCY_DEFAULT = 2;

export function clampConcurrency(n: number): number {
  if (!Number.isFinite(n)) return CONCURRENCY_DEFAULT;
  return Math.min(CONCURRENCY_MAX, Math.max(CONCURRENCY_MIN, Math.round(n)));
}

/** The states a row can be in, for validating a stored filter. */
const STATES: SessionState[] = [
  "working",
  "idle",
  "needs_you",
  "asleep",
  "unknown",
];

/** One Claude account to read the allowance of. `configDir` empty means the
 *  directory the CLI itself would use — `CLAUDE_CONFIG_DIR`, else
 *  `~/.claude` — which is the only account a file written before this existed
 *  describes. Read by the host as well as the panel: `quota.rs` parses this
 *  block out of the stored file. */
export interface Account {
  id: string;
  label: string;
  configDir: string;
}

/** Every confirmation the panel can be told to stop asking for. A dialog
 *  that can be silenced has to be named somewhere both the dialog and the
 *  stored file agree on, and an action with no key here is always confirmed.
 *
 *  `term.kill` is deliberately apart from `term.detach`: one ends an attach
 *  client and leaves the session running, the other ends a shell and whatever
 *  is running inside it. Silencing the harmless one should not silence the
 *  other. */
export const CONFIRM_KEYS = [
  "stop",
  "remove",
  "queue.clear",
  "term.detach",
  "term.kill",
] as const;

export type ConfirmKey = (typeof CONFIRM_KEYS)[number];

export function isConfirmKey(v: unknown): v is ConfirmKey {
  return CONFIRM_KEYS.includes(v as ConfirmKey);
}

export interface Prefs {
  theme: Theme;
  density: Density;
  /** Order is the column order; `visible` hides without forgetting the place. */
  columns: { key: ColumnKey; visible: boolean }[];
  sort: { key: ColumnKey; dir: SortDir };
  /** Per-column width in pixels, as the header grip left it. A column with no
   *  entry is drawn at its built-in width. */
  colWidths: Partial<Record<ColumnKey, number>>;
  /** The action column's width, when the grip has been used on it. Null means
   *  it is sized from the buttons that are switched on. */
  actWidth: number | null;
  filter: { states: SessionState[]; query: string; compact: boolean };
  /** Model id (or `*`) to a pinned context window, replacing the inference. */
  windows: Record<string, number>;
  /** Height of the attached terminal, in pixels, as the grip left it. */
  termHeight: number;
  /** Hide the terminal panel as soon as something outside it is clicked. On
   *  by default: the panel is a peek at one session, and reaching for the
   *  table is as clear a way of saying "done with it" as the Hide button. */
  termAutoHide: boolean;
  /** How an attached or dropped file enters the prompt. `path` is the quoted
   *  path, `mention` is Claude Code's `@path`, `off` takes the attach button
   *  and the drop target away. */
  termAttach: TermAttach;
  /** Who owns the mouse in the attached screen. */
  termMouse: TermMouse;
  /** Which view a session opens in. */
  sessionView: SessionView;
  /** Point size of the attached screen. Its own setting rather than the UI
   *  font: a terminal is read at a different distance from a table. */
  termFont: number;
  /** Row spacing in the attached screen. */
  termSpacing: TermSpacing;
  /** Caret shape in the attached screen. */
  termCursor: TermCursor;
  /** Blink the caret. Off is the calmer screen; on is the one you can find. */
  termBlink: boolean;
  /** Sleep and save the whole fleet when FleetView closes, and bring it back
   *  where it left off on the next start. On by default: a panel that is shut
   *  for the night should not leave a fleet of daemons running behind it, and
   *  the restore is what makes closing it free. Switching this off puts the
   *  manual save button back in the header. */
  autoSave: boolean;
  /** Put an idle session to sleep by itself once it has been quiet for the
   *  window in `autosleep.ts`. Off until asked for: stopping a process is
   *  not something a default should decide. */
  autoSleep: boolean;
  /** Minutes a session must have been quiet before auto-sleep takes it.
   *  Zero — the default — sleeps it as soon as it is done. */
  autoSleepMinutes: number;
  /** Local Windows toasts for sessions that need an answer or are done. Off
   *  until asked for, and never leaves this machine — the host reads this
   *  subtree out of the stored file itself, so the switches take effect
   *  whether or not the window is in front. */
  notify: {
    enabled: boolean;
    needsYou: boolean;
    finished: boolean;
    died: boolean;
    context85: boolean;
    sound: boolean;
    /** Stay quiet while the FleetView window has focus. */
    onlyWhenHidden: boolean;
    /** Shortest gap between two toasts about the same session. */
    cooldownSec: number;
  };
  /** The diagnostic log: off until a problem needs chasing, and then the one
   *  thing the user can send that says what the panel was doing. The host
   *  reads this subtree out of the stored file itself — see `log.rs` — so the
   *  switch takes effect whether or not the window is still answering.
   *
   *  `dir` empty means FleetView's own state directory. A directory of their
   *  own is here because the state directory is buried three folders deep in
   *  the user's profile, and somewhere they can find is half of being able to
   *  attach it to a message. */
  logging: {
    enabled: boolean;
    level: LogLevel;
    dir: string;
  };
  /** The drawer on the right, shared by the feed and the diff: whether it is
   *  open, how wide the grip left it, and which of the two it is showing. The
   *  geometry is here rather than under `feed` because there is one drawer. */
  drawer: {
    open: boolean;
    width: number;
    tab: DrawerTab;
  };
  /** The feed panel: which kinds of event it lists. */
  feed: {
    types: FeedKind[];
  };
  /** The diff panel: how much context to ask for, and whether a long line
   *  wraps or scrolls. Which side is shown — the index or the working tree
   *  — is not here: that is a question about the moment, not a setting. */
  diff: {
    context: number;
    wrap: boolean;
  };
  /** The queue. Only the concurrency limit is a setting: the host reads this
   *  block the way `notify.rs` reads its own, and the two timings behind
   *  "is this job finished" are deliberately not here — that decision is not
   *  something to let anyone tune their way into getting wrong. */
  queue: {
    concurrency: number;
  };
  /** Accounts whose allowance the header shows, in their own order. Empty —
   *  the default — is the one account the CLI would use itself, which is the
   *  whole of what earlier builds read, so an untouched file behaves exactly
   *  as it did. */
  accounts: Account[];
  /** Directories the user keeps around to start sessions in, in their own
   *  order. Unlike the fleet's own cwds these survive every session ending. */
  savedDirs: string[];
  /** Sessions set to carry themselves across phases, by session id: the
   *  prompt to send after a `/clear`, and how many rounds are left — null
   *  for a session the user asked to run until it is stopped by hand. */
  autoContinue: Record<string, { prompt: string; left: number | null }>;
  /** Confirmations the user has told not to ask again, by the dialog's own
   *  key. A key set here runs its action on the first click; the keys
   *  themselves are the ones in `CONFIRM_KEYS`, and an unknown one is
   *  dropped on load so a stale file cannot silence a dialog this build
   *  still means to show. */
  confirmSkip: Partial<Record<ConfirmKey, boolean>>;
  /** Which of a row's buttons are shown. A control switched off is not
   *  rendered at all, and the action column narrows by what it took. */
  actions: Record<RowControl, boolean>;
  /** What a new background session starts with unless the dialog is changed.
   *  Empty means whatever the CLI would have picked. A fleet of routine jobs
   *  started at low effort on a small model costs a fraction of one started
   *  at the defaults, and this is the only place that choice can be made
   *  once rather than every time. */
  newSession: {
    model: string;
    effort: string;
    remoteControl: boolean;
    /** Arm the next session for auto-continue, and with what. */
    autoContinue: boolean;
    continuePrompt: string;
    continueRounds: number;
    /** Ignore the round count and keep going until stopped. */
    continueUnlimited: boolean;
    /** The bulk tab: how many sessions, and the name pattern they are
     *  numbered under. */
    bulkCount: number;
    bulkName: string;
  };
}

export function defaults(): Prefs {
  return {
    theme: "system",
    density: "normal",
    columns: COLUMNS.map((c) => ({ key: c.key, visible: !c.optional })),
    // State first: the point of the panel is to see what is waiting on you.
    sort: { key: "state", dir: "asc" },
    colWidths: {},
    actWidth: null,
    filter: { states: [], query: "", compact: false },
    windows: {},
    termHeight: 320,
    termAutoHide: true,
    termAttach: "path",
    termMouse: "select",
    sessionView: "session",
    termFont: 13,
    termSpacing: "tight",
    termCursor: "bar",
    termBlink: true,
    autoSave: true,
    autoSleep: false,
    autoSleepMinutes: 0,
    savedDirs: [],
    autoContinue: {},
    confirmSkip: {},
    // Mirrors `notify::Settings::default()` on the host, which is what
    // actually decides: a field missing from the file means the same thing on
    // both sides.
    notify: {
      enabled: false,
      needsYou: true,
      finished: true,
      died: true,
      // On a healthy session doing its job, so not something a default
      // interrupts for.
      context85: false,
      sound: true,
      onlyWhenHidden: true,
      cooldownSec: 60,
    },
    // Off, at the level the switch means when it is turned on: enough to
    // follow what the panel did without the per-call detail, which is only
    // wanted once a report is being chased.
    logging: { enabled: false, level: "info", dir: "" },
    // Closed, on the feed: the feed answers a question the user has without
    // having picked a row first.
    drawer: { open: false, width: DRAWER_WIDTH_DEFAULT, tab: "feed" },
    feed: {
      // Every kind listed. Steps are the noisy one and they are already
      // folded per session, so there is nothing a default needs to hide.
      types: [...FEED_KINDS],
    },
    // Three lines of context, the same default the tool itself uses, and long
    // lines scrolling rather than wrapping: a wrapped diff loses the one
    // alignment that makes it readable.
    diff: { context: 3, wrap: false },
    // Two at once: enough that a queue of independent work is not pointlessly
    // serial, few enough that the machine running them stays usable. The same
    // number `queue.rs` falls back to, because the host has to have an answer
    // before this file has been written once.
    queue: { concurrency: CONCURRENCY_DEFAULT },
    // Empty, not one explicit "default" entry: a list with something in it
    // means the user has been here, and the header only names accounts once
    // there is more than one to tell apart.
    accounts: [],
    newSession: {
      model: "",
      effort: "",
      remoteControl: false,
      autoContinue: false,
      // Empty on purpose: nothing is typed into a session that did not ask
      // for it. A fallback is something the user opts into, not a default
      // that answers questions on their behalf.
      continuePrompt: "",
      // A bounded number of rounds, never "until it runs out of money".
      continueRounds: 5,
      continueUnlimited: false,
      bulkCount: 3,
      bulkName: "",
    },
    // Everything on: a control is hidden because the user hid it, never
    // because a default decided they would not want it.
    actions: Object.fromEntries(ROW_CONTROLS.map((c) => [c, true])) as Record<
      RowControl,
      boolean
    >,
  };
}

/** Stored preferences are merged into the defaults, field by field, so a file
 *  written by an older build — or hand-edited — never leaves a hole.
 *
 *  Exported for its tests: it is the one function standing between a file
 *  anyone can edit and the rest of the panel. */
export function reconcile(stored: unknown): Prefs {
  const base = defaults();
  if (!stored || typeof stored !== "object") return base;
  const raw = stored as Partial<Prefs>;
  /** The same file read as the shape it had before the drawer moved out of
   *  `feed`. Kept as its own alias so the current shape stays honest. */
  const legacy = stored as { feed?: { open?: unknown; width?: unknown } };

  if (raw.theme === "light" || raw.theme === "dark" || raw.theme === "system") {
    base.theme = raw.theme;
  }
  if (
    raw.density === "compact" ||
    raw.density === "normal" ||
    raw.density === "relaxed" ||
    raw.density === "fit"
  ) {
    base.density = raw.density;
  }

  if (Array.isArray(raw.columns)) {
    const seen = new Set<ColumnKey>();
    const merged: Prefs["columns"] = [];
    for (const entry of raw.columns) {
      const def = entry && COLUMN_DEF[entry.key as ColumnKey];
      if (!def || seen.has(def.key)) continue;
      seen.add(def.key);
      merged.push({ key: def.key, visible: def.locked ? true : !!entry.visible });
    }
    // Columns added by a newer build land at the end rather than vanishing —
    // an optional one off, so an upgrade never rearranges a working table.
    for (const c of COLUMNS) {
      if (!seen.has(c.key)) merged.push({ key: c.key, visible: !c.optional });
    }
    base.columns = merged;
  }

  if (raw.sort && COLUMN_DEF[raw.sort.key as ColumnKey]) {
    base.sort = {
      key: raw.sort.key,
      dir: raw.sort.dir === "desc" ? "desc" : "asc",
    };
  }

  if (raw.colWidths && typeof raw.colWidths === "object") {
    for (const [key, px] of Object.entries(raw.colWidths)) {
      if (COLUMN_DEF[key as ColumnKey] && typeof px === "number" && px > 0) {
        base.colWidths[key as ColumnKey] = clampWidth(key as ColumnKey, px);
      }
    }
  }

  if (typeof raw.actWidth === "number" && raw.actWidth > 0) {
    base.actWidth = Math.min(WIDTH_MAX, Math.max(ACT_MIN, Math.round(raw.actWidth)));
  }

  if (raw.filter) {
    if (Array.isArray(raw.filter.states)) {
      // A state this build does not have would filter every row out, with
      // nothing on screen to say why — so only the known ones survive.
      base.filter.states = raw.filter.states.filter((s) => STATES.includes(s));
    }
    if (typeof raw.filter.query === "string") base.filter.query = raw.filter.query;
    base.filter.compact = !!raw.filter.compact;
  }

  if (raw.autoContinue && typeof raw.autoContinue === "object") {
    for (const [id, entry] of Object.entries(raw.autoContinue)) {
      if (!entry || typeof entry.prompt !== "string") continue;
      // The prompt may be empty — that is the handoff-only setting — and a
      // session armed by the build that filled it in for everyone is
      // migrated to it rather than carrying that text on.
      const prompt = entry.prompt === LEGACY_FALLBACK ? "" : entry.prompt;
      if (entry.left === null) {
        base.autoContinue[id] = { prompt, left: null };
        continue;
      }
      const left = typeof entry.left === "number" ? Math.round(entry.left) : 0;
      if (left <= 0) continue;
      base.autoContinue[id] = { prompt, left: Math.min(ROUNDS_MAX, left) };
    }
  }

  if (raw.actions) {
    for (const control of ROW_CONTROLS) {
      // Only an explicit false hides one, so a control added by a newer build
      // is on rather than missing.
      if (raw.actions[control] === false) base.actions[control] = false;
    }
  }

  if (raw.newSession) {
    if (typeof raw.newSession.model === "string") {
      base.newSession.model = raw.newSession.model;
    }
    if (typeof raw.newSession.effort === "string") {
      base.newSession.effort = raw.newSession.effort;
    }
    base.newSession.remoteControl = !!raw.newSession.remoteControl;
    base.newSession.autoContinue = !!raw.newSession.autoContinue;
    if (typeof raw.newSession.continuePrompt === "string") {
      // The build that shipped a fallback by default put this string in
      // everybody's preferences; nobody typed it, so it does not survive.
      const stored = raw.newSession.continuePrompt;
      base.newSession.continuePrompt = stored === LEGACY_FALLBACK ? "" : stored;
    }
    if (typeof raw.newSession.continueRounds === "number") {
      base.newSession.continueRounds = clampRounds(raw.newSession.continueRounds);
    }
    base.newSession.continueUnlimited = !!raw.newSession.continueUnlimited;
    if (typeof raw.newSession.bulkCount === "number") {
      base.newSession.bulkCount = clampCount(raw.newSession.bulkCount);
    }
    if (typeof raw.newSession.bulkName === "string") {
      base.newSession.bulkName = raw.newSession.bulkName;
    }
  }

  if (raw.windows && typeof raw.windows === "object") {
    for (const [model, limit] of Object.entries(raw.windows)) {
      if (typeof limit === "number" && limit > 0) base.windows[model] = limit;
    }
  }

  if (typeof raw.termHeight === "number") {
    base.termHeight = clampTermHeight(raw.termHeight);
  }

  if (typeof raw.termAutoHide === "boolean") {
    base.termAutoHide = raw.termAutoHide;
  }

  if (isTermAttach(raw.termAttach)) base.termAttach = raw.termAttach;

  if (isTermMouse(raw.termMouse)) base.termMouse = raw.termMouse;

  if (isSessionView(raw.sessionView)) base.sessionView = raw.sessionView;

  if (typeof raw.termFont === "number") {
    base.termFont = clampTermFont(raw.termFont);
  }

  if (isTermSpacing(raw.termSpacing)) base.termSpacing = raw.termSpacing;

  if (isTermCursor(raw.termCursor)) base.termCursor = raw.termCursor;

  if (typeof raw.termBlink === "boolean") base.termBlink = raw.termBlink;

  if (typeof raw.autoSave === "boolean") base.autoSave = raw.autoSave;

  if (raw.confirmSkip && typeof raw.confirmSkip === "object") {
    for (const [key, skip] of Object.entries(raw.confirmSkip)) {
      if (skip === true && isConfirmKey(key)) base.confirmSkip[key] = true;
    }
  }

  if (typeof raw.autoSleep === "boolean") base.autoSleep = raw.autoSleep;

  if (typeof raw.autoSleepMinutes === "number") {
    base.autoSleepMinutes = clampSleepMinutes(raw.autoSleepMinutes);
  }

  if (raw.notify && typeof raw.notify === "object") {
    const stored = raw.notify as Partial<Prefs["notify"]>;
    for (const key of [
      "enabled",
      "needsYou",
      "finished",
      "died",
      "context85",
      "sound",
      "onlyWhenHidden",
    ] as const) {
      // Only an actual boolean moves a switch, so a half-written file leaves
      // the defaults alone rather than reading as "off".
      if (typeof stored[key] === "boolean") base.notify[key] = stored[key];
    }
    if (typeof stored.cooldownSec === "number") {
      base.notify.cooldownSec = clampCooldown(stored.cooldownSec);
    }
  }

  if (raw.logging && typeof raw.logging === "object") {
    const stored = raw.logging as Partial<Prefs["logging"]>;
    if (typeof stored.enabled === "boolean") base.logging.enabled = stored.enabled;
    if (isLogLevel(stored.level)) base.logging.level = stored.level;
    // Trimmed, so a path pasted with a trailing space is the same path. An
    // empty one is the default directory, which is also what a file written
    // before this existed says.
    if (typeof stored.dir === "string") base.logging.dir = stored.dir.trim();
  }

  if (raw.drawer && typeof raw.drawer === "object") {
    if (typeof raw.drawer.open === "boolean") base.drawer.open = raw.drawer.open;
    if (typeof raw.drawer.width === "number") {
      base.drawer.width = clampDrawerWidth(raw.drawer.width);
    }
    if (isDrawerTab(raw.drawer.tab)) base.drawer.tab = raw.drawer.tab;
  }

  if (raw.diff && typeof raw.diff === "object") {
    if (typeof raw.diff.context === "number") {
      base.diff.context = clampDiffContext(raw.diff.context);
    }
    if (typeof raw.diff.wrap === "boolean") base.diff.wrap = raw.diff.wrap;
  }

  if (raw.queue && typeof raw.queue === "object") {
    if (typeof raw.queue.concurrency === "number") {
      base.queue.concurrency = clampConcurrency(raw.queue.concurrency);
    }
  }

  if (raw.feed && typeof raw.feed === "object") {
    const stored = raw.feed as Partial<Prefs["feed"]>;
    // The drawer's geometry lived under `feed` before the diff shared it. A
    // file written then still says where the user had left the drawer, and
    // ignoring it would close a drawer they had open.
    if (typeof legacy.feed?.open === "boolean" && raw.drawer === undefined) {
      base.drawer.open = legacy.feed.open;
    }
    if (typeof legacy.feed?.width === "number" && raw.drawer === undefined) {
      base.drawer.width = clampDrawerWidth(legacy.feed.width);
    }
    if (Array.isArray(stored.types)) {
      // A kind this build does not know would filter rows out with nothing on
      // screen to say why; an empty list after that is "show nothing", which
      // is a thing the user can legitimately ask for.
      base.feed.types = stored.types.filter((k) => FEED_KINDS.includes(k));
    }
  }

  if (Array.isArray(raw.accounts)) {
    const seen = new Set<string>();
    for (const entry of raw.accounts) {
      if (!entry || typeof entry !== "object") continue;
      const id = typeof entry.id === "string" ? entry.id.trim() : "";
      // Without an id there is no key to draw a gauge under, and a duplicate
      // would draw one row twice; both are dropped on their own, as the host
      // drops them (see `quota.rs`).
      if (!id || seen.has(id)) continue;
      seen.add(id);
      base.accounts.push({
        id,
        label: typeof entry.label === "string" ? entry.label.trim() : "",
        configDir: typeof entry.configDir === "string" ? entry.configDir.trim() : "",
      });
      if (base.accounts.length === ACCOUNTS_MAX) break;
    }
  }

  if (Array.isArray(raw.savedDirs)) {
    const seen = new Set<string>();
    for (const dir of raw.savedDirs) {
      const path = typeof dir === "string" ? dir.trim() : "";
      if (!path || seen.has(path)) continue;
      seen.add(path);
      base.savedDirs.push(path);
    }
  }

  return base;
}

export const prefs = $state<Prefs>(defaults());

let loaded = false;
let pending: ReturnType<typeof setTimeout> | null = null;

export async function loadPrefs(): Promise<void> {
  const text = await call<string | null>("load_prefs");
  if (text) Object.assign(prefs, reconcile(JSON.parse(text)));
  loaded = true;
}

/** Writes are coalesced: dragging a column or holding a radio key would
 *  otherwise hit the disk once per keystroke. Nothing is written before the
 *  stored file has been read, so a slow load cannot be overwritten by
 *  defaults. */
export function persist(): void {
  if (!loaded) return;
  if (pending) clearTimeout(pending);
  const snapshot = JSON.stringify(prefs);
  pending = setTimeout(() => {
    pending = null;
    void call("save_prefs", { json: snapshot }).catch(() => {});
  }, 250);
}

/** Whether this confirmation still gets asked. */
export function confirmSkipped(key: ConfirmKey): boolean {
  return prefs.confirmSkip[key] === true;
}

/** Remembers "don't ask again" for one dialog. Written through `persist`, so
 *  the next run opens with the same answer. */
export function skipConfirm(key: ConfirmKey): void {
  prefs.confirmSkip[key] = true;
  persist();
}

/** Puts every silenced confirmation back. The way out of a dialog that was
 *  dismissed once and is now needed again — without it, "don't ask again" is
 *  a one-way door. */
export function restoreConfirms(): void {
  for (const key of Object.keys(prefs.confirmSkip) as ConfirmKey[]) {
    delete prefs.confirmSkip[key];
  }
  persist();
}

/** How many confirmations are currently silenced, for Settings to say so. */
export function skippedConfirmCount(): number {
  return CONFIRM_KEYS.filter((key) => prefs.confirmSkip[key] === true).length;
}

/** The window to measure a session against: its model's pin, the catch-all
 *  pin, else the inference that came with the transcript. */
export function windowFor(model: string | null, inferred: number): number {
  const pinned = (model && prefs.windows[model]) || prefs.windows[ANY_MODEL];
  return pinned && pinned > 0 ? pinned : inferred;
}

export function isPinned(model: string | null): boolean {
  return !!((model && prefs.windows[model]) || prefs.windows[ANY_MODEL]);
}

/** The terminal keeps a usable screen and never swallows the table, whatever
 *  the stored file says and however far the grip is dragged. */
export const TERM_MIN = 120;

/** A whole number of minutes, nothing negative, and a day at the top: the
 *  field is typed into, and a delay longer than that is a rule that never
 *  fires. */
export const SLEEP_MINUTES_MAX = 1440;

export function clampSleepMinutes(min: number): number {
  if (!Number.isFinite(min)) return 0;
  return Math.min(SLEEP_MINUTES_MAX, Math.max(0, Math.round(min)));
}

export function clampTermHeight(px: number): number {
  const room = typeof window === "undefined" ? Infinity : window.innerHeight - 180;
  const max = Math.max(TERM_MIN, room);
  return Math.min(max, Math.max(TERM_MIN, Math.round(px)));
}

export function setDrawerOpen(open: boolean): void {
  prefs.drawer.open = open;
  persist();
}

/** Opening the drawer on a given panel: the header's two buttons both open
 *  it, and pressing the one already showing closes it again. */
export function setDrawerTab(tab: DrawerTab): void {
  prefs.drawer.tab = tab;
  prefs.drawer.open = true;
  persist();
}

export function setDrawerWidth(px: number): void {
  prefs.drawer.width = clampDrawerWidth(px);
  persist();
}

export function setDiffContext(n: number): void {
  prefs.diff.context = clampDiffContext(n);
  persist();
}

/** The limit the host plans within. Returns what was actually stored: the
 *  field shows the clamp rather than what was typed into it. The host picks
 *  the new limit up as the file is saved, so it holds the next job back and
 *  not the one after a restart. */
export function setConcurrency(n: number): number {
  prefs.queue.concurrency = clampConcurrency(n);
  persist();
  return prefs.queue.concurrency;
}

export function setDiffWrap(wrap: boolean): void {
  prefs.diff.wrap = wrap;
  persist();
}

/** Ceiling on the account list, the same one the host enforces: each account
 *  costs file reads on the sampler's timer, and a list this long is a mistake
 *  rather than a fleet. */
export const ACCOUNTS_MAX = 8;

/** The id the account standing for the CLI's own directory carries, matching
 *  `quota::DEFAULT_ID`. */
export const DEFAULT_ACCOUNT = "default";

/** Adds an account and returns its generated id, or null when the list is
 *  full. The id is generated here rather than typed: it is a key, and a user
 *  renaming their account should not orphan the row.
 *
 *  Adding the first one seeds a second entry for the account that was already
 *  being read, because a non-empty list is the whole list — without it, adding
 *  a second account would take the first one's gauges off the header. */
export function addAccount(label: string, configDir: string): string | null {
  if (!prefs.accounts.length) {
    prefs.accounts.push({ id: DEFAULT_ACCOUNT, label: "", configDir: "" });
  }
  if (prefs.accounts.length >= ACCOUNTS_MAX) {
    persist();
    return null;
  }
  const id = `a${Date.now().toString(36)}${Math.floor(Math.random() * 1296)
    .toString(36)
    .padStart(2, "0")}`;
  prefs.accounts.push({ id, label: label.trim(), configDir: configDir.trim() });
  persist();
  return id;
}

export function removeAccount(id: string): void {
  const at = prefs.accounts.findIndex((a) => a.id === id);
  if (at < 0) return;
  prefs.accounts.splice(at, 1);
  persist();
}

export function setAccountLabel(id: string, label: string): void {
  const account = prefs.accounts.find((a) => a.id === id);
  if (!account) return;
  account.label = label.trim();
  persist();
}

/** Saved directories are kept unique and in the user's order; a path already
 *  on the list is a no-op rather than a duplicate. */
export function addSavedDir(path: string): boolean {
  const dir = path.trim();
  if (!dir || prefs.savedDirs.includes(dir)) return false;
  prefs.savedDirs.push(dir);
  persist();
  return true;
}

export function removeSavedDir(path: string): void {
  const at = prefs.savedDirs.indexOf(path);
  if (at < 0) return;
  prefs.savedDirs.splice(at, 1);
  persist();
}

export function moveSavedDir(path: string, delta: number): void {
  const at = prefs.savedDirs.indexOf(path);
  const to = at + delta;
  if (at < 0 || to < 0 || to >= prefs.savedDirs.length) return;
  const [dir] = prefs.savedDirs.splice(at, 1);
  prefs.savedDirs.splice(to, 0, dir);
  persist();
}

/** Drops a column at an absolute position, which is what a drag knows; the
 *  arrows below say it in steps. */
export function moveColumnTo(key: ColumnKey, to: number): void {
  const at = prefs.columns.findIndex((c) => c.key === key);
  if (at < 0) return;
  const target = Math.max(0, Math.min(prefs.columns.length - 1, to));
  if (at === target) return;
  const [entry] = prefs.columns.splice(at, 1);
  prefs.columns.splice(target, 0, entry);
  persist();
}

export function moveColumn(key: ColumnKey, delta: number): void {
  const at = prefs.columns.findIndex((c) => c.key === key);
  const to = at + delta;
  if (at < 0 || to < 0 || to >= prefs.columns.length) return;
  const [entry] = prefs.columns.splice(at, 1);
  prefs.columns.splice(to, 0, entry);
  persist();
}
