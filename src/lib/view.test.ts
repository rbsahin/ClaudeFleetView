import { beforeEach, describe, expect, it } from "vitest";
import { arrange, compactAdvice, matchesFilter, projectLabel } from "./view";
import { defaults, prefs, type Prefs } from "./prefs.svelte";
import type { ProcMetrics, Session } from "./types";

const NOW = 1_700_000_000_000;
const MINUTE = 60_000;

function session(over: Partial<Session> = {}): Session {
  return {
    sessionId: "s1",
    pid: 1,
    procStart: null,
    name: "a session",
    cwd: "C:/code/app",
    repo: null,
    branch: null,
    version: null,
    state: "idle",
    rawStatus: "idle",
    stateSince: null,
    ownership: "observed",
    source: "terminal",
    kind: "interactive",
    jobId: null,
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
    lastActivityAt: null,
    ...over,
  } as Session;
}

/** A context of `used` tokens against the 200k tier. */
function context(used: number) {
  return {
    tokens: used,
    input: used,
    cacheRead: 0,
    cacheCreate: 0,
    windowLimit: 200_000,
  };
}

function filter(over: Partial<Prefs["filter"]> = {}): Prefs["filter"] {
  return { states: [], query: "", compact: false, ...over };
}

beforeEach(() => {
  Object.assign(prefs, defaults());
});

describe("projectLabel", () => {
  it("names the repository and branch where both are known", () => {
    expect(projectLabel(session({ repo: "app", branch: "main" }))).toBe(
      "app · main"
    );
    expect(projectLabel(session({ repo: "app" }))).toBe("app");
  });

  it("falls back to the last segment of the working directory", () => {
    expect(projectLabel(session({ cwd: "C:/code/app" }))).toBe("app");
    expect(projectLabel(session({ cwd: "/home/me/app/" }))).toBe("app");
  });
});

describe("compactAdvice", () => {
  it("flags a context that is paying to carry itself", () => {
    expect(compactAdvice(session({ context: context(180_000) }), NOW)).toBe(
      "now"
    );
    expect(compactAdvice(session({ context: context(100_000) }), NOW)).toBe(
      "none"
    );
  });

  it("flags a quieter session parked on a large context", () => {
    const parked = session({
      context: context(140_000),
      lastActivityAt: NOW - 20 * MINUTE,
    });
    expect(compactAdvice(parked, NOW)).toBe("idle");
  });

  it("does not flag a session that is working, however long it has been", () => {
    const busy = session({
      state: "working",
      context: context(140_000),
      lastActivityAt: NOW - 20 * MINUTE,
    });
    expect(compactAdvice(busy, NOW)).toBe("none");
  });

  it("does not flag one that has only just gone quiet", () => {
    const fresh = session({
      context: context(140_000),
      lastActivityAt: NOW - 2 * MINUTE,
    });
    expect(compactAdvice(fresh, NOW)).toBe("none");
  });

  it("says nothing about a session with no context reading", () => {
    expect(compactAdvice(session(), NOW)).toBe("none");
    expect(compactAdvice(session({ context: context(0) }), NOW)).toBe("none");
  });

  it("measures against a pinned window where the user set one", () => {
    const s = session({ model: "claude-opus-5", context: context(180_000) });
    expect(compactAdvice(s, NOW)).toBe("now");
    // Pinned to the million-token window, the same session is nowhere near it.
    prefs.windows["claude-opus-5"] = 1_000_000;
    expect(compactAdvice(s, NOW)).toBe("none");
  });
});

describe("matchesFilter", () => {
  it("keeps everything when nothing is set", () => {
    expect(matchesFilter(session(), filter())).toBe(true);
  });

  it("matches the state filter against the row's state", () => {
    expect(
      matchesFilter(session({ state: "idle" }), filter({ states: ["working"] }))
    ).toBe(false);
    expect(
      matchesFilter(
        session({ state: "working" }),
        filter({ states: ["working", "permission"] })
      )
    ).toBe(true);
  });

  it("searches the fields the placeholder promises, case-insensitively", () => {
    const s = session({
      name: "Export path",
      repo: "app",
      branch: "feature/export",
      model: "claude-opus-5",
      doing: "Bash: npm test",
    });
    for (const q of ["export", "FEATURE/", "opus", "npm test", "C:/CODE"]) {
      expect(matchesFilter(s, filter({ query: q }))).toBe(true);
    }
    expect(matchesFilter(s, filter({ query: "nothing here" }))).toBe(false);
  });

  it("ignores surrounding space in the query", () => {
    expect(
      matchesFilter(session({ name: "export" }), filter({ query: "   " }))
    ).toBe(true);
    expect(
      matchesFilter(session({ name: "export" }), filter({ query: "  exp " }))
    ).toBe(true);
  });
});

describe("arrange", () => {
  const procs: Record<string, ProcMetrics> = {};

  it("puts what is waiting on a person at the top", () => {
    prefs.sort = { key: "state", dir: "asc" };
    const rows = arrange(
      [
        session({ sessionId: "idle", name: "d", state: "idle" }),
        session({ sessionId: "work", name: "c", state: "working" }),
        session({ sessionId: "perm", name: "a", state: "permission" }),
        session({ sessionId: "asks", name: "b", state: "needs_you" }),
      ],
      procs,
      prefs
    );
    expect(rows.map((r) => r.sessionId)).toEqual([
      "perm",
      "asks",
      "work",
      "idle",
    ]);
  });

  it("keeps a missing value at the bottom whichever way the column sorts", () => {
    const rows = (dir: "asc" | "desc") => {
      prefs.sort = { key: "cost", dir };
      return arrange(
        [
          session({ sessionId: "none", name: "a", usage: null }),
          session({
            sessionId: "some",
            name: "b",
            usage: {
              byModel: {
                "claude-opus-5": {
                  requests: 1,
                  input: 1000,
                  output: 1000,
                  cacheRead: 0,
                  cacheWrite5m: 0,
                  cacheWrite1h: 0,
                },
              },
              partial: false,
            },
          }),
        ],
        procs,
        prefs
      ).map((r) => r.sessionId);
    };
    expect(rows("asc")[1]).toBe("none");
    expect(rows("desc")[1]).toBe("none");
  });

  it("sorts effort as a scale, not alphabetically", () => {
    prefs.sort = { key: "effort", dir: "asc" };
    const rows = arrange(
      [
        session({ sessionId: "max", name: "a", effort: "max" }),
        session({ sessionId: "low", name: "b", effort: "low" }),
        session({ sessionId: "high", name: "c", effort: "high" }),
        session({ sessionId: "medium", name: "d", effort: "medium" }),
      ],
      procs,
      prefs
    );
    expect(rows.map((r) => r.sessionId)).toEqual([
      "low",
      "medium",
      "high",
      "max",
    ]);
  });

  it("breaks a tie on the name, so the order does not jitter", () => {
    prefs.sort = { key: "state", dir: "asc" };
    const rows = arrange(
      [
        session({ sessionId: "b", name: "beta" }),
        session({ sessionId: "a", name: "alpha" }),
      ],
      procs,
      prefs
    );
    expect(rows.map((r) => r.sessionId)).toEqual(["a", "b"]);
  });

  it("applies the filter before the sort", () => {
    prefs.filter = filter({ states: ["working"] });
    const rows = arrange(
      [
        session({ sessionId: "idle", state: "idle" }),
        session({ sessionId: "work", state: "working" }),
      ],
      procs,
      prefs
    );
    expect(rows.map((r) => r.sessionId)).toEqual(["work"]);
  });
});
