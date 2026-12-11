import { describe, expect, it } from "vitest";
import { pending, type Saved } from "./restore";
import type { Session } from "./types";

function saved(over: Partial<Saved> = {}): Saved {
  return {
    sessionId: "cfd1f596-8ef7-41ee-b916-ad8a771eb4de",
    jobId: "fc405963",
    cwd: "C:/code/app",
    name: "a session",
    model: null,
    effort: null,
    remote: false,
    ...over,
  };
}

function live(sessionId: string): Session {
  return { sessionId } as Session;
}

describe("pending", () => {
  it("keeps a saved session that is no longer running", () => {
    expect(pending([saved()], [])).toHaveLength(1);
  });

  it("skips one that survived the close", () => {
    const entry = saved();
    expect(pending([entry], [live(entry.sessionId)])).toEqual([]);
  });

  it("resumes a conversation only once", () => {
    expect(pending([saved(), saved()], [])).toHaveLength(1);
  });

  it("drops an entry with nothing to spawn from", () => {
    expect(pending([saved({ sessionId: "" }), saved({ cwd: "" })], [])).toEqual(
      [],
    );
  });
});
