import { describe, expect, it } from "vitest";
import { allowed, isBackground, stripAnsi } from "./manage";
import type { Session } from "./types";

function session(over: Partial<Session> = {}): Session {
  return {
    sessionId: "cfd1f596-8ef7-41ee-b916-ad8a771eb4de",
    pid: 1234,
    procStart: null,
    name: "a session",
    cwd: "C:/code/app",
    repo: null,
    branch: null,
    version: null,
    state: "idle",
    rawStatus: "idle",
    stateSince: null,
    ownership: "observed",
    source: "terminal",
    kind: "interactive",
    jobId: null,
    remote: false,
    context: null,
    model: null,
    effort: null,
    usage: null,
    doing: null,
    lastUserMessage: null,
    pendingQuestion: null,
    handoff: null,
    handoffDone: false,
    startedAt: null,
    updatedAt: null,
    lastActivityAt: null,
    ...over,
  } as Session;
}

const ESC = String.fromCharCode(27);
const BEL = String.fromCharCode(7);

describe("stripAnsi", () => {
  it("drops colour and cursor sequences", () => {
    expect(stripAnsi(`${ESC}[32mdone${ESC}[0m`)).toBe("done");
    expect(stripAnsi(`${ESC}[2J${ESC}[1;1Hcleared`)).toBe("cleared");
  });

  it("drops an OSC string however it is terminated", () => {
    expect(stripAnsi(`${ESC}]0;window title${BEL}body`)).toBe("body");
    expect(stripAnsi(`${ESC}]0;title${ESC}${String.fromCharCode(92)}body`)).toBe(
      "body"
    );
  });

  it("turns a bare carriage return into a line break, not a lost line", () => {
    // A progress line redrawn in place would otherwise collapse onto itself.
    expect(stripAnsi("10%\r50%\r100%")).toBe("10%\n50%\n100%");
    // A real CRLF stays one line break.
    expect(stripAnsi("one\r\ntwo")).toBe("one\ntwo");
  });

  it("collapses a run of blank lines and trims the ends", () => {
    expect(stripAnsi("\n\n  one\n\n\n\n\ntwo  \n\n")).toBe("one\n\ntwo");
  });

  it("leaves plain text alone", () => {
    expect(stripAnsi("npm test")).toBe("npm test");
    expect(stripAnsi("")).toBe("");
  });
});

describe("isBackground", () => {
  it("needs a job id as well as a background kind", () => {
    expect(isBackground(session({ kind: "bg", jobId: "fc405963" }))).toBe(true);
    // The CLI's other spelling for the same thing.
    expect(
      isBackground(session({ kind: "background", jobId: "fc405963" }))
    ).toBe(true);
    // Without an id there is nothing for the CLI to address.
    expect(isBackground(session({ kind: "bg", jobId: null }))).toBe(false);
  });

  it("is false for a session running in somebody else's terminal", () => {
    expect(
      isBackground(session({ kind: "interactive", jobId: "fc405963" }))
    ).toBe(false);
  });
});

describe("allowed", () => {
  it("offers a shell and the transcript for an observed session", () => {
    expect(allowed(session())).toEqual(["shell", "transcript"]);
  });

  it("offers waking and nothing that needs a process for a sleeping one", () => {
    expect(allowed(session({ kind: "bg", jobId: null, state: "asleep" }))).toEqual([
      "wake",
      "transcript",
      "shell",
      "remove",
    ]);
  });

  it("offers the full set for one FleetView can drive", () => {
    expect(allowed(session({ kind: "bg", jobId: "fc405963" }))).toEqual([
      "attach",
      "shell",
      "logs",
      "transcript",
      "sleep",
      "respawn",
      "stop",
      "remove",
    ]);
  });
});
