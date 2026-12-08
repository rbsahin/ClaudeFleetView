import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatEffort,
  formatPct,
  formatTokens,
  relativeTime,
  usageTotals,
  type ModelUsage,
} from "./types";

function model(over: Partial<ModelUsage> = {}): ModelUsage {
  return {
    requests: 1,
    input: 0,
    output: 0,
    cacheRead: 0,
    cacheWrite5m: 0,
    cacheWrite1h: 0,
    ...over,
  };
}

describe("usageTotals", () => {
  it("sums a session that switched models", () => {
    const totals = usageTotals({
      byModel: {
        "claude-opus-5": model({ requests: 2, input: 100, output: 50 }),
        "claude-sonnet-5": model({ requests: 3, input: 10, output: 5 }),
      },
      partial: false,
    });
    expect(totals?.requests).toBe(5);
    expect(totals?.input).toBe(110);
    expect(totals?.output).toBe(55);
    expect(totals?.tokens).toBe(165);
  });

  it("counts written tokens against the cache hit rate as well as read ones", () => {
    // A prefix rewritten every turn is exactly the case worth seeing, so a
    // write must not flatter the rate.
    const totals = usageTotals({
      byModel: {
        m: model({ input: 100, cacheRead: 700, cacheWrite5m: 200 }),
      },
      partial: false,
    });
    expect(totals?.cacheHit).toBeCloseTo(0.7, 10);
  });

  it("has no hit rate to report before there is an input side", () => {
    const totals = usageTotals({
      byModel: { m: model({ output: 50 }) },
      partial: false,
    });
    expect(totals?.cacheHit).toBe(-1);
  });

  it("is null before anything has been counted", () => {
    expect(usageTotals(null)).toBeNull();
    expect(usageTotals({ byModel: {}, partial: false })).toBeNull();
    // A model entry with no request behind it is not a count either.
    expect(
      usageTotals({ byModel: { m: model({ requests: 0 }) }, partial: false })
    ).toBeNull();
  });
});

describe("formatTokens", () => {
  it("switches to thousands above a thousand", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(1000)).toBe("1k");
    expect(formatTokens(185_400)).toBe("185k");
  });
});

describe("formatBytes", () => {
  it("keeps two significant figures and switches unit at a gigabyte", () => {
    expect(formatBytes(742 * 1024 ** 2)).toBe("742 MB");
    expect(formatBytes(1.84 * 1024 ** 3)).toBe("1.8 GB");
    expect(formatBytes(14.2 * 1024 ** 3)).toBe("14 GB");
  });

  it("reads nothing measured as a dash, not as zero", () => {
    expect(formatBytes(0)).toBe("—");
  });
});

describe("formatPct", () => {
  it("treats anything under a tenth of a percent as noise", () => {
    expect(formatPct(0.04)).toBe("0");
    expect(formatPct(3.47)).toBe("3.5");
    expect(formatPct(42.6)).toBe("43");
  });

  it("reads no sample as a dash", () => {
    expect(formatPct(undefined)).toBe("—");
  });
});

describe("formatEffort", () => {
  it("spells out the levels the panel knows", () => {
    expect(formatEffort("xhigh")).toBe("Extra high");
    expect(formatEffort("MEDIUM")).toBe("Medium");
  });

  it("shows a value no build of ours wrote as it came", () => {
    expect(formatEffort("ludicrous")).toBe("ludicrous");
    expect(formatEffort(null)).toBeNull();
  });
});

describe("relativeTime", () => {
  it("rounds to the unit a reader would use", () => {
    const now = Date.now();
    expect(relativeTime(now - 3_000)).toBe("now");
    expect(relativeTime(now - 42_000)).toBe("42s");
    expect(relativeTime(now - 9 * 60_000)).toBe("9m");
    expect(relativeTime(now - 130 * 60_000)).toBe("2h 10m");
    expect(relativeTime(now - 3 * 24 * 3600_000)).toBe("3d");
  });

  it("reads an unknown instant as a dash", () => {
    expect(relativeTime(null)).toBe("—");
    expect(relativeTime(0)).toBe("—");
  });
});
