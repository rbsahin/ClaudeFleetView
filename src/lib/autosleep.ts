// Putting a session that stopped working down.
//
// A background session that has finished and sits waiting still holds its
// context in memory and a connection to the daemon. Sleep gives both back and
// keeps the conversation, so the only cost of being wrong is a wake — which is
// why this can fire on a timer at all.
//
// It is off until the user turns it on, and it is deliberately narrow: only a
// session the CLI owns, only one that is idle, and only once it has been quiet
// for the delay the user set — zero minutes meaning "as soon as it is done". A session with a question on screen is never slept —
// sleeping it would bury the question and ask it again, with no memory of
// having asked, which is the same failure `autocontinue.ts` guards against.

import { armed, holding, keyOf } from "./autocontinue";
import { allowed, isAsleep, sleepSession } from "./manage";
import { prefs } from "./prefs.svelte";
import type { Session } from "./types";

/** The delay the user set, in milliseconds. Zero — the default — is "the
 *  moment the work is finished": the session has nothing in hand, and waking
 *  it costs a wake, not the conversation. */
export function idleMs(): number {
  return Math.max(0, prefs.autoSleepMinutes) * 60_000;
}

/** A sleep that failed is tried again, but not on every list that arrives. */
const RETRY_MS = 60_000;

/** The whole rule, kept pure so it can be read and tested on its own:
 *
 *  - only what can be slept at all. An interactive session lives in somebody
 *    else's terminal and an observed one has no job id to address;
 *  - only an idle one. `working` is busy, and `needs_you`/`permission` mean a
 *    person is being waited on;
 *  - only once its last activity is `after` milliseconds old. A session that has recorded
 *    no activity is left alone: "no idea how long it has been quiet" is not
 *    grounds for stopping it. */
export function dueForSleep(
  sessions: Session[],
  at: number,
  after: number = 0
): Session[] {
  return sessions.filter((s) => {
    if (isAsleep(s) || s.state !== "idle") return false;
    if (!allowed(s).includes("sleep")) return false;
    return s.lastActivityAt !== null && at - s.lastActivityAt >= after;
  });
}

/** When each session was last asked to sleep, so a refusal is not retried in
 *  a loop, and which calls are still in flight. */
const tried = new Map<string, number>();
const sleeping = new Set<string>();

/** Driven by the session list, like `autocontinue.tick`: the list is both the
 *  clock and the evidence. `before` runs for each session about to sleep —
 *  the panel uses it to let go of a pty the host is about to kill. */
export function tick(sessions: Session[], before?: (s: Session) => void): void {
  if (!prefs.autoSleep) {
    tried.clear();
    return;
  }
  const at = Date.now();
  // A session that has left the fleet should not keep its cooldown for ever.
  const live = new Set(sessions.map((s) => s.sessionId));
  for (const id of tried.keys()) if (!live.has(id)) tried.delete(id);

  for (const s of dueForSleep(sessions, at, idleMs())) {
    const id = s.sessionId;
    if (sleeping.has(id) || at - (tried.get(id) ?? 0) < RETRY_MS) continue;
    // A session armed for auto-continue is idle between rounds, not done.
    // One automation must not switch off the other.
    if (armed(keyOf(s))) continue;
    // And the round that disarms is the one most at risk: the last prompt is
    // typed, the entry goes, and for the second before the session picks it
    // up the row reads as a finished session with nothing in hand. Sleeping
    // it there threw away the phase that was just asked for.
    if (holding(s, at)) continue;
    tried.set(id, at);
    sleeping.add(id);
    before?.(s);
    sleepSession(id)
      .catch((e) => {
        // Nothing on screen: this was not asked for now, and a report would
        // be a panel opening itself over whatever the user is reading.
        console.warn(`auto-sleep failed for ${s.name}:`, e);
      })
      .finally(() => sleeping.delete(id));
  }
}

/** Test seam: the module's memory of what it has already done. */
export function reset(): void {
  tried.clear();
  sleeping.clear();
}
