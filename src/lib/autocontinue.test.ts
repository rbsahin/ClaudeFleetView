import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: { name: string; args: Record<string, unknown> }[] = [];
vi.mock("./rpc", () => ({
  call: (name: string, args: Record<string, unknown>) => {
    calls.push({ name, args });
    return Promise.resolve(true);
  },
  // Reached through `log.ts`, which `autosleep` writes its failures to.
  watchCalls: () => {},
}));

const { arm, armed, armRunning, keyOf, holding, reset, tick } = await import(
  "./autocontinue"
);
const { prefs } = await import("./prefs.svelte");
const { tick: sleepTick } = await import("./autosleep");
const { reset: resetSleep } = await import("./autosleep");
import type { Session } from "./types";

const NOW = 1_700_000_000_000;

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
    jobId: "job1",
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
    lastActivityAt: NOW - 60_000,
    ...over,
  } as Session;
}

beforeEach(() => {
  calls.length = 0;
  for (const id of Object.keys(prefs.autoContinue)) delete prefs.autoContinue[id];
  reset();
  resetSleep();
  prefs.autoSleep = false;
});

describe("keyOf", () => {
  it("keeps an armed session's key when sleep takes its job id away", () => {
    const awake = session();
    arm(keyOf(awake), "carry on", 3);
    // A slept row reports no job id at all, and a woken one a new one.
    expect(keyOf(session({ jobId: null }))).toBe("job1");
    expect(keyOf(session({ jobId: "job2" }))).toBe("job1");
    expect(armed(keyOf(session({ jobId: null })))).not.toBeNull();
  });

  it("files an unarmed session under what it reports", () => {
    expect(keyOf(session({ jobId: "job9" }))).toBe("job9");
    expect(keyOf(session({ sessionId: "s2", jobId: null }))).toBe("s2");
  });
});

describe("tick", () => {
  it("does not disarm a session that is merely asleep", () => {
    const awake = session();
    arm(keyOf(awake), "carry on", 3);
    tick([session({ state: "asleep", jobId: null })], NOW);
    expect(armed("job1")).not.toBeNull();
  });

  it("disarms a session that has left the fleet", () => {
    arm("job1", "carry on", 3);
    tick([], NOW);
    expect(armed("job1")).toBeNull();
  });

  it("lets go of a session that stops without a handoff, so sleep can have it", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    arm("job1", "fallback", 5);
    const quiet = session({ lastActivityAt: NOW - 60_000 });
    // The one fallback the protocol allows.
    tick([quiet], NOW);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(armed("job1")).not.toBeNull();
    // Stopped again with nothing written — and this time the fallback did
    // arrive, so there is nothing owed to confuse it for a round.
    const after = session({ lastUserMessage: "fallback" });
    tick([after], Date.now() + 120_000);
    expect(armed("job1")).toBeNull();
    vi.useRealTimers();
  });
});

describe("holding", () => {
  it("holds the row while a send is in flight and just after", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    arm("job1", "fallback", 1);
    const quiet = session({ handoff: "next phase" });
    tick([quiet], NOW);
    // Mid-send: the entry is still armed and the key is claimed.
    expect(holding(quiet, NOW)).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    // The last round took the armed entry with it...
    expect(armed("job1")).toBeNull();
    // ...but the session has only just been handed the prompt.
    expect(holding(quiet, Date.now())).toBe(true);
    expect(holding(quiet, Date.now() + 30_000)).toBe(false);
    vi.useRealTimers();
  });

  it("keeps auto-sleep off a row the loop has just typed into", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
    prefs.autoSleep = true;
    prefs.autoSleepMinutes = 0;
    arm("job1", "fallback", 1);
    const quiet = session({ handoff: "next phase" });
    tick([quiet], NOW);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(armed("job1")).toBeNull();
    sleepTick([quiet]);
    expect(calls.some((c) => c.name === "sleep_session")).toBe(false);
    // And once the hold is over, it is an ordinary finished session again.
    await vi.advanceTimersByTimeAsync(30_000);
    sleepTick([quiet]);
    expect(calls.some((c) => c.name === "sleep_session")).toBe(true);
    vi.useRealTimers();
  });
});

describe("armRunning", () => {
  it("arms a live session and tells it the protocol without clearing it", async () => {
    vi.useFakeTimers();
    const s = session();
    const done = armRunning(s, "", 2);
    await vi.runAllTimersAsync();
    await done;
    vi.useRealTimers();

    expect(armed("job1")?.left).toBe(2);
    const written = calls
      .filter((c) => c.name === "terminal_write")
      .map((c) => String(c.args.data));
    // The protocol goes in; the clear that a round would begin with does not.
    expect(written.some((d) => d.includes("FLEETVIEW-CONTINUE"))).toBe(true);
    expect(written).not.toContain("/clear\r");
  });

  it("still arms a session it cannot type into", async () => {
    await armRunning(session({ jobId: null }), "", 1);
    expect(armed("s1")?.left).toBe(1);
    expect(calls).toHaveLength(0);
  });
});
