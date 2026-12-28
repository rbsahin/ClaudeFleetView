import { describe, expect, it } from "vitest";
import { BULK_MAX, clampCount, expandName, expandNames } from "./bulk";

describe("expandName", () => {
  it("writes the counter where the hash is", () => {
    expect(expandName("ornekoturum-#", 1)).toBe("ornekoturum-1");
    expect(expandName("ornekoturum-#", 12)).toBe("ornekoturum-12");
  });

  it("pads to the width of the hash run", () => {
    expect(expandName("oturum-###", 1)).toBe("oturum-001");
    expect(expandName("oturum-###", 42)).toBe("oturum-042");
  });

  it("lets a number wider than its run through rather than truncating it", () => {
    expect(expandName("oturum-##", 1234)).toBe("oturum-1234");
  });

  it("fills every run, not just the first", () => {
    expect(expandName("#-build-##", 7)).toBe("7-build-07");
  });

  it("appends the counter when the pattern has no hash", () => {
    expect(expandName("scan", 3)).toBe("scan-3");
  });

  it("is the bare counter when there is no pattern", () => {
    expect(expandName("   ", 2)).toBe("2");
  });
});

describe("expandNames", () => {
  it("counts from one", () => {
    expect(expandNames("a-#", 3)).toEqual(["a-1", "a-2", "a-3"]);
  });

  it("never returns an empty fleet", () => {
    expect(expandNames("a-#", 0)).toEqual(["a-1"]);
  });
});

describe("clampCount", () => {
  it("holds the count inside the bounds", () => {
    expect(clampCount(0)).toBe(1);
    expect(clampCount(3.4)).toBe(3);
    expect(clampCount(BULK_MAX + 10)).toBe(BULK_MAX);
    expect(clampCount(NaN)).toBe(1);
  });
});
