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
import { describe, logWarn } from "./log";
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

/** How long a session that has just been woken is left alone, whatever the
 *  delay says.
 *
 *  A woken session resumes the conversation it was slept in the middle of, so
 *  the only activity its transcript has to offer is the old one — hours old by
 *  the time anybody wakes it. It comes back idle with a last activity older
 *  than any delay the user can set, which reads as "quiet long enough" the
 *  instant the row appears: the session was woken and put straight back to
 *  sleep, and from the outside the Wake button did nothing at all. So a wake
 *  buys a window nothing sleeps through, and after it the quiet is measured
 *  from the wake rather than from the conversation it resumed. */
const WAKE_GRACE_MS = 120_000;

/** When each session was last woken from this panel. */
const woken = new Map<string, number>();

/** Called by the panel the moment a wake is asked for — before the spawn
 *  returns, so the window covers the spawn itself as well. */
export function noteWake(sessionId: string, at: number = Date.now()): void {
  woken.set(sessionId, at);
}

/** What a session's quiet is measured from. Kept as a lookup so `dueForSleep`
 *  stays pure and testable. */
export function wokenAt(sessionId: string): number | undefined {
  return woken.get(sessionId);
}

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
  after: number = 0,
  wokeAt: (sessionId: string) => number | undefined = wokenAt
): Session[] {
  return sessions.filter((s) => {
    if (isAsleep(s) || s.state !== "idle") return false;
    if (!allowed(s).includes("sleep")) return false;
    if (s.lastActivityAt === null) return false;
    const woke = wokeAt(s.sessionId);
    // A session woken a moment ago is not a session that has gone quiet.
    if (woke !== undefined && at - woke < WAKE_GRACE_MS) return false;
    return at - Math.max(s.lastActivityAt, woke ?? 0) >= after;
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
  // The wake window outlives nothing: once the session is gone, so is it.
  for (const id of woken.keys()) if (!live.has(id)) woken.delete(id);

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
        // be a panel opening itself over whatever the user is reading. It
        // goes to the diagnostic log instead, which is where a background
        // failure that nobody was shown belongs.
        logWarn("autosleep", `${id} failed: ${describe(e)}`);
        console.warn(`auto-sleep failed for ${s.name}:`, e);
      })
      .finally(() => sleeping.delete(id));
  }
}

/** Test seam: the module's memory of what it has already done. */
export function reset(): void {
  tried.clear();
  sleeping.clear();
  woken.clear();
}
