// How fast a session is filling its context window, and when it will hit the
// wall.
//
// Nothing on disk records a rate, so it is measured here: every session list
// that arrives is a sample, and the slope between the oldest sample still in
// the window and the newest is the rate. Samples live in memory only — a rate
// that survived a restart would describe a session that has since moved on.

import { windowFor } from "./prefs.svelte";
import type { Session } from "./types";

interface Sample {
  at: number;
  tokens: number;
}

/** How far back the slope is measured. Long enough that a single large tool
 *  result does not read as a trend, short enough to follow a session that
 *  just started working. */
const WINDOW_MS = 10 * 60 * 1000;

/** Below this a rate is noise rather than a trend: two samples a second apart
 *  would otherwise project a wall ten seconds away. */
const MIN_SPAN_MS = 45 * 1000;

const trails = new Map<string, Sample[]>();

/** Records where every session's context is now. Cheap enough to call on each
 *  push: a sample that repeats the last one is dropped. */
export function sample(sessions: Session[], at = Date.now()): void {
  const live = new Set<string>();
  for (const s of sessions) {
    live.add(s.sessionId);
    const tokens = s.context?.tokens ?? 0;
    if (tokens <= 0) continue;
    const trail = trails.get(s.sessionId) ?? [];
    const last = trail[trail.length - 1];
    if (last && last.tokens === tokens) continue;
    trail.push({ at, tokens });
    while (trail.length > 1 && at - trail[0].at > WINDOW_MS) trail.shift();
    trails.set(s.sessionId, trail);
  }
  // A session that has gone takes its trail with it.
  for (const id of trails.keys()) {
    if (!live.has(id)) trails.delete(id);
  }
}

/** Tokens per minute, or null while there is not enough of a span to say. A
 *  context that shrank — a compaction, a cleared session — reads as 0 rather
 *  than as a negative rate. */
export function rate(sessionId: string): number | null {
  const trail = trails.get(sessionId);
  if (!trail || trail.length < 2) return null;
  const first = trail[0];
  const last = trail[trail.length - 1];
  const span = last.at - first.at;
  if (span < MIN_SPAN_MS) return null;
  const grew = last.tokens - first.tokens;
  if (grew <= 0) return 0;
  return (grew / span) * 60_000;
}

/** Milliseconds until the session's context window is full at the current
 *  rate; null when there is no rate, no limit, or nothing to project. */
export function etaMs(s: Session): number | null {
  const perMinute = rate(s.sessionId);
  if (!perMinute || perMinute <= 0) return null;
  const limit = windowFor(s.model, s.context?.windowLimit ?? 0);
  const used = s.context?.tokens ?? 0;
  if (limit <= 0 || used >= limit) return null;
  return ((limit - used) / perMinute) * 60_000;
}

/** `1.2k/min`, `340/min` — the unit is in the column header, the shape of the
 *  number is what the cell carries. */
export function formatRate(perMinute: number): string {
  if (perMinute >= 1000) return `${(perMinute / 1000).toFixed(1)}k`;
  return String(Math.round(perMinute));
}

/** `~14m`, `~2h 10m`, `~3d` — a projection, so no more precision than that. */
export function formatEta(ms: number): string {
  const mins = Math.round(ms / 60_000);
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h ${mins % 60}m`;
  return `${Math.floor(hours / 24)}d`;
}
