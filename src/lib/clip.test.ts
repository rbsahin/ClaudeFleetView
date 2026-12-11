import { describe, expect, it } from "vitest";
import { imageRef } from "./clip";

describe("imageRef", () => {
  it("pastes a plain path bare, with room for the next word", () => {
    expect(imageRef("C:\\Temp\\fleetview-paste\\paste-1.png")).toBe(
      "C:\\Temp\\fleetview-paste\\paste-1.png "
    );
  });

  it("quotes a path with a space in it", () => {
    expect(imageRef("C:\\My Temp\\paste-1.png")).toBe('"C:\\My Temp\\paste-1.png" ');
  });

  it("escapes a quote inside the path rather than ending the quoting early", () => {
    expect(imageRef('C:\\od"d\\paste-1.png')).toBe('"C:\\od\\"d\\paste-1.png" ');
  });

  it("is nothing at all when there was no image", () => {
    expect(imageRef("")).toBe("");
  });
});
