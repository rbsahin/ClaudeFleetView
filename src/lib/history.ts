import { call } from "./rpc";
import { startSession, type SpawnResult } from "./manage";

/** A conversation that has already run, as the transcript on disk records it. */
export interface HistoryEntry {
  /** The session uuid, which is what a resume takes. */
  sessionId: string;
  cwd: string;
  branch: string | null;
  /** Last write to the transcript, in ms. */
  updatedAt: number;
  /** Its first real prompt; null when the session never got one. */
  summary: string | null;
}

/** Newest first. `limit` omitted lets the backend choose. */
export function sessionHistory(limit?: number): Promise<HistoryEntry[]> {
  return call<HistoryEntry[]>("session_history", { limit: limit ?? null });
}

/** Continues a past conversation in the background, in the directory it ran
 *  in. Nothing else is passed: the session keeps the model, effort and name it
 *  already had. */
export function resumeSession(entry: HistoryEntry): Promise<SpawnResult> {
  return startSession({
    cwd: entry.cwd,
    prompt: null,
    model: null,
    effort: null,
    name: null,
    remoteControl: false,
    remoteName: null,
    resume: entry.sessionId,
  });
}

/** The project a row belongs to: the directory's own name, which is what the
 *  work was about, with the branch when there is one. */
export function historyLabel(entry: HistoryEntry): string {
  const leaf =
    entry.cwd
      .split(/[\\/]/)
      .filter(Boolean)
      .pop() ?? entry.cwd;
  return entry.branch ? `${leaf} · ${entry.branch}` : leaf;
}

/** Matches a row against the filter box: the prompt, the path and the branch
 *  are all things a user would search by. */
export function matches(entry: HistoryEntry, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return [entry.summary, entry.cwd, entry.branch, entry.sessionId]
    .filter((field): field is string => !!field)
    .some((field) => field.toLowerCase().includes(needle));
}
