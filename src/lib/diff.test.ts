import { describe, expect, it } from "vitest";

import { label, lines, parseFileDiff, parseHunk, parseSummary, totals } from "./diff";

describe("parseSummary", () => {
  it("reads a file list and keeps every field the host sent", () => {
    const s = parseSummary({
      files: [
        {
          path: "src/main.rs",
          oldPath: null,
          status: "modified",
          added: 3,
          removed: 1,
          binary: false,
        },
      ],
      truncated: false,
    });
    expect(s.files).toEqual([
      {
        path: "src/main.rs",
        oldPath: null,
        status: "modified",
        added: 3,
        removed: 1,
        binary: false,
      },
    ]);
    expect(s.truncated).toBe(false);
  });

  it("drops an entry with no path and keeps the rest of the list", () => {
    const s = parseSummary({
      files: [{ status: "modified" }, null, "nonsense", { path: "", status: "added" }, { path: "a" }],
    });
    expect(s.files.map((f) => f.path)).toEqual(["a"]);
  });

  it("reads a status it has never heard of as unknown rather than dropping the file", () => {
    // The file did change; forgetting that because the letter is new would be
    // the one unrecoverable answer.
    const s = parseSummary({ files: [{ path: "a.rs", status: "quantum" }] });
    expect(s.files[0].status).toBe("unknown");
  });

  it("answers an empty list for a payload that is not a summary at all", () => {
    for (const raw of [null, undefined, 42, "no", {}, { files: "nope" }]) {
      expect(parseSummary(raw)).toEqual({ files: [], truncated: false });
    }
  });

  it("refuses a count that is not a count", () => {
    const s = parseSummary({
      files: [{ path: "a", added: -4, removed: "many" }, { path: "b", added: 2.6 }],
    });
    expect(s.files[0]).toMatchObject({ added: 0, removed: 0 });
    expect(s.files[1].added).toBe(3);
  });

  it("carries a cut list through, because a list that stops silently lies", () => {
    expect(parseSummary({ files: [], truncated: true }).truncated).toBe(true);
  });
});

describe("parseFileDiff", () => {
  it("reads the text and its two flags", () => {
    expect(parseFileDiff({ text: "@@ -1 +1 @@\n", truncated: true, binary: false })).toEqual({
      text: "@@ -1 +1 @@\n",
      truncated: true,
      binary: false,
    });
  });

  it("answers an empty diff for anything that is not one", () => {
    for (const raw of [null, 7, { text: 12 }]) {
      expect(parseFileDiff(raw)).toEqual({ text: "", truncated: false, binary: false });
    }
  });
});

describe("totals", () => {
  it("adds up both columns", () => {
    const files = parseSummary({
      files: [
        { path: "a", added: 3, removed: 1 },
        { path: "b", added: 10, removed: 0 },
      ],
    }).files;
    expect(totals(files)).toEqual({ added: 13, removed: 1 });
    expect(totals([])).toEqual({ added: 0, removed: 0 });
  });
});

describe("label", () => {
  it("leaves a plain path alone", () => {
    expect(label(parseSummary({ files: [{ path: "src/main.rs" }] }).files[0])).toBe("src/main.rs");
  });

  it("shows a rename as both names, without the directories they share", () => {
    const one = (path: string, oldPath: string) =>
      label(parseSummary({ files: [{ path, oldPath }] }).files[0]);
    expect(one("src/b/x.rs", "src/a/x.rs")).toBe("a/x.rs → b/x.rs");
    expect(one("new.rs", "old.rs")).toBe("old.rs → new.rs");
    // Nothing shared: both names in full.
    expect(one("docs/new.md", "src/old.rs")).toBe("src/old.rs → docs/new.md");
    // The file name itself is never peeled off, even when it is the same.
    expect(one("b/x.rs", "a/x.rs")).toBe("a/x.rs → b/x.rs");
  });
});

describe("parseHunk", () => {
  it("reads both starting lines", () => {
    expect(parseHunk("@@ -12,7 +14,9 @@")).toEqual({ old: 12, new: 14 });
    expect(parseHunk("@@ -12,7 +14,9 @@ fn main() {")).toEqual({ old: 12, new: 14 });
  });

  it("reads a count left out, which git does when it is 1", () => {
    expect(parseHunk("@@ -1 +1 @@")).toEqual({ old: 1, new: 1 });
  });

  it("survives a heading containing @@ of its own", () => {
    expect(parseHunk("@@ -1,2 +1,2 @@ /** @@ marks a hunk */")).toEqual({ old: 1, new: 1 });
  });

  it("refuses anything that is not a hunk header", () => {
    for (const bad of ["", "@@", "@@@", "not a hunk", "@@ -a,b +c,d @@", "@@ -1,2 @@"]) {
      expect(parseHunk(bad)).toBeNull();
    }
  });
});

describe("lines", () => {
  const diff = [
    "diff --git a/src/main.rs b/src/main.rs",
    "index 1234567..89abcde 100644",
    "--- a/src/main.rs",
    "+++ b/src/main.rs",
    "@@ -10,4 +10,5 @@ fn main() {",
    " let a = 1;",
    "-let b = 2;",
    "+let b = 3;",
    "+let c = 4;",
    " println!();",
    "",
  ].join("\n");

  it("classifies every line of a diff", () => {
    expect(lines(diff).map((l) => l.kind)).toEqual([
      "meta",
      "meta",
      "header",
      "header",
      "hunk",
      "context",
      "del",
      "add",
      "add",
      "context",
    ]);
  });

  it("reads the file headers before the additions, not as them", () => {
    // `+++ b/file` starts with `+`. Read in the wrong order it becomes an
    // added line of content, in every diff there is.
    const got = lines(diff);
    expect(got[2]).toMatchObject({ kind: "header", text: "--- a/src/main.rs" });
    expect(got[3]).toMatchObject({ kind: "header", text: "+++ b/src/main.rs" });
  });

  it("strips the leading mark from the content", () => {
    const got = lines(diff);
    expect(got[6].text).toBe("let b = 2;");
    expect(got[7].text).toBe("let b = 3;");
    expect(got[5].text).toBe("let a = 1;");
  });

  it("numbers each side down the hunk", () => {
    const got = lines(diff).filter((l) => l.kind !== "meta" && l.kind !== "header");
    expect(got.map((l) => [l.kind, l.old, l.new])).toEqual([
      ["hunk", null, null],
      ["context", 10, 10],
      ["del", 11, null],
      ["add", null, 11],
      ["add", null, 12],
      ["context", 12, 13],
    ]);
  });

  it("starts the numbers again at every hunk", () => {
    const got = lines(
      ["@@ -1,1 +1,1 @@", " a", "@@ -40,1 +50,1 @@", " b"].join("\n")
    ).filter((l) => l.kind === "context");
    expect(got.map((l) => [l.old, l.new])).toEqual([
      [1, 1],
      [40, 50],
    ]);
  });

  it("does not number a line it cannot place", () => {
    // A hunk header that did not parse leaves the numbers unknown; showing a
    // made-up one would be worse than showing none.
    const got = lines(["@@ broken @@", "+added", " context"].join("\n"));
    expect(got.map((l) => [l.kind, l.old, l.new])).toEqual([
      ["hunk", null, null],
      ["add", null, null],
      ["context", null, null],
    ]);
  });

  it("keeps the missing-newline note out of the numbering", () => {
    const got = lines(["@@ -1,1 +1,1 @@", "-a", "\\ No newline at end of file", "+a"].join("\n"));
    expect(got.map((l) => [l.kind, l.text, l.old, l.new])).toEqual([
      ["hunk", "@@ -1,1 +1,1 @@", null, null],
      ["del", "a", 1, null],
      ["marker", "No newline at end of file", null, null],
      ["add", "a", null, 1],
    ]);
  });

  it("reads a blank line inside a hunk as empty context", () => {
    // Written by git as a single space, which some tools drop. Either way it
    // is a line of the file and has to advance both counters.
    const got = lines(["@@ -1,3 +1,3 @@", " a", "", " c"].join("\n"));
    expect(got.map((l) => [l.kind, l.text, l.new])).toEqual([
      ["hunk", "@@ -1,3 +1,3 @@", null],
      ["context", "a", 1],
      ["context", "", 2],
      ["context", "c", 3],
    ]);
  });

  it("keeps git's own notes about a binary file as meta", () => {
    const got = lines(
      [
        "diff --git a/blob.bin b/blob.bin",
        "index 6d16585..5355707 100644",
        "Binary files a/blob.bin and b/blob.bin differ",
      ].join("\n")
    );
    expect(got.every((l) => l.kind === "meta")).toBe(true);
    expect(got).toHaveLength(3);
  });

  it("does not grow a blank row from the trailing newline", () => {
    expect(lines("@@ -1 +1 @@\n")).toHaveLength(1);
    expect(lines("")).toEqual([]);
  });

  it("strips the carriage return a Windows file brings into the diff", () => {
    const got = lines(["@@ -1,1 +1,1 @@\r", "+a line\r", " b\r"].join("\n"));
    expect(got.map((l) => l.text)).toEqual(["@@ -1,1 +1,1 @@", "a line", "b"]);
    expect(got[0].kind).toBe("hunk");
  });
});
