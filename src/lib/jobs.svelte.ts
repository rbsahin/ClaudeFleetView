/** The queue, as the panel holds it: the worklist to draw, and the hands that
 *  carry out what the host asks for.
 *
 *  The decision — is this job finished, may the next one start — is not here.
 *  It is `queue.rs`, under `cargo test`, because the host is what has the scan
 *  and getting that decision wrong is the one expensive failure in this
 *  feature. Every scan the host plans, records the plan, writes the file, and
 *  publishes a `queue` event carrying both the actions it wants performed and
 *  the worklist they have already been recorded in. This file:
 *
 *  * **Holds the rows.** `queue.jobs` is whatever the last event said, or
 *    `queue_load` at startup. Nothing is computed from it; the panel is not a
 *    second opinion about what is running.
 *  * **Performs a `start`.** One `claude --bg` in the job's directory, with
 *    its prompt, model and effort, and then `queue_attach` so the host knows
 *    which session to watch. `finish` and `fail` need nothing done: the host
 *    has already applied them, and they arrive so the rows redraw.
 *  * **Sends edits.** Adding, reordering, editing and deleting all go through
 *    `queue_save`, which merges rather than overwrites — see `queue::merge`
 *    for which half of a row each side owns — and what comes back is what is
 *    stored, so the panel draws the merge and not its own guess at it.
 *
 *  Named for the jobs rather than for the queue because `Queue.svelte` is the
 *  panel beside it, and two files whose names differ only in case are one file
 *  to a Windows compiler.
 *
 *  A `start` is performed exactly once because the host only publishes actions
 *  it actually applied, so a job cannot be handed out twice. The one case that
 *  is not covered is two panels on one host — the Tauri window and a browser
 *  on the same machine — which would both be told to start the same job and
 *  both would. That is written down as a limit rather than guessed at here:
 *  there is nothing in a panel that can tell it is the only one.
 */

import { startSession } from "./manage";
import { call, subscribe } from "./rpc";

export type JobStatus = "pending" | "running" | "done" | "failed" | "cancelled";

/** Why a job was given up on, as `queue::Why` serialises it. */
export type Why = "vanished" | "neverStarted";

/** One piece of work. The field names are the host's, so a job crosses the
 *  wire unchanged in both directions. */
export interface Job {
  id: string;
  cwd: string;
  prompt: string;
  /** Null is "whatever the CLI defaults to", not a particular model. */
  model: string | null;
  effort: string | null;
  /** The id of the one job this waits for, or null. Satisfied only by that
   *  job reaching `done`; an id that names nothing never is. */
  dependsOn: string | null;
  status: JobStatus;
  /** How the host addresses the session that is running it: the background
   *  job id `claude attach` takes. */
  sessionId: string | null;
  createdAt: number;
  startedAt: number | null;
  endedAt: number | null;
}

/** What the host wants done about one job. */
export type QueueAction =
  | { action: "start"; job: Job }
  | { action: "finish"; id: string }
  | { action: "fail"; id: string; why: Why };

export interface QueueUpdate {
  actions: QueueAction[];
  jobs: Job[];
}

/** The worklist as the host last described it. A plain object around the array
 *  so a component can hold `queue` and still see a replaced list. */
export const queue = $state<{ jobs: Job[] }>({ jobs: [] });

/** Why a `start` did not happen, by job id: a directory that has gone, a
 *  `claude` that would not run. Kept here rather than on the row because it is
 *  this panel's news — the host's own account of the job is that it is running
 *  and has no session, which it gives up on after a minute of that. */
export const failures = $state<Record<string, string>>({});

/** How many jobs the queue is carrying: waiting plus running. What the
 *  header's chip counts, and the reason the panel is worth opening. */
export function pending(jobs: Job[] = queue.jobs): number {
  return jobs.filter((j) => j.status === "pending" || j.status === "running")
    .length;
}

/** Whether a status is over, however it ended. The same rule as
 *  `Status::is_over`. */
export function isOver(status: JobStatus): boolean {
  return status === "done" || status === "failed" || status === "cancelled";
}

const STATUSES: JobStatus[] = [
  "pending",
  "running",
  "done",
  "failed",
  "cancelled",
];

/* ------------------------------------------------------------- reading ---- */

/** One job off the wire, or null.
 *
 *  Permissive in the same way as the feed: the payload crosses a version
 *  boundary, so a row missing the two fields it cannot be drawn without is
 *  dropped and the rest of the worklist is still drawn. Everything else falls
 *  back to a default rather than costing the row. */
export function parseJob(raw: unknown): Job | null {
  if (!raw || typeof raw !== "object") return null;
  const j = raw as Record<string, unknown>;
  if (typeof j.id !== "string" || !j.id) return null;
  if (typeof j.cwd !== "string" || !j.cwd) return null;
  return {
    id: j.id,
    cwd: j.cwd,
    prompt: typeof j.prompt === "string" ? j.prompt : "",
    model: str(j.model),
    effort: str(j.effort),
    dependsOn: str(j.dependsOn),
    // An unknown status reads as pending, which is the only status that
    // cannot do any harm: the host decides what runs, and a row it has not
    // started is a row the panel is merely showing.
    status: STATUSES.includes(j.status as JobStatus)
      ? (j.status as JobStatus)
      : "pending",
    sessionId: str(j.sessionId),
    createdAt: num(j.createdAt) ?? 0,
    startedAt: num(j.startedAt),
    endedAt: num(j.endedAt),
  };
}

export function parseJobs(raw: unknown): Job[] {
  const list = Array.isArray(raw)
    ? raw
    : raw && typeof raw === "object"
      ? (raw as { jobs?: unknown }).jobs
      : null;
  if (!Array.isArray(list)) return [];
  return list.map(parseJob).filter((j): j is Job => j !== null);
}

/** An update off the wire. An action naming something this build does not know
 *  is dropped; the worklist in the same payload is still the worklist. */
export function parseUpdate(raw: unknown): QueueUpdate {
  const jobs = parseJobs(
    raw && typeof raw === "object" ? (raw as { jobs?: unknown }).jobs : null
  );
  const actions: QueueAction[] = [];
  const list =
    raw && typeof raw === "object" ? (raw as { actions?: unknown }).actions : null;
  for (const item of Array.isArray(list) ? list : []) {
    if (!item || typeof item !== "object") continue;
    const a = item as Record<string, unknown>;
    if (a.action === "start") {
      const job = parseJob(a.job);
      if (job) actions.push({ action: "start", job });
    } else if (a.action === "finish" && typeof a.id === "string") {
      actions.push({ action: "finish", id: a.id });
    } else if (a.action === "fail" && typeof a.id === "string") {
      actions.push({
        action: "fail",
        id: a.id,
        why: a.why === "neverStarted" ? "neverStarted" : "vanished",
      });
    }
  }
  return { actions, jobs };
}

function str(v: unknown): string | null {
  return typeof v === "string" && v ? v : null;
}

function num(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

/* ------------------------------------------------------------- running ---- */

/** Jobs a `start` is in flight for, so a second event cannot double it. The
 *  host already guarantees it will not send one twice; this costs nothing and
 *  the failure it guards against is two sessions in one directory. */
const starting = new Set<string>();

/** Subscribes to the host's queue and reads the worklist it has.
 *
 *  Subscribed before the list is read, so a tick in between is not missed —
 *  and the read then defers to it: an event carries the whole worklist, which
 *  is newer than the one being asked for while it arrives. */
export async function startQueue(): Promise<() => void> {
  let told = false;
  const off = await subscribe<unknown>("queue", (payload) => {
    const update = parseUpdate(payload);
    told = true;
    queue.jobs = update.jobs;
    for (const action of update.actions) {
      if (action.action === "start") void run(action.job);
    }
  });
  try {
    const stored = parseJobs(await call<unknown>("queue_load"));
    if (!told) queue.jobs = stored;
  } catch {
    // An empty panel rather than a broken one; the next tick fills it in.
  }
  return off;
}

/** Opens a session for one job and tells the host which one it is.
 *
 *  The prompt travels as the session's own first prompt rather than being
 *  typed into it afterwards: `claude --bg -- <prompt>` is one call that either
 *  starts the work or fails saying why, where a paste into an attached
 *  terminal is a pty, a redraw to wait for, and a keystroke that can be
 *  dropped. `autocontinue.ts` pastes because its session already exists and
 *  there is no other way in; a job's session does not exist yet.
 *
 *  Nothing is attached to the prompt. The auto-continue protocol asks a
 *  session to pause between phases and wait for its handoff to be typed back,
 *  and nothing will do that for a queued job — a session left waiting for it
 *  reads as finished after the grace period, which would hand the next phase
 *  a half-done tree. A job is one prompt; the user who wants phases writes
 *  them as jobs. */
async function run(job: Job): Promise<void> {
  if (starting.has(job.id)) return;
  starting.add(job.id);
  try {
    const result = await startSession({
      cwd: job.cwd,
      prompt: job.prompt.trim() || null,
      model: job.model,
      effort: job.effort,
      name: null,
      remoteControl: false,
      remoteName: null,
    });
    delete failures[job.id];
    // The host has been holding a slot for this job since it planned the
    // start, and gives up on it after a minute without a session. This is
    // what ends that wait.
    await call<boolean>("queue_attach", { id: job.id, sessionId: result.id });
  } catch (e) {
    // Left alone otherwise: the host fails the job itself once its start
    // window is up, and it owns the bookkeeping. All the panel adds is the
    // reason, which only it saw.
    failures[job.id] = String(e);
  } finally {
    starting.delete(job.id);
  }
}

/* ------------------------------------------------------------- editing ---- */

export interface Draft {
  cwd: string;
  prompt: string;
  model: string;
  effort: string;
  /** The job this one waits for, or "" for none. */
  dependsOn: string;
}

/** Sends the worklist as it now stands and replaces it with what was stored.
 *
 *  Every edit goes through this: the host merges the panel's half of each row
 *  into its own, so the list that comes back can differ from the one sent — a
 *  job the panel deleted while it was running is still there, a job it thought
 *  was pending has a session. Drawing the answer rather than the question is
 *  what keeps the two from disagreeing. */
async function store(jobs: Job[]): Promise<void> {
  const stored = await call<unknown>("queue_save", { jobs: jobs.map(wire) });
  queue.jobs = parseJobs(stored);
}

/** A job as a plain object, field by field. The rows held here are reactive
 *  proxies with whatever a host from another build left on them; what crosses
 *  the wire is this build's idea of a job and nothing else. */
function wire(job: Job): Job {
  return {
    id: job.id,
    cwd: job.cwd,
    prompt: job.prompt,
    model: job.model,
    effort: job.effort,
    dependsOn: job.dependsOn,
    status: job.status,
    sessionId: job.sessionId,
    createdAt: job.createdAt,
    startedAt: job.startedAt,
    endedAt: job.endedAt,
  };
}

export function addJob(draft: Draft): Promise<void> {
  const job: Job = {
    id: newId(),
    cwd: draft.cwd.trim(),
    prompt: draft.prompt.trim(),
    model: draft.model.trim() || null,
    effort: draft.effort.trim() || null,
    dependsOn: draft.dependsOn || null,
    status: "pending",
    sessionId: null,
    createdAt: Date.now(),
    startedAt: null,
    endedAt: null,
  };
  return store([...queue.jobs, job]);
}

/** Rewrites one job's editable half. The host keeps the rest whatever is
 *  sent, so only what the user can type is passed on. */
export function editJob(id: string, draft: Draft): Promise<void> {
  return store(
    queue.jobs.map((job) =>
      job.id === id
        ? {
            ...job,
            cwd: draft.cwd.trim(),
            prompt: draft.prompt.trim(),
            model: draft.model.trim() || null,
            effort: draft.effort.trim() || null,
            dependsOn: draft.dependsOn || null,
          }
        : job
    )
  );
}

/** Drops a job from the list. A running one survives this on the host's side —
 *  it is holding a slot and being watched — which is why stopping one is
 *  `cancelJob` and not this. */
export function removeJob(id: string): Promise<void> {
  return store(queue.jobs.filter((job) => job.id !== id));
}

/** Empties the list.
 *
 *  Cancelled first, one job at a time, because the host keeps a running job
 *  whatever the panel sends — `queue::merge` adds it back — so a plain save of
 *  nothing would leave the running rows behind and silently do half the job.
 *  A cancel makes each row removable; the single save then takes them all.
 *  Errors from the cancels are not swallowed: nothing is removed if the queue
 *  could not first be stopped. */
export async function clearJobs(): Promise<void> {
  for (const job of queue.jobs.filter((j) => !isOver(j.status))) {
    await cancelJob(job.id);
  }
  for (const id of Object.keys(failures)) delete failures[id];
  await store([]);
}

/** Moves a job one place through the list. The order is the order the host
 *  starts them in, so this is the queue's only priority control. */
export function moveJob(id: string, by: -1 | 1): Promise<void> {
  return store(move(queue.jobs, id, by));
}

/** Pure, and exported for its test. A move off either end is no move. */
export function move(jobs: Job[], id: string, by: -1 | 1): Job[] {
  const at = jobs.findIndex((job) => job.id === id);
  if (at < 0) return jobs;
  const to = at + by;
  if (to < 0 || to >= jobs.length) return jobs;
  const out = [...jobs];
  const [job] = out.splice(at, 1);
  out.splice(to, 0, job);
  return out;
}

/** Stops a job. A pending one simply never runs; a running one is left to
 *  whatever it is doing — the queue stops watching it, and stopping the
 *  session itself is the table's business. */
export async function cancelJob(id: string): Promise<void> {
  await call<boolean>("queue_cancel", { id });
  // The host writes the file but publishes nothing for a cancel: the event is
  // for planned work, and this changed one row the panel already has.
  const job = queue.jobs.find((j) => j.id === id);
  if (job && !isOver(job.status)) {
    job.status = "cancelled";
    job.endedAt = Date.now();
  }
}

/** Whether making `id` wait for `dep` would close a loop.
 *
 *  The host tolerates one — a cycle is two jobs whose predecessors never
 *  finish, which is a stalled queue and not a wrong one — but a stalled queue
 *  the panel could have refused to build is not worth having. */
export function wouldCycle(jobs: Job[], id: string, dep: string): boolean {
  if (!dep) return false;
  if (dep === id) return true;
  const by = new Map(jobs.map((job) => [job.id, job]));
  const seen = new Set<string>([id]);
  let at: string | null = dep;
  while (at) {
    if (seen.has(at)) return true;
    seen.add(at);
    at = by.get(at)?.dependsOn ?? null;
  }
  return false;
}

/** The jobs one job may be made to wait for: anything but itself and anything
 *  that would close a loop. */
export function candidates(jobs: Job[], id: string): Job[] {
  return jobs.filter((job) => job.id !== id && !wouldCycle(jobs, id, job.id));
}

/** A job id. `randomUUID` where there is one — a webview has it — and the
 *  clock plus a little noise where there is not, which is enough for a key in
 *  a list a person is typing into. */
function newId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  if (uuid) return uuid;
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}
