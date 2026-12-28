import { beforeEach, describe, expect, it } from "vitest";
import {
  ACT_MIN,
  clampRounds,
  confirmSkipped,
  reconcile,
  restoreConfirms,
  skipConfirm,
  skippedConfirmCount,
  clampTermHeight,
  clampWidth,
  COLUMNS,
  defaults,
  isPinned,
  prefs,
  ROUNDS_MAX,
  TERM_MIN,
  WIDTH_MAX,
  WIDTH_MIN,
  windowFor,
} from "./prefs.svelte";
import { AUTO_CONTINUE_PROTOCOL, withProtocol } from "./protocol";

beforeEach(() => {
  Object.assign(prefs, defaults());
});

describe("defaults", () => {
  it("shows every column that is not optional, in the built-in order", () => {
    const base = defaults();
    expect(base.columns.map((c) => c.key)).toEqual(COLUMNS.map((c) => c.key));
    for (const col of COLUMNS) {
      const entry = base.columns.find((c) => c.key === col.key)!;
      expect(entry.visible).toBe(!col.optional);
    }
  });

  it("starts sorted by state: the point of the panel is what is waiting", () => {
    expect(defaults().sort).toEqual({ key: "state", dir: "asc" });
  });

  it("leaves the auto-continue fallback empty", () => {
    // Nothing is typed into a session that did not ask for it.
    expect(defaults().newSession.continuePrompt).toBe("");
    expect(defaults().newSession.autoContinue).toBe(false);
  });

  it("shows every row control: a button is hidden only by the user", () => {
    expect(Object.values(defaults().actions).every(Boolean)).toBe(true);
  });
});

describe("clampWidth", () => {
  it("holds a column between the readable floor and the ceiling", () => {
    expect(clampWidth("name", 10)).toBe(WIDTH_MIN);
    expect(clampWidth("name", 9999)).toBe(WIDTH_MAX);
    expect(clampWidth("name", 211.6)).toBe(212);
  });

  it("honours a column's own floor where it has one", () => {
    for (const col of COLUMNS) {
      expect(clampWidth(col.key, 0)).toBeGreaterThanOrEqual(
        col.min ?? WIDTH_MIN
      );
    }
  });
});

describe("clampRounds", () => {
  it("keeps the round count inside what the dialog offers", () => {
    expect(clampRounds(0)).toBe(1);
    expect(clampRounds(-5)).toBe(1);
    expect(clampRounds(4.4)).toBe(4);
    expect(clampRounds(9999)).toBe(ROUNDS_MAX);
  });
});

describe("clampTermHeight", () => {
  it("never lets the terminal shrink below a usable screen", () => {
    expect(clampTermHeight(10)).toBe(TERM_MIN);
    expect(clampTermHeight(320)).toBe(320);
  });
});

describe("windowFor", () => {
  it("uses the inference until a window is pinned", () => {
    expect(windowFor("claude-opus-5", 200_000)).toBe(200_000);
    expect(isPinned("claude-opus-5")).toBe(false);
  });

  it("prefers the model's own pin over the catch-all", () => {
    prefs.windows["*"] = 500_000;
    prefs.windows["claude-opus-5"] = 1_000_000;
    expect(windowFor("claude-opus-5", 200_000)).toBe(1_000_000);
    expect(windowFor("claude-sonnet-5", 200_000)).toBe(500_000);
    expect(isPinned("claude-sonnet-5")).toBe(true);
  });

  it("applies the catch-all to a session with no model on file", () => {
    prefs.windows["*"] = 500_000;
    expect(windowFor(null, 200_000)).toBe(500_000);
  });
});

describe("the action column's floor", () => {
  it("is wide enough that a control is ellipsized rather than clipped", () => {
    expect(ACT_MIN).toBeGreaterThan(WIDTH_MIN);
  });
});

describe("withProtocol", () => {
  it("appends the protocol to a task", () => {
    const prompt = withProtocol("  Build the export path.  ");
    expect(prompt.startsWith("Build the export path.\n\n")).toBe(true);
    expect(prompt.endsWith(AUTO_CONTINUE_PROTOCOL)).toBe(true);
  });

  it("sends nothing for a session with no task: there is nothing to carry", () => {
    expect(withProtocol("")).toBe("");
    expect(withProtocol("   \n  ")).toBe("");
  });

  it("names each marker exactly once, as its own signal", () => {
    // The protocol tells the session that each marker is a signal in its own
    // right; a second mention of one inside the brief is what the Rust side's
    // `says_done` had to be taught to ignore.
    const count = (marker: string) =>
      AUTO_CONTINUE_PROTOCOL.split(marker).length - 1;
    expect(count("<<<FLEETVIEW-CONTINUE")).toBe(1);
    expect(count("FLEETVIEW-CONTINUE>>>")).toBe(1);
    expect(count("<<<FLEETVIEW-DONE>>>")).toBe(1);
  });
});

describe("silenced confirmations", () => {
  it("asks every confirmation until one is switched off", () => {
    expect(confirmSkipped("stop")).toBe(false);
    skipConfirm("stop");
    expect(confirmSkipped("stop")).toBe(true);
    // One answer is about one dialog: detaching says nothing about removing.
    expect(confirmSkipped("remove")).toBe(false);
    expect(skippedConfirmCount()).toBe(1);
  });

  it("puts them all back", () => {
    skipConfirm("stop");
    skipConfirm("queue.clear");
    restoreConfirms();
    expect(skippedConfirmCount()).toBe(0);
    expect(confirmSkipped("stop")).toBe(false);
  });

  it("drops a key this build no longer has", () => {
    const base = reconcile({
      confirmSkip: { stop: true, "term.nonesuch": true, remove: false },
    });
    expect(base.confirmSkip).toEqual({ stop: true });
  });
});
