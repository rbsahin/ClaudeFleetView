/** The panel's half of the diagnostic log.
 *
 *  `log.rs` writes the file and owns every decision about it — whether logging
 *  is on, at what level, where the files go, how long they are kept. This side
 *  only hands it lines, and is the only place that knows the things the host
 *  cannot see: a call that never came back, an exception in a component, an
 *  event stream that went quiet while the window sat there looking fine.
 *
 *  Three rules it keeps:
 *
 *  * **Batched.** One IPC call per line would be a reason the window stopped
 *    answering rather than a record of one. Lines pool for a frame or two and
 *    go out together.
 *  * **Never recursive.** A failure of `log_write` is not logged, and neither
 *    is the call itself. Everything here swallows its own errors.
 *  * **No conversation content.** Sizes, counts, durations, ids and error text
 *    — never what was typed or what came back. The user sends this file to
 *    somebody. */

import { prefs, type LogLevel } from "./prefs.svelte";
import { call, watchCalls } from "./rpc";

// The level lives with the rest of the stored settings; it is re-exported here
// so a caller that logs does not have to import preferences to name a level.
export type { LogLevel };

/** Matches `log::Level`: a line is kept when its rank is at or below the
 *  configured one. */
const RANK: Record<LogLevel, number> = { error: 1, warn: 2, info: 3, debug: 4 };

/** How long lines pool before they are sent. Long enough that a burst — a
 *  component throwing on every row of a re-render — becomes one call, short
 *  enough that the last thing before a freeze has left. */
const FLUSH_AFTER = 500;

/** And a ceiling, so a burst does not wait on the timer. */
const FLUSH_AT = 32;

/** The most lines held at once. Past this the oldest go, and the count of what
 *  was dropped is sent in their place: a log that eats the memory it was meant
 *  to diagnose is worse than a gap. */
const QUEUE_MAX = 500;

/** A call slower than this is worth a line of its own. The host's own commands
 *  are written down on its side; what this adds is the round trip, which is
 *  the half that includes a webview nobody is servicing. */
const SLOW_CALL_MS = 3000;

/** How often the watchdog looks, and how long a silence has to be before it is
 *  reported.
 *
 *  The host publishes the list on a five-second heartbeat and samples at two
 *  (ten while hidden), so these are four or five missed beats — long enough
 *  not to fire on a slow scan, short enough that a report of "it just stops"
 *  has a line against it. */
const WATCH_EVERY = 5_000;
const SILENCE: Record<string, number> = { sessions: 25_000, metrics: 45_000 };

interface Line {
  level: LogLevel;
  scope: string;
  message: string;
}

let queue: Line[] = [];
let dropped = 0;
let timer: ReturnType<typeof setTimeout> | null = null;
/** Set while a batch is in flight, so a slow host cannot be sent two. */
let sending = false;

/** The level the host would keep, as the panel last read it. Read straight off
 *  the preferences rather than mirrored: there is one setting, and a mirror is
 *  one more thing that can be stale at the moment it matters. */
function gate(): number {
  const logging = prefs.logging;
  if (!logging?.enabled) return 0;
  return RANK[logging.level] ?? RANK.info;
}

export function logging(level: LogLevel): boolean {
  return RANK[level] <= gate();
}

/** Queues one line. The scope is prefixed with `ui.` by every caller here, so
 *  a file can be read as two columns: the host's scopes and the webview's. */
export function log(level: LogLevel, scope: string, message: string): void {
  if (!logging(level)) return;
  if (queue.length >= QUEUE_MAX) {
    queue.shift();
    dropped += 1;
  }
  queue.push({ level, scope: `ui.${scope}`, message });
  if (queue.length >= FLUSH_AT) {
    void flush();
    return;
  }
  timer ??= setTimeout(() => void flush(), FLUSH_AFTER);
}

export const logError = (scope: string, message: string) => log("error", scope, message);
export const logWarn = (scope: string, message: string) => log("warn", scope, message);
export const logInfo = (scope: string, message: string) => log("info", scope, message);
export const logDebug = (scope: string, message: string) => log("debug", scope, message);

/** Sends what is queued. Safe to call at any time, including with nothing to
 *  send. */
export async function flush(): Promise<void> {
  if (timer) {
    clearTimeout(timer);
    timer = null;
  }
  if (queue.length === 0) return;
  if (sending) {
    // A batch is already on its way. The rest waits for the timer rather than
    // being sent behind it — without this a burst that outran one call would
    // sit in the queue until the next line happened to come along, which on a
    // panel that has just frozen is never.
    timer = setTimeout(() => void flush(), FLUSH_AFTER);
    return;
  }
  const lines = queue;
  queue = [];
  if (dropped > 0) {
    lines.push({
      level: "warn",
      scope: "ui.log",
      message: `${dropped} line(s) dropped: the panel was writing faster than the host was reading`,
    });
    dropped = 0;
  }
  sending = true;
  try {
    await call("log_write", { lines });
  } catch {
    // Nowhere to report this: the one thing that must not be logged is the
    // logging. The lines are gone rather than retried — a host that cannot
    // take them is not going to take them on the next tick either, and a
    // growing retry queue is the failure this was meant to catch.
  } finally {
    sending = false;
  }
}

/* ------------------------------------------------------------- watchdog -- */

/** When each pushed event last arrived, and whether its silence has been
 *  reported. */
const seen = new Map<string, { at: number; reported: boolean }>();

/** Records that a pushed event arrived. Called from the subscriptions in
 *  `App.svelte`, which are the panel's only sign that the host is still
 *  there. */
export function noteEvent(name: string): void {
  const prior = seen.get(name);
  const now = Date.now();
  if (prior?.reported) {
    logWarn("stream", `${name} resumed after ${now - prior.at}ms`);
  }
  seen.set(name, { at: now, reported: false });
}

/** Starts watching for a host that has gone quiet. Returns the stop function.
 *
 *  This is the one symptom the panel cannot otherwise report: nothing has
 *  failed, no call has returned an error, the window redraws — and the table
 *  is simply from five minutes ago. */
export function watchStreams(): () => void {
  const id = setInterval(() => {
    if (!logging("warn")) return;
    const now = Date.now();
    for (const [name, limit] of Object.entries(SILENCE)) {
      const last = seen.get(name);
      if (!last || last.reported) continue;
      if (now - last.at < limit) continue;
      last.reported = true;
      logWarn("stream", `no ${name} event for ${now - last.at}ms`);
    }
  }, WATCH_EVERY);
  return () => clearInterval(id);
}

/* -------------------------------------------------------------- install -- */

/** Hooks up everything that reports itself: calls, exceptions, rejections, and
 *  the page going away. Returns the function that undoes it.
 *
 *  Installed once, from `App.svelte`, before anything else runs — an exception
 *  thrown during startup is the one a report most often turns on. */
export function install(): () => void {
  watchCalls((cmd, ms, error) => {
    if (error !== undefined) {
      logError("rpc", `${cmd} failed after ${Math.round(ms)}ms: ${error}`);
      return;
    }
    if (ms >= SLOW_CALL_MS) {
      logWarn("rpc", `${cmd} took ${Math.round(ms)}ms`);
      return;
    }
    logDebug("rpc", `${cmd} ${Math.round(ms)}ms`);
  });

  const onError = (e: ErrorEvent) => {
    // The message and where it came from; never the user's data, which is what
    // the stack's own frames would be full of.
    logError(
      "window",
      `${e.message} at ${e.filename ?? "?"}:${e.lineno ?? 0}:${e.colno ?? 0}`
    );
    void flush();
  };
  const onRejection = (e: PromiseRejectionEvent) => {
    logError("window", `unhandled rejection: ${describe(e.reason)}`);
    void flush();
  };
  // A webview being torn down takes whatever is queued with it, and the last
  // few lines before a close are the ones that say why it closed.
  const onHide = () => void flush();

  window.addEventListener("error", onError);
  window.addEventListener("unhandledrejection", onRejection);
  window.addEventListener("pagehide", onHide);
  document.addEventListener("visibilitychange", onHide);

  const stopWatching = watchStreams();

  return () => {
    stopWatching();
    watchCalls(null);
    window.removeEventListener("error", onError);
    window.removeEventListener("unhandledrejection", onRejection);
    window.removeEventListener("pagehide", onHide);
    document.removeEventListener("visibilitychange", onHide);
    void flush();
  };
}

/** Test seam: everything this module remembers between calls. */
export function reset(): void {
  if (timer) clearTimeout(timer);
  timer = null;
  queue = [];
  dropped = 0;
  sending = false;
  seen.clear();
}

/** What an error is, in one line, whatever shape it arrived in. */
export function describe(reason: unknown): string {
  if (reason instanceof Error) return `${reason.name}: ${reason.message}`;
  if (typeof reason === "string") return reason;
  try {
    return JSON.stringify(reason) ?? String(reason);
  } catch {
    return String(reason);
  }
}
