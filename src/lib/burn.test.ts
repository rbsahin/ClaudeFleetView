import { beforeEach, describe, expect, it } from "vitest";
import { etaMs, formatEta, formatRate, rate, sample } from "./burn";
import { prefs } from "./prefs.svelte";
import type { Session } from "./types";

/** The trails are module state, so every test starts from an empty one: a
 *  session id that has gone is forgotten on the next sample. */
beforeEach(() => {
  sample([], Date.now());
  for (const key of Object.keys(prefs.windows)) delete prefs.windows[key];
});

function withContext(id: string, tokens: number, limit = 200_000): Session {
  return {
    sessionId: id,
    model: "claude-opus-5",
    context: {
      tokens,
      input: tokens,
      cacheRead: 0,
      cacheCreate: 0,
      windowLimit: limit,
    },
  } as Session;
}

const MINUTE = 60_000;

describe("rate", () => {
  it("says nothing until there is a span worth a slope", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    expect(rate("a")).toBeNull();
    // Two samples, but only 30 s apart: below the floor, so still nothing.
    sample([withContext("a", 20_000)], t0 + 30_000);
    expect(rate("a")).toBeNull();
  });

  it("measures the slope between the oldest and newest sample", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 70_000)], t0 + 2 * MINUTE);
    // 60k tokens over two minutes.
    expect(rate("a")).toBeCloseTo(30_000, 6);
  });

  it("drops samples that have fallen out of the window", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 40_000)], t0 + 6 * MINUTE);
    // Eleven minutes on, the first sample is past the ten-minute window; the
    // slope is measured from the oldest one still inside it.
    sample([withContext("a", 90_000)], t0 + 11 * MINUTE);
    expect(rate("a")).toBeCloseTo(50_000 / 5, 6);
  });

  it("starts over after a gap longer than the window", () => {
    // Nothing in the trail is recent enough to be evidence of anything, so the
    // rate goes quiet rather than projecting across the gap.
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 20_000)], t0 + MINUTE);
    sample([withContext("a", 40_000)], t0 + 12 * MINUTE);
    expect(rate("a")).toBeNull();
  });

  it("reads a context that shrank as zero, never as a negative rate", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 90_000)], t0);
    // A /compact or a /clear.
    sample([withContext("a", 5_000)], t0 + 2 * MINUTE);
    expect(rate("a")).toBe(0);
  });

  it("ignores a repeated reading, so an idle session builds no trend", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 10_000)], t0 + 5 * MINUTE);
    expect(rate("a")).toBeNull();
  });

  it("forgets a session that is no longer in the list", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 70_000)], t0 + 2 * MINUTE);
    expect(rate("a")).not.toBeNull();
    sample([], t0 + 3 * MINUTE);
    expect(rate("a")).toBeNull();
  });
});

describe("etaMs", () => {
  it("projects the room left at the measured rate", () => {
    const t0 = 1_000_000;
    sample([withContext("a", 10_000)], t0);
    sample([withContext("a", 70_000)], t0 + 2 * MINUTE);
    // 130k of room left at 30k/min.
    const eta = etaMs(withContext("a", 70_000));
    expect(eta).not.toBeNull();
    expect(eta! / MINUTE).toBeCloseTo(130 / 30, 6);
  });

  it("has nothing to project without a rate, or when already full", () => {
    expect(etaMs(withContext("never-sampled", 10_000))).toBeNull();
    const t0 = 1_000_000;
    sample([withContext("b", 10_000)], t0);
    sample([withContext("b", 210_000)], t0 + 2 * MINUTE);
    expect(etaMs(withContext("b", 210_000))).toBeNull();
  });

  it("measures against a pinned window where the user set one", () => {
    const t0 = 1_000_000;
    sample([withContext("c", 10_000)], t0);
    sample([withContext("c", 70_000)], t0 + 2 * MINUTE);
    const bigger = etaMs(withContext("c", 70_000, 1_000_000));
    prefs.windows["claude-opus-5"] = 1_000_000;
    const pinned = etaMs(withContext("c", 70_000));
    expect(pinned).toBeCloseTo(bigger!, 6);
  });
});

describe("formatRate", () => {
  it("switches to thousands where the number stops being readable", () => {
    expect(formatRate(340)).toBe("340");
    expect(formatRate(340.6)).toBe("341");
    expect(formatRate(1200)).toBe("1.2k");
  });
});

describe("formatEta", () => {
  it("carries no more precision than a projection deserves", () => {
    expect(formatEta(14 * MINUTE)).toBe("14m");
    expect(formatEta(130 * MINUTE)).toBe("2h 10m");
    expect(formatEta(3 * 24 * 60 * MINUTE)).toBe("3d");
  });
});
