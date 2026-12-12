import { describe, expect, it } from "vitest";
import {
  candidates,
  isOver,
  move,
  parseJob,
  parseJobs,
  parseUpdate,
  pending,
  wouldCycle,
  type Job,
  type JobStatus,
} from "./jobs.svelte";

/** A job as the host serialises one, with only what a test cares about. */
function job(over: Partial<Job> = {}): Job {
  return {
    id: "a",
    cwd: "C:\\repo",
    prompt: "do a",
    model: null,
    effort: null,
    dependsOn: null,
    status: "pending",
    sessionId: null,
    createdAt: 1,
    startedAt: null,
    endedAt: null,
    ...over,
  };
}

describe("reading the host's worklist", () => {
  it("keeps every field a job carries", () => {
    const wire = {
      id: "j1",
      cwd: "C:\\repo",
      prompt: "ship it",
      model: "opus",
      effort: "high",
      dependsOn: "j0",
      status: "running",
      sessionId: "bg-7",
      createdAt: 10,
      startedAt: 20,
      endedAt: null,
    };
    expect(parseJob(wire)).toEqual(wire);
  });

  it("drops a row it could not draw and keeps the rest", () => {
    const list = [
      { id: "", cwd: "C:\\repo" },
      { id: "j2" },
      job({ id: "j3" }),
      "not a job",
      null,
    ];
    expect(parseJobs(list).map((j) => j.id)).toEqual(["j3"]);
  });

  it("reads the list out of the stored shape as well as a bare array", () => {
    expect(parseJobs({ jobs: [job({ id: "j4" })] }).map((j) => j.id)).toEqual([
      "j4",
    ]);
    expect(parseJobs({ nope: 1 })).toEqual([]);
    expect(parseJobs(null)).toEqual([]);
  });

  it("reads a status it does not know as pending", () => {
    // A host from a later build with a status this one has never heard of: the
    // row is still a row, and pending is the status that decides nothing.
    expect(parseJob({ id: "j5", cwd: "C:\\r", status: "paused" })?.status).toBe(
      "pending",
    );
    expect(parseJob({ id: "j6", cwd: "C:\\r" })?.status).toBe("pending");
  });

  it("falls back field by field rather than losing the job", () => {
    const parsed = parseJob({ id: "j7", cwd: "C:\\r", prompt: 42, model: 7 });
    expect(parsed).not.toBeNull();
    expect(parsed?.prompt).toBe("");
    expect(parsed?.model).toBeNull();
    expect(parsed?.createdAt).toBe(0);
  });
});

describe("reading an update", () => {
  it("carries the actions and the worklist they were recorded in", () => {
    const update = parseUpdate({
      actions: [
        { action: "start", job: job({ id: "j1" }) },
        { action: "finish", id: "j0" },
        { action: "fail", id: "j9", why: "neverStarted" },
      ],
      jobs: [job({ id: "j0", status: "done" }), job({ id: "j1" })],
    });
    expect(update.actions).toEqual([
      { action: "start", job: job({ id: "j1" }) },
      { action: "finish", id: "j0" },
      { action: "fail", id: "j9", why: "neverStarted" },
    ]);
    expect(update.jobs.map((j) => j.id)).toEqual(["j0", "j1"]);
  });

  it("drops an action it cannot act on", () => {
    const update = parseUpdate({
      actions: [
        { action: "start" },
        { action: "start", job: { id: "" } },
        { action: "finish" },
        { action: "whatever", id: "j1" },
        null,
      ],
      jobs: [],
    });
    expect(update.actions).toEqual([]);
  });

  it("reads an unknown reason as the one that says less", () => {
    const update = parseUpdate({
      actions: [{ action: "fail", id: "j1", why: "exploded" }],
    });
    expect(update.actions).toEqual([
      { action: "fail", id: "j1", why: "vanished" },
    ]);
    expect(update.jobs).toEqual([]);
  });
});

describe("the queue as the header counts it", () => {
  it("counts what is waiting and what is running", () => {
    const jobs = [
      job({ id: "a", status: "pending" }),
      job({ id: "b", status: "running" }),
      job({ id: "c", status: "done" }),
      job({ id: "d", status: "failed" }),
      job({ id: "e", status: "cancelled" }),
    ];
    expect(pending(jobs)).toBe(2);
    const over: JobStatus[] = ["done", "failed", "cancelled"];
    expect(over.every(isOver)).toBe(true);
    expect(isOver("pending") || isOver("running")).toBe(false);
  });
});

describe("reordering", () => {
  const jobs = [job({ id: "a" }), job({ id: "b" }), job({ id: "c" })];
  const ids = (list: Job[]) => list.map((j) => j.id);

  it("moves a job one place", () => {
    expect(ids(move(jobs, "c", -1))).toEqual(["a", "c", "b"]);
    expect(ids(move(jobs, "a", 1))).toEqual(["b", "a", "c"]);
  });

  it("is no move off either end, or for a job that is not there", () => {
    expect(ids(move(jobs, "a", -1))).toEqual(["a", "b", "c"]);
    expect(ids(move(jobs, "c", 1))).toEqual(["a", "b", "c"]);
    expect(ids(move(jobs, "z", 1))).toEqual(["a", "b", "c"]);
  });
});

describe("what a job may be made to wait for", () => {
  const chain = [
    job({ id: "a" }),
    job({ id: "b", dependsOn: "a" }),
    job({ id: "c", dependsOn: "b" }),
  ];

  it("refuses itself and anything that waits for it", () => {
    expect(wouldCycle(chain, "a", "a")).toBe(true);
    expect(wouldCycle(chain, "a", "b")).toBe(true);
    expect(wouldCycle(chain, "a", "c")).toBe(true);
  });

  it("allows what is already ahead of it", () => {
    expect(wouldCycle(chain, "c", "a")).toBe(false);
    expect(wouldCycle(chain, "b", "a")).toBe(false);
    expect(wouldCycle(chain, "a", "")).toBe(false);
  });

  it("offers only the jobs that would not close a loop", () => {
    expect(candidates(chain, "a").map((j) => j.id)).toEqual([]);
    expect(candidates(chain, "c").map((j) => j.id)).toEqual(["a", "b"]);
  });

  it("does not spin on a loop that is already stored", () => {
    // Two jobs waiting for each other, as a hand-edited file could hold.
    const looped = [
      job({ id: "a", dependsOn: "b" }),
      job({ id: "b", dependsOn: "a" }),
    ];
    expect(wouldCycle(looped, "c", "a")).toBe(true);
  });
});
