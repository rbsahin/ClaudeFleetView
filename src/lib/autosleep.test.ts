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
