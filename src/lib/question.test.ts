import { describe, expect, it } from "vitest";
import { looksLikeQuestion } from "./question";

describe("looksLikeQuestion", () => {
  it("reads a message that ends in a question mark as a question", () => {
    expect(looksLikeQuestion("Which branch should I target?")).toBe(true);
    // Only the last non-blank line counts: a question asked and then answered
    // mid-message is not what the session is waiting on.
    expect(looksLikeQuestion("Should I? Yes.\nDone, moving on.")).toBe(false);
  });

  it("looks past trailing emphasis, quotes and brackets", () => {
    expect(looksLikeQuestion("**Shall I delete the branch?**")).toBe(true);
    expect(looksLikeQuestion('He asked "now what?"')).toBe(true);
    expect(looksLikeQuestion("Proceed? (y/n)")).toBe(false);
  });

  it("accepts the full-width question mark", () => {
    expect(looksLikeQuestion("続けますか？")).toBe(true);
  });

  it("ignores trailing blank lines", () => {
    expect(looksLikeQuestion("Which one?\n\n   \n")).toBe(true);
  });

  it("is false for anything with no question in its last line", () => {
    expect(looksLikeQuestion("Phase 2 is finished.")).toBe(false);
    expect(looksLikeQuestion("")).toBe(false);
    expect(looksLikeQuestion(null)).toBe(false);
  });

  it("does not mistake a handoff block for a question", () => {
    // The block's closing marker is the last line, and the loop depends on
    // this: a handoff read as a question would never be carried.
    const handoff = [
      "Phase 1 done. Next: the export path.",
      "<<<FLEETVIEW-CONTINUE",
      "Read PLAN.md, then start phase 2. Which file first? the plan says.",
      "FLEETVIEW-CONTINUE>>>",
    ].join("\n");
    expect(looksLikeQuestion(handoff)).toBe(false);
  });
});
