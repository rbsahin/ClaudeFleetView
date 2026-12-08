import { call } from "./rpc";
import { t } from "./i18n";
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
  respawn: 59,
  stop: 41,
  remove: 54,
  show: 52,
};

export function actionLabel(action: Action): string {
  return t(`action.${action}`);
}

/** Only the destructive actions carry a warning; the rest return "" so the
 *  confirmation body can be left empty without a branch at the call site. */
export function actionWarning(action: Action): string {
  return action === "stop" || action === "remove" ? t(`warn.${action}`) : "";
}

/** Only a background session the CLI owns can be driven. An interactive one
 *  lives in somebody's terminal, and the panel can only point at it.
 *
 *  The registry writes `bg`; `claude agents --json` says `background`. Both
 *  are accepted, and the job id is the real test: without one there is nothing
 *  to address. */
export function isBackground(s: Session): boolean {
  const kind = (s.kind ?? "").toLowerCase();
  return !!s.jobId && (kind === "bg" || kind.includes("background"));
}

/** What a given session actually supports, so the UI can grey out the rest. */
export function allowed(s: Session): Action[] {
  // A shell in the session's own directory needs nothing from the CLI, so it
  // is offered for an observed session too: it writes to the filesystem, not
  // to the session.
  if (!isBackground(s)) return ["shell"];
  return ["attach", "shell", "logs", "respawn", "stop", "remove"];
}
