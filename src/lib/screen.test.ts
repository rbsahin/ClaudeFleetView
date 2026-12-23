import { describe, expect, it } from "vitest";
import { screenText, type ScreenBuffer, type ScreenRow } from "./screen";

/** A screen described the way a person would: the rows, in order, and how far
 *  down the first visible one is. A row written as `>text` continues the one
 *  above it, which is what xterm marks as wrapped. */
function buffer(rows: string[], viewportY = 0): ScreenBuffer {
  const lines: ScreenRow[] = rows.map((row) => ({
    isWrapped: row.startsWith(">"),
    translateToString: () => (row.startsWith(">") ? row.slice(1) : row),
  }));
  return {
    length: lines.length,
    viewportY,
    getLine: (i) => lines[i],
  };
}

describe("screenText", () => {
  it("takes the visible rows and leaves the scrollback alone", () => {
    const buf = buffer(["old one", "old two", "on screen", "also on screen"], 2);
    expect(screenText(buf, 2)).toBe("on screen\nalso on screen");
  });

  it("joins a line that wrapped at the window edge back into one", () => {
    const buf = buffer(["C:\\Projeler\\fleetview\\src", ">-tauri\\src\\pty.rs"]);
    expect(screenText(buf, 2)).toBe("C:\\Projeler\\fleetview\\src-tauri\\src\\pty.rs");
  });

  it("starts a line on the first row kept, continuation or not", () => {
    // The row this one wraps from is above the screen and was not asked for.
    const buf = buffer(["first half of a long line", ">second half", "next line"], 1);
    expect(screenText(buf, 2)).toBe("second half\nnext line");
  });

  it("drops the blank rows under a screen that is not full", () => {
    const buf = buffer(["a line", "", "   ", ""]);
    expect(screenText(buf, 4)).toBe("a line");
  });

  it("keeps a blank row that has text under it", () => {
    const buf = buffer(["a line", "", "another"]);
    expect(screenText(buf, 3)).toBe("a line\n\nanother");
  });

  it("stops at the end of the buffer when the grid claims more rows", () => {
    const buf = buffer(["only row"]);
    expect(screenText(buf, 24)).toBe("only row");
  });

  it("is nothing at all for an empty screen", () => {
    expect(screenText(buffer(["", ""]), 2)).toBe("");
  });
});
