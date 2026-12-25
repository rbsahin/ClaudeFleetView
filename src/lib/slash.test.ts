import { describe, expect, it } from "vitest";
import {
  applyPick,
  matchCommands,
  slashQuery,
  type SlashCommand,
} from "./slash";

const all: SlashCommand[] = [
  { name: "clear", description: "Clear the conversation", source: "builtin" },
  {
    name: "compact",
    description: "Summarise the conversation",
    source: "builtin",
  },
  { name: "review", description: "Review a pull request", source: "builtin" },
  { name: "ship", description: "Ship it", source: "project" },
  { name: "dataviz", description: "Draw charts and graphs", source: "skill" },
  {
    name: "deploy:ship",
    description: "Ship through the plugin",
    source: "plugin",
  },
];

describe("slashQuery", () => {
  it("opens on a leading slash and reads what has been typed", () => {
    expect(slashQuery("/", 1)).toBe("");
    expect(slashQuery("/com", 4)).toBe("com");
    expect(slashQuery("/deploy:ship", 12)).toBe("deploy:ship");
  });

  it("stays shut for a slash that is not a command", () => {
    // A path in a sentence, which is most of the slashes anyone types.
    expect(slashQuery("see /tmp/x", 10)).toBeNull();
    expect(slashQuery("/clear and then", 15)).toBeNull();
    expect(slashQuery("", 0)).toBeNull();
    expect(slashQuery("clear", 5)).toBeNull();
  });

  it("follows the caret rather than the end of the draft", () => {
    // Typed `/cl`, then clicked back into the middle: still the same token.
    expect(slashQuery("/clear", 3)).toBe("cl");
    // And a caret past the token's end is past the menu.
    expect(slashQuery("/clear now", 10)).toBeNull();
  });
});

describe("matchCommands", () => {
  it("offers everything before anything is typed", () => {
    expect(matchCommands(all, "").map((c) => c.name)).toEqual(
      all.map((c) => c.name),
    );
  });

  it("puts what the name starts with first", () => {
    expect(matchCommands(all, "c").map((c) => c.name)).toEqual([
      "clear",
      "compact",
    ]);
  });

  it("finds a plugin command by the part after the colon", () => {
    // `ship` is a project command and `deploy:ship` a plugin's; the one whose
    // own name starts with it leads.
    expect(matchCommands(all, "ship").map((c) => c.name)).toEqual([
      "ship",
      "deploy:ship",
    ]);
  });

  it("falls back to the description, so a skill can be found by what it does", () => {
    expect(matchCommands(all, "charts").map((c) => c.name)).toEqual([
      "dataviz",
    ]);
  });

  it("is case-blind and bounded", () => {
    expect(matchCommands(all, "CLE").map((c) => c.name)).toEqual(["clear"]);
    expect(matchCommands(all, "", 2)).toHaveLength(2);
  });

  it("matches nothing rather than everything when nothing matches", () => {
    expect(matchCommands(all, "zzz")).toEqual([]);
  });
});

describe("applyPick", () => {
  it("replaces the half-typed name and leaves the caret after it", () => {
    expect(applyPick("/com", 4, "compact")).toEqual({
      text: "/compact ",
      caret: 9,
    });
  });

  it("keeps whatever was already after the caret", () => {
    expect(applyPick("/cl the file", 3, "clear")).toEqual({
      text: "/clear  the file",
      caret: 7,
    });
  });
});
