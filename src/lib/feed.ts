/** The feed drawer's data: what the host recorded, as rows to draw.
 *
 *  The host keeps `watch::Event`s verbatim and hands them over newest first
 *  (`feed.rs`). Nothing is decided again here; what this file does is the part
 *  that is about reading rather than recording:
 *
 *  * **Trust nothing.** The payload crosses a version boundary — an installed
 *    host and a reloaded panel are not built together — so an entry that is
 *    not shaped like an event is dropped and the rest of the feed is still
 *    drawn. A kind this build has never heard of is kept, not dropped: it is a
 *    real thing that happened, and "something else" is a better row than no
 *    row.
 *  * **Fold the steps.** A working session's consecutive `doing` events are
 *    one row carrying the newest step and a count of the rest. The host
 *    already caps the burst; this is what keeps twenty minutes of honest work
 *    from being twenty screens of it.
 *  * **Filter.** By kind and by session, over the events as given.
 */

import { call } from "./rpc";
import type { SessionState } from "./types";

/** Every kind the host can send, as its serialised tag. */
export const FEED_KINDS = [
  "started",
  "stateChanged",
  "doing",
  "finished",
  "vanished",
  "slept",
  "woke",
  "contextCrossed",
  "gitChanged",
] as const;

export type FeedKind = (typeof FEED_KINDS)[number];

/** One event, as the host serialises it: the common fields, with `kind` and
 *  its `data` flattened alongside them.
 *
 *  `kind` is deliberately wider than [`FeedKind`]: a host from a later build
 *  may send one this panel does not know, and the row still has a time, a
 *  session and a name. */
export interface FeedEvent {
  at: number;
  sessionId: string;
  name: string;
  cwd: string;
  owned: boolean;
  kind: FeedKind | string;
  /** `stateChanged` carries `{ from, to }`, `doing` a string,
   *  `contextCrossed` a number, and every other kind nothing. */
  data?: unknown;
}

/** A row in the drawer: one event, plus how many of the same kind it stands
 *  for. `folded` is zero for everything that was not folded. */
export interface FeedRow {
  event: FeedEvent;
  folded: number;
}

/** How the drawer is filtered. An empty `kinds` means every kind — "none
 *  selected" is how a filter starts, and showing nothing then would look like
 *  an empty feed rather than an unset filter. */
export interface FeedFilter {
  kinds: readonly string[];
  sessionId?: string | null;
}

export function isFeedKind(value: unknown): value is FeedKind {
  return typeof value === "string" && (FEED_KINDS as readonly string[]).includes(value);
}

/** The host's payload as events, dropping anything that is not one.
 *
 *  Field by field rather than wholesale: an entry missing a stamp or an id
 *  cannot be drawn or clicked, so it goes; one whose `data` is a shape this
 *  build does not expect stays, because the reading of `data` is per kind and
 *  already guarded. */
export function parseEvents(raw: unknown): FeedEvent[] {
  if (!Array.isArray(raw)) return [];
  const out: FeedEvent[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const e = item as Record<string, unknown>;
    if (typeof e.at !== "number" || !Number.isFinite(e.at)) continue;
    if (typeof e.sessionId !== "string" || !e.sessionId) continue;
    if (typeof e.kind !== "string" || !e.kind) continue;
    out.push({
      at: e.at,
      sessionId: e.sessionId,
      name: typeof e.name === "string" ? e.name : e.sessionId.slice(0, 8),
      cwd: typeof e.cwd === "string" ? e.cwd : "",
      owned: e.owned === true,
      kind: e.kind,
      data: e.data,
    });
  }
  return out;
}

/** The step a `doing` event is about, or `null` for any other kind. */
export function step(event: FeedEvent): string | null {
  if (event.kind !== "doing") return null;
  return typeof event.data === "string" && event.data ? event.data : null;
}

/** The states a `stateChanged` event moved between, when it says. */
export function transition(
  event: FeedEvent
): { from: SessionState; to: SessionState } | null {
  if (event.kind !== "stateChanged" || !event.data || typeof event.data !== "object") {
    return null;
  }
  const d = event.data as Record<string, unknown>;
  if (typeof d.from !== "string" || typeof d.to !== "string") return null;
  return { from: d.from as SessionState, to: d.to as SessionState };
}

/** The mark a `contextCrossed` event reports, as a percentage. */
export function mark(event: FeedEvent): number | null {
  if (event.kind !== "contextCrossed") return null;
  return typeof event.data === "number" && Number.isFinite(event.data) ? event.data : null;
}

export function matches(event: FeedEvent, filter: FeedFilter): boolean {
  if (filter.sessionId && event.sessionId !== filter.sessionId) return false;
  if (filter.kinds.length && !filter.kinds.includes(event.kind)) return false;
  return true;
}

/** Consecutive `doing` events from one session, collapsed into the newest of
 *  them.
 *
 *  Newest first, as the host sends them, so the representative is the first of
 *  the run — the step the session is on now, with the ones it has already
 *  finished counted behind it. A run is broken by anything else happening,
 *  including another session's step: two sessions working at once interleave,
 *  and folding across that would attribute one's work to the other.
 *
 *  Called on the filtered list, never before it: folding what the user cannot
 *  see would make the count say "+4 steps" about rows that were never there. */
export function fold(events: readonly FeedEvent[]): FeedRow[] {
  const rows: FeedRow[] = [];
  for (const event of events) {
    const last = rows[rows.length - 1];
    if (
      last &&
      event.kind === "doing" &&
      last.event.kind === "doing" &&
      last.event.sessionId === event.sessionId
    ) {
      last.folded += 1;
      continue;
    }
    rows.push({ event, folded: 0 });
  }
  return rows;
}

/** The drawer's rows: filtered, then folded. */
export function rows(events: readonly FeedEvent[], filter: FeedFilter): FeedRow[] {
  return fold(events.filter((e) => matches(e, filter)));
}

/** The glyph and tone a kind is drawn with. One place, so the drawer's legend
 *  and its rows cannot disagree.
 *
 *  `tone` names a role rather than a colour: the stylesheet decides what
 *  "warn" looks like in each theme. */
export interface Look {
  glyph: string;
  tone: "news" | "warn" | "bad" | "good" | "quiet";
}

const LOOKS: Record<FeedKind, Look> = {
  started: { glyph: "▸", tone: "news" },
  stateChanged: { glyph: "◆", tone: "news" },
  doing: { glyph: "·", tone: "quiet" },
  finished: { glyph: "✓", tone: "good" },
  vanished: { glyph: "✕", tone: "bad" },
  slept: { glyph: "◗", tone: "quiet" },
  woke: { glyph: "◖", tone: "news" },
  contextCrossed: { glyph: "▰", tone: "warn" },
  gitChanged: { glyph: "±", tone: "quiet" },
};

/** An unknown kind is drawn as quiet and unremarkable rather than guessed at.
 *  It is still a row: see [`FeedEvent`]. */
export function look(kind: FeedKind | string): Look {
  return isFeedKind(kind) ? LOOKS[kind] : { glyph: "·", tone: "quiet" };
}

/** A row that is waiting on the user: the drawer marks these, because they
 *  are the ones with a reason to be read now rather than later. */
export function waiting(event: FeedEvent): boolean {
  const to = transition(event)?.to;
  return to === "needs_you" || to === "permission";
}

/* -------------------------------------------------------------- the host -- */

/** Events the host has recorded, newest first.
 *
 *  `since` is the stamp of the newest event already held, so a drawer left
 *  open asks for the difference. The kind filter is deliberately *not* sent:
 *  it is a view of what has been fetched, so switching it does not cost a
 *  round trip or leave holes in what is already on screen. */
export async function fetchFeed(
  opts: { since?: number | null; sessionId?: string | null; limit?: number } = {}
): Promise<FeedEvent[]> {
  const raw = await call<unknown>("feed_events", {
    since: opts.since ?? null,
    sessionId: opts.sessionId ?? null,
    limit: opts.limit ?? 0,
  });
  return parseEvents(raw);
}

export async function clearFeed(): Promise<void> {
  await call("feed_clear");
}
