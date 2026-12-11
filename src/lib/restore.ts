import { call } from "./rpc";
import { startSession } from "./manage";
import type { Session } from "./types";

/** One background session, as the snapshot stored it. */
export interface Saved {
  sessionId: string;
  jobId: string | null;
  cwd: string;
  name: string | null;
  model: string | null;
  effort: string | null;
  remote: boolean;
}

export interface Snapshot {
  armed: boolean;
  /** Unix seconds; 0 when nothing is stored. */
  savedAt: number;
  sessions: Saved[];
}

export function restoreState(): Promise<Snapshot> {
  return call<Snapshot>("restore_state");
}

/** Saves the fleet as it stands and arms the restore. The host writes the
 *  file straight away, so a machine that never shuts down cleanly still has
 *  it on the next run. */
export function armRestore(): Promise<Snapshot> {
  return call<Snapshot>("arm_restore");
}

export function disarmRestore(): Promise<void> {
  return call<void>("disarm_restore");
}

/** Reads the snapshot and clears it: the restore happens once. */
export function takeRestore(): Promise<Snapshot> {
  return call<Snapshot>("take_restore");
}

/** What is actually worth bringing back.
 *
 *  A session already in the list is skipped rather than resumed: an exit that
 *  could not stop it, or a crash that never got the chance, would otherwise
 *  put a second copy of the same conversation in the fleet. */
export function pending(saved: Saved[], live: Session[]): Saved[] {
  const running = new Set(live.map((s) => s.sessionId));
  const seen = new Set<string>();
  return saved.filter((entry) => {
    if (!entry.sessionId || !entry.cwd) return false;
    if (running.has(entry.sessionId) || seen.has(entry.sessionId)) return false;
    seen.add(entry.sessionId);
    return true;
  });
}

/** Resumes each saved session, one at a time.
 *
 *  Sequentially on purpose: every spawn is a client arriving at the same
 *  daemon, and a fleet of them starting at once is exactly the burst that
 *  leaves its control channel wedged. Returns how many came back. */
export async function resume(
  entries: Saved[],
  onFail?: (entry: Saved, error: string) => void,
): Promise<number> {
  let brought = 0;
  for (const entry of entries) {
    try {
      await startSession({
        cwd: entry.cwd,
        prompt: null,
        model: entry.model,
        effort: entry.effort,
        name: entry.name,
        remoteControl: entry.remote,
        remoteName: null,
        resume: entry.sessionId,
      });
      brought += 1;
    } catch (e) {
      onFail?.(entry, String(e));
    }
  }
  return brought;
}
