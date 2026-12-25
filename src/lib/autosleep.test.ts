import { describe, expect, it } from "vitest";
import { dueForSleep } from "./autosleep";
import type { Session } from "./types";

const NOW = 1_700_000_000_000;
/** A five-minute delay, as a user might set it: the rule itself has no
 *  built-in window any more. */
const IDLE = 5 * 60_000;

/** A background session the CLI owns — the only kind that can be slept. */
function session(over: Partial<Session> = {}): Session {
  return {
    sessionId: "s1",
    pid: 1,
    procStart: null,
    name: "a session",
    cwd: "C:/code/app",
    repo: null,
    branch: null,
    git: null,
    version: null,
    state: "idle",
    rawStatus: "idle",
    stateSince: null,
    ownership: "attached",
    source: "fleet_view",
    kind: "bg",
    jobId: "abc123",
    remote: false,
    context: null,
    model: null,
    effort: null,
    usage: null,
    doing: null,
    lastUserMessage: null,
    pendingQuestion: null,
    handoff: null,
    handoffDone: false,
    startedAt: null,
    updatedAt: null,
    lastActivityAt: NOW - IDLE,
    ...over,
  } as Session;
}

const ids = (list: Session[]) => list.map((s) => s.sessionId);

describe("dueForSleep", () => {
  it("sleeps a background session that has been quiet long enough", () => {
    expect(ids(dueForSleep([session()], NOW, IDLE))).toEqual(["s1"]);
  });

  it("sleeps one the moment it finishes when no delay is set", () => {
    const s = session({ lastActivityAt: NOW });
    expect(ids(dueForSleep([s], NOW, 0))).toEqual(["s1"]);
  });

  it("leaves one that went quiet a moment ago", () => {
    const s = session({ lastActivityAt: NOW - IDLE + 1_000 });
    expect(dueForSleep([s], NOW, IDLE)).toEqual([]);
  });

  it("never sleeps a session that is working or waiting on a person", () => {
    for (const state of ["working", "needs_you", "permission", "unknown"] as const) {
      expect(dueForSleep([session({ state })], NOW)).toEqual([]);
    }
  });

  it("leaves a sleeping session alone", () => {
    expect(dueForSleep([session({ state: "asleep" })], NOW)).toEqual([]);
  });

  it("will not sleep somebody else's session: there is nothing to address", () => {
    const interactive = session({ kind: "interactive", jobId: null });
    expect(dueForSleep([interactive], NOW)).toEqual([]);
  });

  it("leaves a session with no recorded activity rather than guessing", () => {
    expect(dueForSleep([session({ lastActivityAt: null })], NOW)).toEqual([]);
  });

  it("takes the idle window as an argument, so the rule is one place", () => {
    const s = session({ lastActivityAt: NOW - 30_000 });
    expect(ids(dueForSleep([s], NOW, 10_000))).toEqual(["s1"]);
    expect(dueForSleep([s], NOW, 60_000)).toEqual([]);
  });
});

/** What a session looks like the moment after it is woken: live again, idle,
 *  and carrying the activity of the conversation it resumed — which is as old
 *  as the sleep was long. Without the wake window that reads as "quiet long
 *  enough" and the session is put straight back down. */
describe("dueForSleep after a wake", () => {
  const hoursAgo = (h: number) => NOW - h * 3_600_000;
  const woke = (at: number) => () => at;

  it("does not sleep a session woken a moment ago, however stale its activity", () => {
    const s = session({ lastActivityAt: hoursAgo(3) });
    expect(dueForSleep([s], NOW, 0, woke(NOW))).toEqual([]);
    expect(dueForSleep([s], NOW, IDLE, woke(NOW))).toEqual([]);
  });

  it("holds through the grace window and not past it", () => {
    const s = session({ lastActivityAt: hoursAgo(3) });
    const wokeAt = NOW - 119_000;
    expect(dueForSleep([s], NOW, 0, woke(wokeAt))).toEqual([]);
    expect(ids(dueForSleep([s], NOW, 0, woke(NOW - 121_000)))).toEqual(["s1"]);
  });

  it("measures the quiet from the wake, not from the conversation", () => {
    // Woken five minutes ago and silent since. With a five-minute delay that
    // is due; with ten it is not — where the old activity would have made
    // both due the instant the row appeared.
    const s = session({ lastActivityAt: hoursAgo(3) });
    const wokeAt = NOW - 5 * 60_000;
    expect(ids(dueForSleep([s], NOW, IDLE, woke(wokeAt)))).toEqual(["s1"]);
    expect(dueForSleep([s], NOW, 10 * 60_000, woke(wokeAt))).toEqual([]);
  });

  it("lets a session it has worked in since be slept on its own activity", () => {
    // Woken an hour ago, worked, and quiet for ten minutes: the wake is no
    // longer what the clock runs from.
    const s = session({ lastActivityAt: NOW - 10 * 60_000 });
    expect(ids(dueForSleep([s], NOW, IDLE, woke(hoursAgo(1))))).toEqual(["s1"]);
  });

  it("is no help to a session that was never woken here", () => {
    const s = session({ lastActivityAt: hoursAgo(3) });
    expect(ids(dueForSleep([s], NOW, IDLE, () => undefined))).toEqual(["s1"]);
  });
});
