import { describe, expect, it } from "vitest";
import {
  FEED_KINDS,
  fold,
  look,
  mark,
  matches,
  parseEvents,
  rows,
  step,
  transition,
  waiting,
  type FeedEvent,
} from "./feed";

function event(part: Partial<FeedEvent> & { kind: string }): FeedEvent {
  return {
    at: 1_000,
    sessionId: "a",
    name: "alpha",
    cwd: "C:\\Projeler\\fleetview",
    owned: true,
    ...part,
  };
}

function doing(sessionId: string, at: number, what: string): FeedEvent {
  return event({ kind: "doing", sessionId, at, data: what });
}

describe("parseEvents", () => {
  it("reads what the host sends", () => {
    const read = parseEvents([
      {
        at: 10,
        sessionId: "abc",
        name: "alpha",
        cwd: "C:\\x",
        owned: true,
        kind: "stateChanged",
        data: { from: "working", to: "permission" },
      },
    ]);
    expect(read).toHaveLength(1);
    expect(transition(read[0])).toEqual({ from: "working", to: "permission" });
  });

  it("drops an entry that cannot be drawn and keeps the rest", () => {
    const good = { at: 10, sessionId: "abc", kind: "started" };
    const read = parseEvents([
      null,
      "nonsense",
      { sessionId: "abc", kind: "started" },
      { at: 10, kind: "started" },
      { at: 10, sessionId: "abc" },
      { at: Number.NaN, sessionId: "abc", kind: "started" },
      good,
    ]);
    expect(read.map((e) => e.sessionId)).toEqual(["abc"]);
  });

  it("names a row after its session when the host sent no name", () => {
    const [read] = parseEvents([{ at: 1, sessionId: "0123456789", kind: "started" }]);
    expect(read.name).toBe("01234567");
    expect(read.cwd).toBe("");
    expect(read.owned).toBe(false);
  });

  it("keeps a kind this build has never heard of", () => {
    const [read] = parseEvents([{ at: 1, sessionId: "a", kind: "invented" }]);
    expect(read.kind).toBe("invented");
    expect(look("invented").tone).toBe("quiet");
  });

  it("is an empty feed, not a crash, when the payload is not a list", () => {
    expect(parseEvents(undefined)).toEqual([]);
    expect(parseEvents({ events: [] })).toEqual([]);
  });
});

describe("reading an event's data", () => {
  it("gives the step of a doing event and nothing for other kinds", () => {
    expect(step(doing("a", 1, "Reading feed.ts"))).toBe("Reading feed.ts");
    expect(step(event({ kind: "finished" }))).toBeNull();
    expect(step(event({ kind: "doing", data: 42 }))).toBeNull();
    expect(step(event({ kind: "doing", data: "" }))).toBeNull();
  });

  it("gives a transition only when both ends are there", () => {
    expect(transition(event({ kind: "stateChanged", data: { to: "idle" } }))).toBeNull();
    expect(transition(event({ kind: "started" }))).toBeNull();
  });

  it("gives a context mark as a number", () => {
    expect(mark(event({ kind: "contextCrossed", data: 85 }))).toBe(85);
    expect(mark(event({ kind: "contextCrossed", data: "85" }))).toBeNull();
    expect(mark(event({ kind: "doing", data: "x" }))).toBeNull();
  });

  it("marks the rows that are waiting on the user", () => {
    const to = (state: string) =>
      event({ kind: "stateChanged", data: { from: "working", to: state } });
    expect(waiting(to("permission"))).toBe(true);
    expect(waiting(to("needs_you"))).toBe(true);
    expect(waiting(to("idle"))).toBe(false);
    expect(waiting(event({ kind: "finished" }))).toBe(false);
  });
});

describe("matches", () => {
  const e = event({ kind: "finished", sessionId: "a" });

  it("takes an empty kind filter as every kind", () => {
    expect(matches(e, { kinds: [] })).toBe(true);
  });

  it("filters by kind", () => {
    expect(matches(e, { kinds: ["finished"] })).toBe(true);
    expect(matches(e, { kinds: ["doing", "started"] })).toBe(false);
  });

  it("filters by session, and ignores a blank id", () => {
    expect(matches(e, { kinds: [], sessionId: "a" })).toBe(true);
    expect(matches(e, { kinds: [], sessionId: "b" })).toBe(false);
    expect(matches(e, { kinds: [], sessionId: null })).toBe(true);
    expect(matches(e, { kinds: [], sessionId: "" })).toBe(true);
  });
});

describe("fold", () => {
  it("collapses a run of steps onto the newest of them", () => {
    const folded = fold([
      doing("a", 500, "step five"),
      doing("a", 400, "step four"),
      doing("a", 300, "step three"),
    ]);
    expect(folded).toHaveLength(1);
    expect(step(folded[0].event)).toBe("step five");
    expect(folded[0].folded).toBe(2);
  });

  it("does not fold across another session's step", () => {
    const folded = fold([doing("a", 300, "mine"), doing("b", 200, "theirs"), doing("a", 100, "mine again")]);
    expect(folded.map((r) => r.event.sessionId)).toEqual(["a", "b", "a"]);
    expect(folded.every((r) => r.folded === 0)).toBe(true);
  });

  it("does not fold across news", () => {
    const folded = fold([
      doing("a", 400, "after"),
      event({ kind: "finished", at: 300 }),
      doing("a", 200, "before"),
    ]);
    expect(folded.map((r) => r.event.kind)).toEqual(["doing", "finished", "doing"]);
  });

  it("folds nothing but steps", () => {
    const folded = fold([
      event({ kind: "gitChanged", at: 200 }),
      event({ kind: "gitChanged", at: 100 }),
    ]);
    expect(folded).toHaveLength(2);
  });

  it("is empty for an empty feed", () => {
    expect(fold([])).toEqual([]);
  });
});

describe("rows", () => {
  const feed = [
    doing("a", 600, "six"),
    doing("a", 500, "five"),
    event({ kind: "finished", at: 400, sessionId: "a" }),
    doing("b", 300, "three"),
    doing("b", 200, "two"),
    event({ kind: "vanished", at: 100, sessionId: "b" }),
  ];

  it("filters before folding, so the count is of rows that were there", () => {
    const only = rows(feed, { kinds: ["doing"] });
    // Without filtering first, b's steps would fold onto a's across the
    // `finished` that stands between them.
    expect(only.map((r) => [r.event.sessionId, r.folded])).toEqual([
      ["a", 1],
      ["b", 1],
    ]);
  });

  it("narrows to one session", () => {
    const mine = rows(feed, { kinds: [], sessionId: "b" });
    expect(mine.map((r) => r.event.kind)).toEqual(["doing", "vanished"]);
    expect(mine[0].folded).toBe(1);
  });

  it("keeps the host's order, newest first", () => {
    expect(rows(feed, { kinds: [] }).map((r) => r.event.at)).toEqual([600, 400, 300, 100]);
  });
});

describe("look", () => {
  it("has a glyph and a tone for every kind the host can send", () => {
    for (const kind of FEED_KINDS) {
      const it = look(kind);
      expect(it.glyph).toBeTruthy();
      expect(it.tone).toBeTruthy();
    }
  });
});
