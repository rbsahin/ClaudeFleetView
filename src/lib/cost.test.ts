import { describe, expect, it } from "vitest";
import { estimate, formatUsd } from "./cost";
import type { ModelUsage, Usage } from "./types";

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

function usage(byModel: Record<string, ModelUsage>, partial = false): Usage {
  return { byModel, partial };
}

describe("estimate", () => {
  it("prices a million of each kind at the published rate", () => {
    // Opus 5: $5 in, $25 out. A million of each is $30 exactly.
    const spend = estimate(
      usage({ "claude-opus-5": model({ input: 1_000_000, output: 1_000_000 }) })
    );
    expect(spend?.usd).toBeCloseTo(30, 10);
    expect(spend?.unpriced).toEqual([]);
  });

  it("charges a cache read at a tenth of the input rate", () => {
    const spend = estimate(
      usage({ "claude-opus-5": model({ cacheRead: 1_000_000 }) })
    );
    expect(spend?.usd).toBeCloseTo(0.5, 10);
  });

  it("charges the hour-long cache writes more than the five-minute ones", () => {
    const short = estimate(
      usage({ "claude-opus-5": model({ cacheWrite5m: 1_000_000 }) })
    );
    const long = estimate(
      usage({ "claude-opus-5": model({ cacheWrite1h: 1_000_000 }) })
    );
    expect(short?.usd).toBeCloseTo(6.25, 10);
    expect(long?.usd).toBeCloseTo(10, 10);
  });

  it("prices fast mode at its own rate, not the standard one", () => {
    const standard = estimate(
      usage({ "claude-opus-5": model({ output: 1_000_000 }) })
    );
    const fast = estimate(
      usage({ "claude-opus-5#fast": model({ output: 1_000_000 }) })
    );
    expect(standard?.usd).toBeCloseTo(25, 10);
    expect(fast?.usd).toBeCloseTo(50, 10);
  });

  it("falls back to the standard rate for a fast key with no fast price", () => {
    const fast = estimate(
      usage({ "claude-sonnet-5#fast": model({ output: 1_000_000 }) })
    );
    // Not unpriced: the number is a floor at the standard rate, which is a
    // better answer than an empty cell.
    expect(fast?.usd).toBeCloseTo(10, 10);
    expect(fast?.unpriced).toEqual([]);
  });

  it("takes the longest matching prefix, so a point release is not mispriced", () => {
    // `claude-opus-4-8` must not be priced by a shorter `claude-opus-4` entry,
    // and a dated id resolves to its family.
    const dated = estimate(
      usage({ "claude-haiku-4-5-20251001": model({ input: 1_000_000 }) })
    );
    expect(dated?.usd).toBeCloseTo(1, 10);
  });

  it("ignores the long-context marker, which is not a price point", () => {
    const marked = estimate(
      usage({ "claude-sonnet-5[1m]": model({ input: 1_000_000 }) })
    );
    expect(marked?.usd).toBeCloseTo(2, 10);
  });

  it("reports an unknown model as unpriced rather than guessing", () => {
    const spend = estimate(
      usage({
        "claude-opus-5": model({ output: 1_000_000 }),
        "some-model-from-next-year": model({ output: 1_000_000 }),
      })
    );
    expect(spend?.unpriced).toEqual(["some-model-from-next-year"]);
    // The known half is still counted; the unknown half is not in the total.
    expect(spend?.usd).toBeCloseTo(25, 10);
  });

  it("carries the partial flag through, so a floor can be marked as one", () => {
    expect(estimate(usage({}, true))?.partial).toBe(true);
    expect(estimate(null)).toBeNull();
  });
});

describe("formatUsd", () => {
  it("says what it cannot say in cents", () => {
    expect(formatUsd(0.004)).toBe("<$0.01");
    // Nothing spent is not a fraction of a cent.
    expect(formatUsd(0)).toBe("$0.00");
  });

  it("keeps cents where cents matter and drops them where they do not", () => {
    expect(formatUsd(1.839)).toBe("$1.84");
    expect(formatUsd(12.4)).toBe("$12.40");
    expect(formatUsd(142.7)).toBe("$143");
  });
});
