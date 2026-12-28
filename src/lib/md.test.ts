import { describe, expect, it } from "vitest";

import { blocksOf, type Block } from "./md";

/** The text of a block, marks dropped: enough to say the shape came out
 *  right without spelling out every span. */
function textOf(b: Block): string {
  if (b.kind === "code") return b.text;
  if (b.kind === "rule") return "---";
  if (b.kind === "list") {
    return b.items.map((i) => i.spans.map((s) => s.text).join("")).join("|");
  }
  return b.spans.map((s) => s.text).join("");
}

describe("blocksOf", () => {
  it("turns a hash line into a heading rather than printing the hashes", () => {
    const [b] = blocksOf("## Plan");
    expect(b).toMatchObject({ kind: "heading", level: 2 });
    expect(textOf(b)).toBe("Plan");
  });

  it("reads a quote without its angle bracket", () => {
    const [b] = blocksOf("> said so\n> twice");
    expect(b.kind).toBe("quote");
    expect(textOf(b)).toBe("said so\ntwice");
  });

  it("keeps a wrapped sentence in one paragraph", () => {
    const out = blocksOf("one line\nand its tail\n\nnext");
    expect(out.map(textOf)).toEqual(["one line\nand its tail", "next"]);
  });

  it("collects bullets into a list", () => {
    const [b] = blocksOf("- one\n- two");
    expect(b).toMatchObject({ kind: "list", ordered: false });
    expect(textOf(b)).toBe("one|two");
  });

  it("numbers an ordered list from the text", () => {
    const [b] = blocksOf("1. first\n2. second");
    expect(b).toMatchObject({ kind: "list", ordered: true });
    if (b.kind === "list") expect(b.items.map((i) => i.marker)).toEqual(["1.", "2."]);
  });

  it("starts a new list where the kind changes", () => {
    const out = blocksOf("- one\n1. two");
    expect(out.map((b) => b.kind)).toEqual(["list", "list"]);
  });

  it("hangs a wrapped item off the item above it", () => {
    const [b] = blocksOf("- one\n  still one\n- two");
    expect(textOf(b)).toBe("one\nstill one|two");
  });

  it("tells a rule from a bullet", () => {
    const out = blocksOf("text\n\n---\n\nmore");
    expect(out.map((b) => b.kind)).toEqual(["para", "rule", "para"]);
  });

  it("takes an underline as the heading it marks", () => {
    const out = blocksOf("Title\n=====\n\nbody");
    expect(out[0]).toMatchObject({ kind: "heading", level: 1 });
    expect(textOf(out[0])).toBe("Title");
  });

  it("keeps a fence out of the prose", () => {
    const out = blocksOf("before\n\n```ts\n## not a heading\n```\n\nafter");
    expect(out.map((b) => b.kind)).toEqual(["para", "code", "para"]);
    expect(out[1]).toMatchObject({ kind: "code", lang: "ts" });
    expect(textOf(out[1])).toBe("## not a heading");
  });

  it("runs an unclosed fence to the end, as a streaming answer arrives", () => {
    const out = blocksOf("here:\n\n```sh\nnpm run dev");
    expect(out[1]).toMatchObject({ kind: "code", lang: "sh" });
    expect(textOf(out[1])).toBe("npm run dev");
  });

  it("marks the inline spans", () => {
    const [b] = blocksOf("a **bold** and `code` and *it* and ~~gone~~");
    if (b.kind !== "para") throw new Error("expected a paragraph");
    expect(b.spans.filter((s) => s.strong).map((s) => s.text)).toEqual(["bold"]);
    expect(b.spans.filter((s) => s.code).map((s) => s.text)).toEqual(["code"]);
    expect(b.spans.filter((s) => s.em).map((s) => s.text)).toEqual(["it"]);
    expect(b.spans.filter((s) => s.del).map((s) => s.text)).toEqual(["gone"]);
  });

  it("leaves what is inside a code span alone", () => {
    const [b] = blocksOf("call `a ** b` here");
    if (b.kind !== "para") throw new Error("expected a paragraph");
    expect(b.spans.some((s) => s.strong)).toBe(false);
    expect(b.spans.find((s) => s.code)?.text).toBe("a ** b");
  });

  it("keeps a lone asterisk as text", () => {
    const [b] = blocksOf("2 * 3 is 6");
    expect(textOf(b)).toBe("2 * 3 is 6");
  });

  it("shows a link by its label and keeps the target", () => {
    const [b] = blocksOf("see [the docs](https://example.com)");
    if (b.kind !== "para") throw new Error("expected a paragraph");
    const link = b.spans.find((s) => s.href);
    expect(link?.text).toBe("the docs");
    expect(link?.href).toBe("https://example.com");
  });

  it("gives an empty answer no blocks", () => {
    expect(blocksOf("")).toEqual([]);
  });
});
