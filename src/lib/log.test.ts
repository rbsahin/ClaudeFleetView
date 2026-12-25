import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

interface Sent {
  level: string;
  scope: string;
  message: string;
}

const batches: Sent[][] = [];
vi.mock("./rpc", () => ({
  call: (name: string, args: Record<string, unknown>) => {
    if (name === "log_write") batches.push(args.lines as Sent[]);
    return Promise.resolve(null);
  },
  watchCalls: () => {},
}));

const { flush, log, logDebug, logWarn, logging, noteEvent, reset, watchStreams, describe: say } =
  await import("./log");
const { defaults, prefs } = await import("./prefs.svelte");

beforeEach(() => {
  batches.length = 0;
  reset();
  Object.assign(prefs, defaults());
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

/** The whole of the gate is `prefs.logging`, so turning it on is what a test
 *  does before expecting anything to be written. */
function on(level: "error" | "warn" | "info" | "debug" = "info") {
  prefs.logging.enabled = true;
  prefs.logging.level = level;
}

describe("the switch", () => {
  it("writes nothing at all while it is off", async () => {
    log("error", "boot", "something broke");
    await flush();
    expect(batches).toEqual([]);
    expect(logging("error")).toBe(false);
  });

  it("keeps a level at or above the one chosen, and drops the rest", async () => {
    on("warn");
    expect(logging("error")).toBe(true);
    expect(logging("warn")).toBe(true);
    expect(logging("info")).toBe(false);
    expect(logging("debug")).toBe(false);

    logWarn("scan", "slow");
    logDebug("rpc", "list_sessions 4ms");
    await flush();
    expect(batches.flat().map((l) => l.message)).toEqual(["slow"]);
  });
});

describe("batching", () => {
  it("sends a run of lines as one call, after the pool has settled", async () => {
    on();
    log("info", "a", "one");
    log("info", "a", "two");
    expect(batches).toEqual([]);

    await vi.advanceTimersByTimeAsync(600);
    expect(batches.length).toBe(1);
    expect(batches[0].map((l) => l.message)).toEqual(["one", "two"]);
  });

  it("marks every line with where in the panel it came from", async () => {
    on();
    log("info", "stream", "quiet");
    await flush();
    expect(batches[0][0]).toMatchObject({ level: "info", scope: "ui.stream" });
  });

  it("drops the oldest lines rather than growing without bound, and says so", async () => {
    on();
    // Well past the ceiling, with the timer held so nothing drains.
    for (let i = 0; i < 700; i += 1) log("info", "spin", `line ${i}`);
    // Long enough for the queue to drain behind the batch that was already in
    // flight when the burst began.
    await vi.advanceTimersByTimeAsync(5000);

    const sent = batches.flat();
    // Some of it never left — that is the point — and what did keeps the
    // newest lines plus a note saying how much was thrown away.
    expect(sent.length).toBeLessThan(700);
    expect(sent.some((l) => l.message === "line 699")).toBe(true);
    expect(sent.some((l) => /line\(s\) dropped/.test(l.message))).toBe(true);
  });
});

describe("the watchdog", () => {
  it("reports a stream that has gone quiet once, and its return", async () => {
    on("warn");
    const stop = watchStreams();
    noteEvent("sessions");

    // Inside the window: nothing to say.
    await vi.advanceTimersByTimeAsync(10_000);
    await flush();
    expect(batches.flat()).toEqual([]);

    // Past it: said once, however many times the watchdog looks.
    await vi.advanceTimersByTimeAsync(30_000);
    await flush();
    const quiet = batches.flat().filter((l) => l.message.startsWith("no sessions event"));
    expect(quiet.length).toBe(1);

    batches.length = 0;
    noteEvent("sessions");
    await flush();
    expect(batches.flat()[0].message).toMatch(/^sessions resumed after \d+ms$/);

    stop();
  });

  it("stays quiet about a stream that was never subscribed", async () => {
    on("warn");
    const stop = watchStreams();
    await vi.advanceTimersByTimeAsync(60_000);
    await flush();
    expect(batches.flat()).toEqual([]);
    stop();
  });
});

describe("describing an error", () => {
  it("puts any shape of failure on one line", () => {
    expect(say(new TypeError("nope"))).toBe("TypeError: nope");
    expect(say("plain")).toBe("plain");
    expect(say({ code: 5 })).toBe('{"code":5}');
  });
});
