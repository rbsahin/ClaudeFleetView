import { call } from "./rpc";
import { has, t } from "./i18n";
import type { Session } from "./types";

export interface SpawnRequest {
  cwd: string;
  prompt: string | null;
  model: string | null;
  effort: string | null;
  /** Display name for the session, as `/rename` sets it; null to let the CLI
   *  name it from what the session turns out to be doing. */
  name: string | null;
  /** Start it under Remote Control, so claude.ai can drive it too. */
  remoteControl: boolean;
  /** What it is called there; null for a name derived from the directory. */
  remoteName: string | null;
  /** A past conversation to continue, by session uuid, instead of starting a
   *  fresh one. Omitted for a new session. */
  resume?: string | null;
}

export interface SpawnResult {
  id: string;
  output: string;
}

export function startSession(req: SpawnRequest): Promise<SpawnResult> {
  return call<SpawnResult>("start_session", { req });
}

/** `claude logs` replays the raw terminal stream, escapes and all. The report
 *  strip is plain text, so the control sequences are stripped out rather than
 *  shown as mojibake; a cursor-addressed redraw collapses to its last state,
 *  which is what a log reader wants anyway. */
export function stripAnsi(raw: string): string {
  return raw
    // CSI and the rest of the two-character escapes.
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "")
    // OSC strings, terminated by BEL or ST.
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b[@-_]/g, "")
    // Line endings, in two steps: a CRLF is one break, and a bare CR is a
    // redraw in place, which reads as a break of its own. Normalising the pair
    // first is what keeps its carriage return out of the text — matching only
    // the bare one left every CRLF's `\r` in the report.
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    // Three blank lines in a row say nothing the second one did not.
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** The conversation itself, read off the transcript rather than from the CLI:
 *  it needs no process and no job id, so it works for a sleeping session too.
 *  Already plain text — no escapes to strip. */
export function sessionTranscript(
  sessionId: string,
  cwd: string,
): Promise<string> {
  return call<string>("session_transcript", { id: sessionId, cwd });
}

export async function sessionLogs(id: string): Promise<string> {
  return stripAnsi(await call<string>("session_logs", { id }));
}

export function stopSession(id: string): Promise<string> {
  return call<string>("stop_session", { id });
}

export function removeSession(id: string): Promise<string> {
  return call<string>("remove_session", { id });
}

export function respawnSession(id: string): Promise<string> {
  return call<string>("respawn_session", { id });
}

/** Stops the session but keeps its row: no process, no memory, no client on
 *  the daemon, and `wakeSession` picks the conversation back up. Keyed by
 *  session id, not job id — the job id dies with the process. */
export function sleepSession(sessionId: string): Promise<string> {
  return call<string>("sleep_session", { id: sessionId });
}

export function wakeSession(sessionId: string): Promise<SpawnResult> {
  return call<SpawnResult>("wake_session", { id: sessionId });
}

/** Drops a sleeping session from the list without waking it. The conversation
 *  stays in History. */
export function discardSleeping(sessionId: string): Promise<void> {
  return call<void>("discard_sleeping", { id: sessionId });
}

export function terminalKeys(): Promise<string[]> {
  return call<string[]>("terminal_keys");
}

/** Kills a hosted pty. Closing the panel does not: only this does. */
export function terminalClose(key: string): Promise<void> {
  return call<void>("terminal_close", { key });
}

/** The destructive actions. Each one is confirmed before it runs. */
export type Action =
  | "attach"
  | "shell"
  | "logs"
  | "transcript"
  | "sleep"
  | "wake"
  | "stop"
  | "respawn"
  | "remove";

export const DESTRUCTIVE: Action[] = ["stop", "remove"];

/** Every control a row can carry, in the order they appear. `show` is not an
 *  action the CLI takes — it raises the session's own window — but it is a
 *  button on the row, so it is switched on and off with the rest. */
export type RowControl = Action | "show";

export const ROW_CONTROLS: RowControl[] = [
  "attach",
  "shell",
  "logs",
  "transcript",
  "sleep",
  "wake",
  "respawn",
  "stop",
  "remove",
  "show",
];

/** Roughly what each button occupies, label and padding. Only the first paint
 *  uses these: once a row is on screen the column is sized from what the
 *  controls actually measure. */
export const CONTROL_WIDTH: Record<RowControl, number> = {
  attach: 52,
  shell: 46,
  logs: 41,
  transcript: 74,
  sleep: 50,
  wake: 48,
  respawn: 59,
  stop: 41,
  remove: 54,
  show: 52,
};

export function actionLabel(action: Action): string {
  return t(`action.${action}`);
}

/** What a button says when hovered, for an action whose name does not say
 *  enough on its own. Falls back to the label, which is what every action had
 *  before any of them carried a hint. */
export function actionHint(action: Action): string {
  const key = `action.${action}Hint`;
  return has(key) ? t(key) : actionLabel(action);
}

/** Only the destructive actions carry a warning; the rest return "" so the
 *  confirmation body can be left empty without a branch at the call site.
 *
 *  Removing a sleeping session deletes nothing — the process is already gone
 *  and the conversation stays in History — so it gets its own, milder line. */
export function actionWarning(action: Action, session?: Session): string {
  if (action === "remove" && session && isAsleep(session)) {
    return t("warn.removeAsleep");
  }
  return action === "stop" || action === "remove" ? t(`warn.${action}`) : "";
}

/** Only a background session the CLI owns can be driven. An interactive one
 *  lives in somebody's terminal, and the panel can only point at it.
 *
 *  The registry writes `bg`; `claude agents --json` says `background`. Both
 *  are accepted, and the job id is the real test: without one there is nothing
 *  to address. */
/** Stopped on purpose and kept in the list. It has no process and no job id,
 *  so every CLI action but waking it is off. */
export function isAsleep(s: Session): boolean {
  return s.state === "asleep";
}

export function isBackground(s: Session): boolean {
  const kind = (s.kind ?? "").toLowerCase();
  return !!s.jobId && (kind === "bg" || kind.includes("background"));
}

/** What a given session actually supports, so the UI can grey out the rest. */
export function allowed(s: Session): Action[] {
  // A sleeping session is a conversation on disk: wake it, open a shell where
  // it ran, or drop the row. Nothing else has a process to talk to.
  if (isAsleep(s)) return ["wake", "transcript", "shell", "remove"];
  // A shell in the session's own directory needs nothing from the CLI, so it
  // is offered for an observed session too: it writes to the filesystem, not
  // to the session.
  // Reading the transcript needs no process, so an observed session gets it
  // as well: it is the one thing the panel can do with somebody else's.
  if (!isBackground(s)) return ["shell", "transcript"];
  return [
    "attach",
    "shell",
    "logs",
    "transcript",
    "sleep",
    "respawn",
    "stop",
    "remove",
  ];
}
