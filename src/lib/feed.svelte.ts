/** The feed's buffer: what the panel remembers of the `watch` stream.
 *
 *  A ring, newest last, capped at `FEED_MAX`. The host will keep its own copy
 *  on disk later (plan § 2); until then this is the whole memory, and it dies
 *  with the page.
 *
 *  Two things it is careful about, both of them the stream's own noise:
 *
 *  - **The first batch.** The detector's first scan has never seen any session,
 *    so it reports every one of them as `Started` — a hello, not news. Only a
 *    consumer knows how to recognise that, and here it is the first batch to
 *    arrive. Its `started` lines are dropped; anything else in it is real and
 *    kept.
 *  - **Steps.** A working session rewrites its status several times a second.
 *    Consecutive steps from one session fold into the row it already has, and
 *    past `STEPS_PER_MINUTE` so does everything else it steps through, so one
 *    busy session cannot push the rest of the fleet out of the buffer. */

import {
  FEED_MAX,
  foldsInto,
  STEP_WINDOW_MS,
  STEPS_PER_MINUTE,
  type FeedRow,
  type WatchEvent,
} from "./feed";
import { call } from "./rpc";

export const feed = $state<{
  rows: FeedRow[];
  /** Rows dropped off the front since the last clear — the buffer is bounded
   *  and the panel says so rather than pretending it has everything. */
  dropped: number;
  /** Whether a batch has already arrived; see the note above. */
  primed: boolean;
  /** Whether the host's stored tail has been folded in. Once only: the file
   *  is the same file every time, and asking twice would double every line. */
  hydrated: boolean;
}>({ rows: [], dropped: 0, primed: false, hydrated: false });

let nextId = 1;

/** How many steps each session has put on the feed in the current window. */
const steps = new Map<string, { since: number; count: number }>();

/** How far back a step may look for the row it folds into. A fleet of a few
 *  dozen sessions interleaves within that; a longer scan would be paid on
 *  every event to merge rows nobody is still looking at. */
const FOLD_REACH = 200;

export function ingest(events: WatchEvent[]): void {
  const first = !feed.primed;
  feed.primed = true;

  for (const event of events) {
    if (first && event.kind === "started") continue;
    if (event.kind === "vanished") steps.delete(event.sessionId);
    if (event.kind === "doing" && fold(event)) continue;
    feed.rows.push({ id: nextId++, event, folded: 0 });
  }

  trim();
}

/** Drops the oldest rows past the cap and counts them, so the panel can say
 *  the list is not everything. */
function trim(): void {
  if (feed.rows.length <= FEED_MAX) return;
  const over = feed.rows.length - FEED_MAX;
  feed.rows.splice(0, over);
  feed.dropped += over;
}

/** Puts the host's stored tail in front of whatever is already here.
 *
 *  Stored events are history, not a hello: their `started` lines are the real
 *  thing and are kept, and the first-batch guard is left armed for the live
 *  stream. Neither are they folded — the fold is about a stream arriving
 *  faster than it can be read, and this is a file. */
export function hydrate(stored: WatchEvent[]): void {
  if (feed.hydrated) return;
  feed.hydrated = true;
  // The host answers newest first, which is how it is read; the buffer holds
  // the other order.
  const have = new Set(feed.rows.map((row) => identity(row.event)));
  const older: FeedRow[] = [];
  for (const event of [...stored].reverse()) {
    // A batch that arrived live while this call was in flight is already here.
    if (have.has(identity(event))) continue;
    older.push({ id: nextId++, event, folded: 0 });
  }
  feed.rows.unshift(...older);
  trim();
}

/** Enough of an event to recognise the same one twice. Two events of one
 *  session in a single scan share a timestamp but never a kind. */
function identity(event: WatchEvent): string {
  return `${event.sessionId}|${event.at}|${event.kind}`;
}

/** Asks the host for what it has stored. A failure is not reported: the feed
 *  is a convenience, and the live stream fills it either way. */
export async function loadFeed(): Promise<void> {
  if (feed.hydrated) return;
  try {
    hydrate(await call<WatchEvent[]>("feed_events", { limit: FEED_MAX }));
  } catch {
    // Leave it un-hydrated: the next open tries again rather than the panel
    // showing an error about a list nobody asked for yet.
    feed.hydrated = false;
  }
}

/** Folds a step into a row that is already there, if it should be. Returns
 *  false when the step deserves a row of its own. */
function fold(event: WatchEvent & { kind: "doing" }): boolean {
  const tail = feed.rows[feed.rows.length - 1];
  if (foldsInto(tail, event)) {
    // The newest line is the same session still working: replace the text
    // rather than stack near-identical rows.
    tail!.event = event;
    tail!.folded += 1;
    return true;
  }

  if (!over(event)) return false;

  // Over its allowance, and something else has spoken since. Reach back for
  // the session's own last step; if the buffer no longer holds one, the
  // session gets a fresh row and a fresh window with it.
  const floor = Math.max(0, feed.rows.length - FOLD_REACH);
  for (let i = feed.rows.length - 1; i >= floor; i--) {
    const row = feed.rows[i]!;
    if (!foldsInto(row, event)) continue;
    row.event = event;
    row.folded += 1;
    return true;
  }
  return false;
}

/** Counts the step against the session's per-minute allowance and says whether
 *  it is past it. Called once per step, and only for steps. */
function over(event: WatchEvent): boolean {
  const seen = steps.get(event.sessionId);
  if (!seen || event.at - seen.since >= STEP_WINDOW_MS) {
    steps.set(event.sessionId, { since: event.at, count: 1 });
    return false;
  }
  seen.count += 1;
  return seen.count > STEPS_PER_MINUTE;
}

/** Empties the buffer, the host's file included. The first-batch guard is not
 *  re-armed: the next batch after a clear is ordinary news, not a hello, and
 *  neither is the stored tail re-read — the user asked for it to be gone. */
export function clearFeed(): void {
  feed.rows = [];
  feed.dropped = 0;
  steps.clear();
  void call("feed_clear").catch(() => {});
}

/** Test seam: puts the module back to how it loaded. */
export function resetFeed(): void {
  feed.rows = [];
  feed.dropped = 0;
  steps.clear();
  feed.primed = false;
  feed.hydrated = false;
  nextId = 1;
}
