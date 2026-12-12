import { beforeEach, describe, expect, it } from "vitest";
import {
  FEED_MAX,
  lineText,
  matches,
  tone,
  rowText,
  STEPS_PER_MINUTE,
  type WatchEvent,
} from "./feed";
import { clearFeed, feed, hydrate, ingest, resetFeed } from "./feed.svelte";

const NOW = 1_700_000_000_000;

/** An event carrying only what the feed reads. */
function event(
  id: string,
  kind: WatchEvent["kind"],
  extra: Record<string, unknown> = {},
  at = NOW
): WatchEvent {
  return {
    sessionId: id,
    name: `session ${id}`,
    cwd: "C:/code/app",
    ownership: "attached",
    at,
    kind,
    ...extra,
  } as WatchEvent;
}

const step = (id: string, text: string, at = NOW) =>
  event(id, "doing", { text }, at);

const texts = () => feed.rows.map((r) => rowText(r));

beforeEach(() => {
  resetFeed();
});

describe("lineText", () => {
  it("names every kind without looking a session up", () => {
    expect(lineText(event("a", "started"))).toBe("Appeared");
    expect(
      lineText(event("a", "stateChanged", { from: "working", to: "permission" }))
    ).toBe("Working → Permission");
    expect(lineText(step("a", "Reading feed.ts"))).toBe("Reading feed.ts");
    expect(lineText(event("a", "finished"))).toBe("Said the job is done");
    expect(lineText(event("a", "vanished"))).toBe("Gone");
    expect(lineText(event("a", "slept"))).toBe("Put to sleep");
    expect(lineText(event("a", "woke"))).toBe("Woken");
    expect(lineText(event("a", "contextCrossed", { percent: 85 }))).toBe(
      "Past 85% of its context window"
    );
    expect(lineText(event("a", "gitChanged"))).toBe("Working tree changed");
  });

  it("leaves a step's own words alone", () => {
    // The text is templated by the session, not by us: a placeholder in it is
    // the session's, and filling one in would be putting words in its mouth.
    expect(lineText(step("a", "Running {npm test}"))).toBe("Running {npm test}");
  });

  it("counts folded steps only when there are some", () => {
    const row = { id: 1, event: step("a", "Writing feed.ts"), folded: 0 };
    expect(rowText(row)).toBe("Writing feed.ts");
    expect(rowText({ ...row, folded: 3 })).toBe("Writing feed.ts  +3 more steps");
  });
});

describe("the first batch", () => {
  it("drops the hello the first scan makes of every session", () => {
    ingest([event("a", "started"), event("b", "started")]);
    expect(feed.rows).toEqual([]);
  });

  it("keeps real news that arrives in that same batch", () => {
    // Only `started` is the detector saying hello. A session that genuinely
    // changed state during the first scan has something to report.
    ingest([
      event("a", "started"),
      event("b", "stateChanged", { from: "working", to: "needs_you" }),
    ]);
    expect(texts()).toEqual(["Working → Needs you"]);
  });

  it("keeps a session that appears after that", () => {
    ingest([event("a", "started")]);
    ingest([event("b", "started")]);
    expect(feed.rows).toHaveLength(1);
    expect(feed.rows[0]!.event.sessionId).toBe("b");
  });
});

describe("steps", () => {
  it("folds a session's consecutive steps into one row", () => {
    ingest([]);
    ingest([step("a", "Reading watch.rs"), step("a", "Writing feed.ts")]);
    expect(feed.rows).toHaveLength(1);
    expect(texts()).toEqual(["Writing feed.ts  +1 more steps"]);
  });

  it("gives a step its own row once something else has spoken", () => {
    ingest([]);
    ingest([
      step("a", "Reading watch.rs"),
      event("b", "stateChanged", { from: "working", to: "idle" }),
      step("a", "Writing feed.ts"),
    ]);
    expect(texts()).toEqual([
      "Reading watch.rs",
      "Working → Idle",
      "Writing feed.ts",
    ]);
  });

  it("folds a chatty session back into its own row past its allowance", () => {
    ingest([]);
    // Two sessions stepping in turn: nothing is ever the tail twice, so the
    // per-minute allowance is the only thing holding the feed down.
    for (let i = 0; i < STEPS_PER_MINUTE + 8; i++) {
      ingest([step("a", `a step ${i}`, NOW + i), step("b", `b step ${i}`, NOW + i)]);
    }
    const mine = feed.rows.filter((r) => r.event.sessionId === "a");
    expect(mine).toHaveLength(STEPS_PER_MINUTE);
    // The overflow landed on the session's newest row, and the row shows the
    // step it is actually on.
    const last = mine[mine.length - 1]!;
    expect(last.folded).toBe(8);
    expect(lineText(last.event)).toBe(`a step ${STEPS_PER_MINUTE + 7}`);
  });

  it("starts a fresh allowance a minute later", () => {
    ingest([]);
    for (let i = 0; i < STEPS_PER_MINUTE + 4; i++) {
      ingest([step("a", `step ${i}`, NOW + i), step("b", "elsewhere", NOW + i)]);
    }
    const before = feed.rows.filter((r) => r.event.sessionId === "a").length;
    ingest([
      step("a", "after the window", NOW + 61_000),
      step("b", "elsewhere", NOW + 61_000),
    ]);
    const after = feed.rows.filter((r) => r.event.sessionId === "a");
    expect(after).toHaveLength(before + 1);
    expect(lineText(after[after.length - 1]!.event)).toBe("after the window");
  });
});

describe("the ring", () => {
  it("drops the oldest rows and says how many", () => {
    ingest([]);
    const many = Array.from({ length: FEED_MAX + 5 }, (_, i) =>
      event(`s${i}`, "gitChanged", {}, NOW + i)
    );
    ingest(many);
    expect(feed.rows).toHaveLength(FEED_MAX);
    expect(feed.dropped).toBe(5);
    expect(feed.rows[0]!.event.sessionId).toBe("s5");
  });

  it("numbers rows so two events in one scan are still distinct", () => {
    ingest([]);
    ingest([event("a", "gitChanged"), event("b", "gitChanged")]);
    const [first, second] = feed.rows;
    expect(first!.event.at).toBe(second!.event.at);
    expect(first!.id).not.toBe(second!.id);
  });

  it("empties on clear without re-arming the first-batch guard", () => {
    ingest([]);
    ingest([event("a", "gitChanged")]);
    clearFeed();
    expect(feed.rows).toEqual([]);
    expect(feed.dropped).toBe(0);
    // A clear is not a restart: the next batch is news, not a hello.
    ingest([event("b", "started")]);
    expect(texts()).toEqual(["Appeared"]);
  });

  it("numbers hydrated rows apart from live ones", () => {
    ingest([]);
    ingest([event("a", "gitChanged")]);
    hydrate([event("a", "slept", {}, NOW - 1000)]);
    const ids = feed.rows.map((r) => r.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe("the host's stored tail", () => {
  it("goes in front of what is already there, oldest first", () => {
    ingest([]);
    ingest([event("a", "gitChanged", {}, NOW)]);
    // The host answers newest first.
    hydrate([
      event("a", "slept", {}, NOW - 1000),
      event("a", "started", {}, NOW - 2000),
    ]);
    expect(texts()).toEqual(["Appeared", "Put to sleep", "Working tree changed"]);
  });

  it("keeps the started lines a stored tail carries", () => {
    // Only the live first batch is a hello; a stored `Started` is the session
    // actually having appeared, at the time it says.
    hydrate([event("a", "started", {}, NOW - 1000)]);
    expect(texts()).toEqual(["Appeared"]);
  });

  it("leaves the first-batch guard armed for the live stream", () => {
    hydrate([event("a", "started", {}, NOW - 1000)]);
    ingest([event("a", "started"), event("b", "started")]);
    expect(feed.rows).toHaveLength(1);
  });

  it("does not list an event twice when a batch beat it", () => {
    ingest([]);
    const live = event("a", "finished", {}, NOW);
    ingest([live]);
    hydrate([live, event("a", "slept", {}, NOW - 10)]);
    expect(texts()).toEqual(["Put to sleep", "Said the job is done"]);
  });

  it("happens once", () => {
    hydrate([event("a", "slept", {}, NOW - 10)]);
    hydrate([event("a", "slept", {}, NOW - 10)]);
    expect(feed.rows).toHaveLength(1);
  });

  it("does not fold the steps it brings back", () => {
    // The fold is about a stream arriving faster than it can be read; a file
    // is read at leisure, and collapsing stored history would lose it.
    hydrate([
      step("a", "later", NOW - 10),
      step("a", "earlier", NOW - 20),
    ]);
    expect(texts()).toEqual(["earlier", "later"]);
  });
});

describe("tone", () => {
  it("takes a state change's weight from where it lands", () => {
    const to = (state: string) =>
      tone(event("a", "stateChanged", { from: "working", to: state }));
    expect(to("permission")).toBe("alert");
    expect(to("needs_you")).toBe("warn");
    expect(to("working")).toBe("good");
    expect(to("idle")).toBe("plain");
  });

  it("falls back to the kind for everything else", () => {
    expect(tone(event("a", "finished"))).toBe("good");
    expect(tone(step("a", "Reading feed.ts"))).toBe("dim");
    expect(tone(event("a", "contextCrossed", { percent: 85 }))).toBe("warn");
  });
});

describe("matches", () => {
  const row = (ev: WatchEvent) => ({ id: 1, event: ev, folded: 0 });

  it("keeps the kinds the filter lists", () => {
    const filter = { types: ["finished" as const], sessionId: null };
    expect(matches(row(event("a", "finished")), filter)).toBe(true);
    expect(matches(row(step("a", "Reading feed.ts")), filter)).toBe(false);
  });

  it("narrows to one session when asked", () => {
    const filter = { types: ["finished" as const], sessionId: "a" };
    expect(matches(row(event("a", "finished")), filter)).toBe(true);
    expect(matches(row(event("b", "finished")), filter)).toBe(false);
  });
});
