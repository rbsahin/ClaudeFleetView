/** The shape of a `watch` event and the one sentence it reads as.
 *
 *  The host decides what counts as an event (`watch.rs`); this file only turns
 *  one into a line and says how two of them collapse into one. Everything here
 *  is pure — the store in `feed.svelte.ts` holds the buffer, and `Feed.svelte`
 *  draws it. */

import { t } from "./i18n";
import type { Ownership, SessionState } from "./types";

/** Carried by every event: by the time a feed line is read the session may be
 *  gone, so the row does not look anything up. */
interface About {
  sessionId: string;
  name: string;
  cwd: string;
  ownership: Ownership;
  /** Epoch milliseconds. */
  at: number;
}

/** Mirrors `watch::EventKind`'s serialisation: internally tagged on `kind`,
 *  camelCase, with the payload flattened beside the tag. `watch.rs` has a test
 *  pinning that shape. */
export type WatchEvent = About &
  (
    | { kind: "started" }
    | { kind: "stateChanged"; from: SessionState; to: SessionState }
    | { kind: "doing"; text: string }
    | { kind: "finished" }
    | { kind: "vanished" }
    | { kind: "slept" }
    | { kind: "woke" }
    | { kind: "contextCrossed"; percent: number }
    | { kind: "gitChanged" }
  );

export type FeedKind = WatchEvent["kind"];

/** Every kind, in the order the filter lists them. */
export const FEED_KINDS: FeedKind[] = [
  "started",
  "stateChanged",
  "doing",
  "finished",
  "vanished",
  "slept",
  "woke",
  "contextCrossed",
  "gitChanged",
];

export interface FeedRow {
  /** Monotonic within a run; the list is keyed on it rather than on the
   *  timestamp, which two events in one scan share. */
  id: number;
  event: WatchEvent;
  /** Steps collapsed into this row beyond the one it shows. */
  folded: number;
}

/** How many rows the panel keeps. Same number as the host's ring buffer, and
 *  for the same reason: a day of a busy fleet, not a session's whole life. */
export const FEED_MAX = 2000;

/** Steps one session may put on the feed in a minute before the rest fold into
 *  the row it already has. A working session rewrites its status file several
 *  times a second; unthrottled, one session's steps would be the whole feed. */
export const STEPS_PER_MINUTE = 12;

export const STEP_WINDOW_MS = 60_000;

export function lineText(event: WatchEvent): string {
  switch (event.kind) {
    case "started":
      return t("feed.started");
    case "stateChanged":
      return t("feed.stateChanged", {
        from: t(`state.${event.from}`),
        to: t(`state.${event.to}`),
      });
    case "doing":
      return event.text;
    case "finished":
      return t("feed.finished");
    case "vanished":
      return t("feed.vanished");
    case "slept":
      return t("feed.slept");
    case "woke":
      return t("feed.woke");
    case "contextCrossed":
      return t("feed.contextCrossed", { percent: event.percent });
    case "gitChanged":
      return t("feed.gitChanged");
  }
}

/** What the row says, folded steps included. */
export function rowText(row: FeedRow): string {
  const line = lineText(row.event);
  if (row.folded === 0) return line;
  return `${line}  ${t("feed.folded", { n: row.folded })}`;
}

/** Whether a row carrying `event` may be folded into `row`.
 *
 *  Only steps fold, and only a session's own: a state change or a finish is
 *  the thing the feed exists to show, and losing one to a neighbouring row
 *  would be a lie. */
export function foldsInto(row: FeedRow | undefined, event: WatchEvent): boolean {
  return (
    row !== undefined &&
    event.kind === "doing" &&
    row.event.kind === "doing" &&
    row.event.sessionId === event.sessionId
  );
}

/** One character per kind, so a line is scannable without reading it. Text
 *  rather than an icon font: the panel has no icon set, and these sit in the
 *  same monospace column as everything else. */
export const FEED_GLYPH: Record<FeedKind, string> = {
  started: "+",
  stateChanged: "→",
  doing: "·",
  finished: "✓",
  vanished: "×",
  slept: "z",
  woke: "↑",
  contextCrossed: "◐",
  gitChanged: "±",
};

/** How loud a line is. The names map to the state colours the table already
 *  uses, so the two surfaces agree about what counts as wanting attention. */
export type FeedTone = "plain" | "dim" | "good" | "warn" | "alert";

export const FEED_TONE: Record<FeedKind, FeedTone> = {
  started: "plain",
  stateChanged: "plain",
  doing: "dim",
  finished: "good",
  vanished: "alert",
  slept: "dim",
  woke: "plain",
  contextCrossed: "warn",
  gitChanged: "plain",
};

/** A state change is only as interesting as the state it reaches: arriving at
 *  a question is the thing the feed exists to show, leaving one is not. */
export function tone(event: WatchEvent): FeedTone {
  if (event.kind !== "stateChanged") return FEED_TONE[event.kind];
  switch (event.to) {
    case "permission":
      return "alert";
    case "needs_you":
      return "warn";
    case "working":
      return "good";
    default:
      return "plain";
  }
}

export interface FeedFilter {
  types: FeedKind[];
  /** Narrowed to one session, or null for the whole fleet. */
  sessionId: string | null;
}

export function matches(row: FeedRow, filter: FeedFilter): boolean {
  if (!filter.types.includes(row.event.kind)) return false;
  return filter.sessionId === null || row.event.sessionId === filter.sessionId;
}
