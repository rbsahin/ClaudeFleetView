// Starting many sessions at once in the same directory.
//
// The only thing that tells them apart is the name, so the name is a pattern
// rather than a string: a run of `#` is where the counter goes, and the run's
// length is how wide the number is written. `job-#` numbers them `job-1`,
// `job-2`; `job-###` numbers them `job-001`, `job-002`, so a fleet of twenty
// still sorts in order as text.

/** How many sessions one bulk start will open, at most. Not a technical
 *  limit — a hand on the shoulder: each one is a real process. */
export const BULK_MAX = 50;

export function clampCount(n: number): number {
  if (!Number.isFinite(n)) return 1;
  return Math.min(BULK_MAX, Math.max(1, Math.round(n)));
}

/** The name of the `i`-th session (1-based) under `pattern`.
 *
 *  Every run of `#` becomes the counter, padded to that run's width. A pattern
 *  with no `#` at all still has to produce distinct names, so the counter is
 *  appended — a bulk start whose rows share one name tells you nothing. */
export function expandName(pattern: string, i: number): string {
  const name = pattern.trim();
  if (!name) return String(i);
  if (!name.includes("#")) return `${name}-${i}`;
  return name.replace(/#+/g, (run) => String(i).padStart(run.length, "0"));
}

/** Every name a bulk start will use, in order. */
export function expandNames(pattern: string, count: number): string[] {
  const n = clampCount(count);
  return Array.from({ length: n }, (_, k) => expandName(pattern, k + 1));
}
