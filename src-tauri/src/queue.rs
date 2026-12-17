//! A line of work, and the one decision that makes it safe.
//!
//! The panel can already start a session and type a prompt into it. What it
//! could not do is say "when this one is finished, start the next" — so a long
//! job laid out as four phases needed a person sitting in front of it, four
//! times, to press go.
//!
//! The queue is deliberately not a graph. A job has at most one predecessor,
//! and that is the whole dependency model: `dependsOn` is a job id or nothing.
//! Everything a DAG would buy costs a scheduler nobody can reason about, and
//! the risk here is not expressiveness.
//!
//! The risk is **deciding that a job is finished when it is not**. Starting
//! the next phase on top of a half-written tree is the failure this module
//! exists to avoid, and it is worse than stalling: a stalled queue is one
//! click away from moving again, a queue that ran phase three over phase
//! two's unfinished edits is a mess somebody has to unpick. So the whole
//! decision lives in one pure function, [`next`], every rule in it is tested,
//! and every rule is written so that **doubt means not starting**:
//!
//! * A job is over when its session says so — `handoff_done`, the
//!   auto-continue protocol's own report — or when the session has been idle,
//!   with no question pending, for [`Limits::grace_ms`]. Nothing else counts.
//!   An unknown state, a session mid-tool-call, a session that has only just
//!   gone quiet: all of them mean carry on waiting.
//! * A session that wants a person — a permission prompt, a question put
//!   either through a tool or in plain prose, a session put to sleep — stops
//!   the queue dead. Not just its own job: no
//!   further job is started while anything in the line is waiting on the
//!   user, because the thing they are about to be asked may well be "is this
//!   right?".
//! * A failed, cancelled or missing predecessor leaves its dependents
//!   `pending` for ever rather than running them anyway. A queue that stops
//!   is a queue somebody reads.
//! * Two jobs never run in the same working directory, whatever the
//!   concurrency limit says. Two sessions editing one tree is the same
//!   accident by another route.
//!
//! [`next`] computes; it never writes. It takes the jobs, the current scan
//! and the clock, and returns the [`Action`]s the runner should carry out —
//! which the runner hands back to [`apply`] once it has. The split is what
//! lets the hard part be a table of inputs and expected outputs.
//!
//! [`Runner`] is the host's half of carrying that out: it holds the worklist
//! and the limits, and [`Runner::tick`] is called once per scan from the same
//! place [`crate::notify`] and [`crate::feed`] are called from. It plans,
//! records the plan, writes the file, and hands the panel the actions to
//! perform. The panel performs them; it decides nothing.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{Session, SessionState};

const FILE: &str = "queue.json";

/// How long a session must sit idle, with nothing pending, before the job it
/// is running counts as finished. The same eight seconds `autocontinue.ts`
/// waits, and for the same reason: a session between two tool calls is idle
/// for a moment, and a phase boundary is not a moment.
pub const GRACE_MS: i64 = 8_000;

/// How long a claimed job may go without a session before it is given up on.
/// A job is marked running the instant the runner takes it, so that no second
/// tick can take it again; if opening the session then fails — a directory
/// that has gone, a `claude` that will not start — nothing would ever clear
/// that slot. It covers the same gap once the session id is known: a session
/// the scan has not listed yet is not a session that has vanished.
pub const START_MS: i64 = 60_000;

/// Jobs running at once, by default. Two: enough that a queue of independent
/// work is not pointlessly serial, few enough that the machine running them
/// stays usable.
pub const DEFAULT_CONCURRENCY: usize = 2;

/// And the ceiling the stored preferences are clamped to, on both sides of
/// the wire. Each job is a Claude session with a pty behind it.
pub const CONCURRENCY_MAX: usize = 8;

/// How many finished jobs are kept. The queue is a worklist, not a history —
/// [`crate::feed`] is the history — but the last few runs are worth seeing,
/// and an unbounded file would be the one thing here that grows for ever.
pub const KEEP_DONE: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Waiting its turn, or waiting for what it depends on.
    #[default]
    Pending,
    /// Taken by the runner. `session_id` is absent for the moment between
    /// being taken and the session existing.
    Running,
    Done,
    /// Its session went away before it said it was finished.
    Failed,
    /// The user stopped it. Kept in the list rather than deleted, because its
    /// dependents are about to stall and the row is the explanation.
    Cancelled,
}

impl Status {
    /// Whether the job is over, however it ended. Terminal jobs hold no slot
    /// and are what [`prune`] trims.
    pub fn is_over(self) -> bool {
        matches!(self, Status::Done | Status::Failed | Status::Cancelled)
    }
}

/// One piece of work: a directory, a prompt, and at most one job it waits for.
///
/// Read permissively, like everything else that comes off disk: a file
/// written by a newer build, or one missing a field this build expects, costs
/// that field and not the queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub cwd: String,
    pub prompt: String,
    /// Absent means "whatever the CLI defaults to", not a particular model.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The id of the one job this waits for. The dependency is satisfied only
    /// by that job reaching [`Status::Done`]; an id that names nothing is
    /// never satisfied.
    pub depends_on: Option<String>,
    pub status: Status,
    /// How the runner addresses the session it opened. Matched against both
    /// halves of a row's identity — the session id and the background job id
    /// — because the two are not interchangeable and the runner may hold
    /// either: a session's id changes when its transcript is cleared, and the
    /// job id is what `claude attach` takes.
    pub session_id: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            id: String::new(),
            cwd: String::new(),
            prompt: String::new(),
            model: None,
            effort: None,
            depends_on: None,
            status: Status::Pending,
            session_id: None,
            created_at: 0,
            started_at: None,
            ended_at: None,
        }
    }
}

/// The limits [`next`] plans within. Separate from the jobs so that a test
/// states them and the panel's preferences can change them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub concurrency: usize,
    pub grace_ms: i64,
    pub start_ms: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            concurrency: DEFAULT_CONCURRENCY,
            grace_ms: GRACE_MS,
            start_ms: START_MS,
        }
    }
}

impl Limits {
    /// Reads the `queue` block out of the stored preferences, the way
    /// [`crate::notify::Prefs::parse`] reads its own: a missing or retyped
    /// field falls back to the default for that field alone.
    ///
    /// Only the concurrency limit is the user's. The two timings are not
    /// settings: they are the "is it finished" decision, and that is not
    /// something to let anyone tune their way into getting wrong.
    pub fn parse(json: &str) -> Self {
        let mut limits = Self::default();
        let Ok(root) = serde_json::from_str::<serde_json::Value>(json) else {
            return limits;
        };
        let Some(queue) = root.get("queue") else {
            return limits;
        };
        if let Some(n) = queue.get("concurrency").and_then(|v| v.as_f64()) {
            if n.is_finite() && n >= 1.0 {
                limits.concurrency = (n.round() as usize).min(CONCURRENCY_MAX);
            }
        }
        limits
    }
}

/// Why a job was given up on. Carried so the row can say which it was: a
/// session that died mid-phase and a session that never opened call for
/// different things from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// It had a session and the session is no longer in the scan.
    Vanished,
    /// It was taken but no session ever appeared.
    NeverStarted,
}

/// What the runner should do about one job. Produced by [`next`], carried out
/// by the frontend, and handed back to [`apply`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    /// Open a session in the job's directory and type its prompt. The whole
    /// job travels, so the runner needs no second lookup for the model and
    /// effort it has to pass on.
    Start {
        job: Job,
    },
    Finish {
        id: String,
    },
    Fail {
        id: String,
        why: Why,
    },
}

/// Everything to do about this scan, transitions first.
///
/// Order matters and is part of the contract: a job that ends in this tick
/// appears before any job that starts in it, so a runner that applies the
/// list in order never holds more than the concurrency limit. The freed slot
/// is counted here either way — a finish and the start that uses its slot can
/// be in the same tick.
///
/// What is deliberately *not* in the same tick is a dependent: a job whose
/// predecessor finishes here waits for the next scan, so that a `Done` is
/// written and read back before anything is built on it.
pub fn next(jobs: &[Job], sessions: &[Session], limits: &Limits, now: i64) -> Vec<Action> {
    let mut actions = Vec::new();
    // Jobs leaving `Running` in this tick: they no longer hold a slot, but
    // their status in the list still says they do.
    let mut ending: HashSet<&str> = HashSet::new();
    // Anything at all in the line is waiting on the user.
    let mut waiting_on_user = false;

    for job in jobs.iter().filter(|j| j.status == Status::Running) {
        let Some(key) = job.session_id.as_deref() else {
            // Taken, but no session yet. Give the runner `start_ms` to
            // produce one; a slot that is never freed is the one way this
            // module can stall for good.
            if now.saturating_sub(job.started_at.unwrap_or(now)) >= limits.start_ms {
                actions.push(Action::Fail {
                    id: job.id.clone(),
                    why: Why::NeverStarted,
                });
                ending.insert(&job.id);
            }
            continue;
        };
        let Some(session) = find(sessions, key) else {
            // Attached, but the scan has not reached it yet. A session is
            // written to disk before it is listed, and the runner attaches
            // the moment `start_session` returns, so the first tick after a
            // start routinely looks straight past a session that is alive
            // and working. The same `start_ms` the claim gets covers this
            // gap: before it is up, a missing session is one nobody has
            // looked for yet, not one that is gone.
            if now.saturating_sub(job.started_at.unwrap_or(now)) < limits.start_ms {
                continue;
            }
            actions.push(Action::Fail {
                id: job.id.clone(),
                why: Why::Vanished,
            });
            ending.insert(&job.id);
            continue;
        };
        // The session's own report outranks everything else, including a
        // question still showing on the row: it said the job is over.
        if session.handoff_done {
            actions.push(Action::Finish { id: job.id.clone() });
            ending.insert(&job.id);
            continue;
        }
        if blocked(session) {
            waiting_on_user = true;
            continue;
        }
        if settled(session, job.started_at, now, limits.grace_ms) {
            actions.push(Action::Finish { id: job.id.clone() });
            ending.insert(&job.id);
        }
        // Anything else — working, idle but not yet settled, a state the
        // registry would not name — is a job still running. No action.
    }

    if waiting_on_user {
        return actions;
    }

    let staying = |job: &&Job| job.status == Status::Running && !ending.contains(job.id.as_str());
    let mut live = jobs.iter().filter(staying).count();
    // Directories already spoken for by a job that is running and staying
    // running. A slot is not the only resource a job occupies.
    let mut busy: HashSet<&str> = jobs
        .iter()
        .filter(staying)
        .map(|j| j.cwd.as_str())
        .collect();

    for job in jobs.iter().filter(|j| j.status == Status::Pending) {
        if live >= limits.concurrency {
            break;
        }
        if !ready(job, jobs) {
            continue;
        }
        // `insert` is false when the directory is already taken — by a
        // running job, or by one started earlier in this same loop.
        if !busy.insert(job.cwd.as_str()) {
            continue;
        }
        actions.push(Action::Start { job: job.clone() });
        live += 1;
    }

    actions
}

/// The row the runner's key names, by either half of its identity.
fn find<'a>(sessions: &'a [Session], key: &str) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.session_id == key || s.job_id.as_deref() == Some(key))
}

/// Whether this session wants a person. A sleeping session counts: it was
/// stopped on purpose, so something other than the queue is in charge of it,
/// and the queue has no business concluding anything about the job inside it.
///
/// A question asked in prose counts too, and it is the one a tool-shaped
/// check misses: no tool was called, the registry says idle, and eight
/// seconds later the job would be called finished with the session still
/// holding its question out. That is the half-done tree this module exists
/// to not build on.
fn blocked(session: &Session) -> bool {
    session.pending_question.is_some()
        || session.asked_question
        || matches!(
            session.state,
            SessionState::Permission | SessionState::NeedsYou | SessionState::Asleep
        )
}

/// Whether this session has stopped of its own accord and stayed stopped.
///
/// The timestamp is the row's own last activity, falling back to when the
/// state was adopted: a session whose record says neither is one nothing can
/// be concluded about, and it is left running rather than called finished.
///
/// `started_at` is when the job was handed to the runner, and nothing older
/// than that counts. A session that has just been opened reads idle until it
/// has its prompt and has begun — on a cold start, for longer than the grace
/// period — and the row then says "quiet since before this job existed",
/// which is not the same sentence as "finished this job". Taking it for one
/// would mark a job done seconds after starting it and run its dependent over
/// a tree the first job had not touched yet. So the session has to have shown
/// something of its own since the job was taken, and a job whose session
/// never does is left running for the user to cancel: the stall this module
/// prefers to the mess.
fn settled(session: &Session, started_at: Option<i64>, now: i64, grace: i64) -> bool {
    if session.state != SessionState::Idle || session.pending_question.is_some() {
        return false;
    }
    let since = session
        .last_activity_at
        .or(session.state_since)
        .or(session.updated_at)
        .unwrap_or(0);
    if since <= 0 {
        return false;
    }
    if started_at.is_some_and(|started| since < started) {
        return false;
    }
    now.saturating_sub(since) >= grace
}

/// Whether a pending job's predecessor has finished. No predecessor is ready;
/// a predecessor that failed, was cancelled, is still running, or is not in
/// the list at all is not, and never becomes so on its own.
fn ready(job: &Job, jobs: &[Job]) -> bool {
    let Some(dep) = job.depends_on.as_deref() else {
        return true;
    };
    jobs.iter().any(|j| j.id == dep && j.status == Status::Done)
}

/// Folds one action back into the list. `false` when it names a job that is
/// not there, or one that has already moved on — the runner is asynchronous,
/// and an action applied twice must not restart a finished job.
pub fn apply(jobs: &mut [Job], action: &Action, now: i64) -> bool {
    match action {
        Action::Start { job } => {
            let Some(target) = jobs.iter_mut().find(|j| j.id == job.id) else {
                return false;
            };
            if target.status != Status::Pending {
                return false;
            }
            target.status = Status::Running;
            target.started_at = Some(now);
            true
        }
        Action::Finish { id } => end(jobs, id, Status::Done, now),
        Action::Fail { id, .. } => end(jobs, id, Status::Failed, now),
    }
}

fn end(jobs: &mut [Job], id: &str, status: Status, now: i64) -> bool {
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        return false;
    };
    if job.status != Status::Running {
        return false;
    }
    job.status = status;
    job.ended_at = Some(now);
    true
}

/// Records the session the runner opened for a job it has already taken.
/// Separate from [`apply`] because the id does not exist yet when the job is
/// claimed, and the gap between the two is what [`START_MS`] covers.
pub fn attach(jobs: &mut [Job], id: &str, session_id: &str) -> bool {
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        return false;
    };
    if job.status != Status::Running {
        return false;
    }
    job.session_id = Some(session_id.to_string());
    true
}

/// Stops a job at the user's request. A pending job simply never runs; a
/// running one is left to whatever it is doing — the queue stops watching it,
/// and stopping the session itself is the Manage controls' business.
pub fn cancel(jobs: &mut [Job], id: &str, now: i64) -> bool {
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        return false;
    };
    if job.status.is_over() {
        return false;
    }
    job.status = Status::Cancelled;
    job.ended_at = Some(now);
    true
}

/// Drops the oldest finished jobs once there are more than [`KEEP_DONE`] of
/// them. Nothing unfinished is ever trimmed, however long the list gets:
/// losing a pending job silently is losing work the user asked for.
pub fn prune(jobs: &mut Vec<Job>) {
    let over = jobs.iter().filter(|j| j.status.is_over()).count();
    if over <= KEEP_DONE {
        return;
    }
    let mut drop = over - KEEP_DONE;
    jobs.retain(|job| {
        if drop > 0 && job.status.is_over() {
            drop -= 1;
            return false;
        }
        true
    });
}

/// The stored queue. A struct rather than a bare array so that a later field
/// — a paused flag, a default model — does not change the file's shape.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Queue {
    pub jobs: Vec<Job>,
}

pub fn path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|dir| dir.join(FILE))
}

/// An empty queue when there is nothing stored, and when what is stored
/// cannot be read: a corrupt worklist is not worth refusing to start over,
/// and the alternative is a panel that will not open.
pub fn load() -> Queue {
    let Some(path) = path() else {
        return Queue::default();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return Queue::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Written through a temporary file in the same directory, like
/// [`crate::prefs::save`]: a crash mid-write leaves the previous worklist
/// rather than a truncated one.
pub fn save(queue: &Queue) -> Result<(), String> {
    let target = path().ok_or_else(|| "no state directory".to_string())?;
    let text = serde_json::to_string_pretty(queue).map_err(|e| e.to_string())?;
    let temp = target.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, &target).map_err(|e| e.to_string())
}

/// Folds the panel's list into the stored one.
///
/// The panel sends the whole worklist when the user adds, edits or reorders a
/// job, and between that list being read and being sent a scan may well have
/// started or finished something in it. So the two sides own different halves
/// of a row and neither can overwrite the other's: the panel owns what the
/// user typed — the directory, the prompt, the model, what it waits for, and
/// the order — and the host owns what running it did.
///
/// A row the panel has dropped is dropped, which is how a job is deleted,
/// *unless* it is still running: the host is watching that session, and losing
/// the row would leave its slot held by nothing. Stopping a running job is
/// [`cancel`]'s business, not a deletion's.
pub fn merge(stored: &[Job], incoming: Vec<Job>) -> Vec<Job> {
    let sent: HashSet<String> = incoming.iter().map(|j| j.id.clone()).collect();
    let mut out: Vec<Job> = incoming
        .into_iter()
        .map(|job| match stored.iter().find(|s| s.id == job.id) {
            // A row that already exists keeps everything the host wrote on it;
            // a panel cannot hand back a status at all.
            Some(old) => Job {
                status: old.status,
                session_id: old.session_id.clone(),
                created_at: old.created_at,
                started_at: old.started_at,
                ended_at: old.ended_at,
                ..job
            },
            // And a new one arrives pending, whatever it claims to be.
            None => Job {
                status: Status::Pending,
                session_id: None,
                started_at: None,
                ended_at: None,
                ..job
            },
        })
        .collect();
    out.extend(
        stored
            .iter()
            .filter(|job| job.status == Status::Running && !sent.contains(&job.id))
            .cloned(),
    );
    out
}

/// What a tick produced, as the panel is told about it: the actions to carry
/// out, and the worklist they have already been recorded in.
///
/// The list travels with the actions rather than being fetched after them, so
/// that the rows the user is looking at and the work the panel is about to do
/// come from one scan and cannot disagree.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub actions: Vec<Action>,
    pub jobs: Vec<Job>,
}

/// The host's side of the queue: the worklist, and the one limit the user sets.
///
/// Held by the broadcast path, like [`crate::notify::Sink`], and for the same
/// reason — that is where the scan and the `AppHandle` to publish through both
/// are. The limits are read from the preferences once at startup and again
/// when the panel saves them, rather than off the disk every scan.
#[derive(Debug, Default)]
pub struct Runner {
    queue: Queue,
    limits: Limits,
}

impl Runner {
    /// The worklist as it was left, with the stored limits. A queue survives a
    /// restart of the panel: jobs that were pending still are, and a job left
    /// `Running` by a panel that went away has no session in the next scan and
    /// is failed by [`next`] on the first tick.
    pub fn from_stored() -> Self {
        let mut runner = Self {
            queue: load(),
            ..Self::default()
        };
        if let Some(json) = crate::prefs::load() {
            runner.load_prefs(&json);
        }
        runner
    }

    pub fn load_prefs(&mut self, json: &str) {
        self.limits = Limits::parse(json);
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    /// One scan's worth of work: plan, record, store, report.
    ///
    /// Only the actions that actually moved a job are returned. [`apply`]
    /// refuses one that names a job which has already moved on, and an action
    /// the panel is told about but the list does not reflect is the one shape
    /// of bug this module cannot afford — a `Start` the panel performs twice.
    pub fn tick(&mut self, sessions: &[Session], now: i64) -> Vec<Action> {
        let planned = next(&self.queue.jobs, sessions, &self.limits, now);
        if planned.is_empty() {
            return planned;
        }
        let taken: Vec<Action> = planned
            .into_iter()
            .filter(|action| apply(&mut self.queue.jobs, action, now))
            .collect();
        if !taken.is_empty() {
            self.flush();
        }
        taken
    }

    /// Replaces the worklist with the panel's, by the rules in [`merge`].
    pub fn store(&mut self, jobs: Vec<Job>) -> Result<(), String> {
        self.queue.jobs = merge(&self.queue.jobs, jobs);
        prune(&mut self.queue.jobs);
        self.persist()
    }

    /// Stops a job at the user's request. `false` when there is no such job, or
    /// it had already ended.
    pub fn cancel(&mut self, id: &str, now: i64) -> bool {
        let done = cancel(&mut self.queue.jobs, id, now);
        if done {
            self.flush();
        }
        done
    }

    /// Records the session the panel opened for a job the host handed it.
    pub fn attach(&mut self, id: &str, session_id: &str) -> bool {
        let done = attach(&mut self.queue.jobs, id, session_id);
        if done {
            self.flush();
        }
        done
    }

    /// Writes the worklist out, dropping the error. A queue that cannot be
    /// stored still runs for as long as the panel is open; refusing to start
    /// the next job because the file is locked would be the worse failure.
    fn flush(&mut self) {
        prune(&mut self.queue.jobs);
        let _ = self.persist();
    }

    /// The one place the file is written from, and the one place the tests
    /// stand aside: what they are about is the bookkeeping, and a test run has
    /// no business rewriting the state directory of the panel on the machine.
    fn persist(&self) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        save(&self.queue)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Ownership, Source};

    const T0: i64 = 1_000_000;

    fn job(id: &str, status: Status) -> Job {
        Job {
            id: id.into(),
            cwd: format!("C:\\repo\\{id}"),
            prompt: format!("do {id}"),
            status,
            created_at: T0,
            ..Job::default()
        }
    }

    /// How long before the clock a running job was taken. Far enough back
    /// that a session which has since gone quiet went quiet *after* its job
    /// started, which is the ordinary case and the only one `settled` counts.
    const TAKEN_AGO: i64 = GRACE_MS * 4;

    /// A running job with a session behind it, as the runner would have left
    /// it: taken, attached, and started a while ago.
    fn running(id: &str, session: &str) -> Job {
        Job {
            session_id: Some(session.into()),
            started_at: Some(T0 - TAKEN_AGO),
            ..job(id, Status::Running)
        }
    }

    fn after(id: &str, dep: &str) -> Job {
        Job {
            depends_on: Some(dep.into()),
            ..job(id, Status::Pending)
        }
    }

    fn session(id: &str, state: SessionState) -> Session {
        Session {
            session_id: id.into(),
            pid: 100,
            proc_start: None,
            name: id.into(),
            cwd: "C:\\repo".into(),
            repo: None,
            branch: None,
            git: None,
            version: None,
            state,
            raw_status: None,
            state_since: None,
            ownership: Ownership::Attached,
            source: Source::FleetView,
            kind: None,
            job_id: None,
            remote: false,
            context: None,
            model: None,
            effort: None,
            usage: None,
            doing: None,
            last_user_message: None,
            pending_question: None,
            asked_question: false,
            handoff: None,
            handoff_done: false,
            started_at: None,
            updated_at: None,
            last_activity_at: None,
        }
    }

    /// A session that stopped `ago` milliseconds before the clock the test
    /// plans at.
    fn quiet(id: &str, ago: i64) -> Session {
        Session {
            last_activity_at: Some(T0 - ago),
            ..session(id, SessionState::Idle)
        }
    }

    /// The ids in a worklist, in order.
    fn ids(jobs: &[Job]) -> Vec<&str> {
        jobs.iter().map(|j| j.id.as_str()).collect()
    }

    /// The ids [`next`] wants started, in order.
    fn starts(actions: &[Action]) -> Vec<&str> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Start { job } => Some(job.id.as_str()),
                _ => None,
            })
            .collect()
    }

    fn plan(jobs: &[Job], sessions: &[Session]) -> Vec<Action> {
        next(jobs, sessions, &Limits::default(), T0)
    }

    // --- starting ---------------------------------------------------------

    #[test]
    fn the_first_pending_job_is_started() {
        let jobs = vec![job("a", Status::Pending), job("b", Status::Pending)];
        // Two slots, two independent jobs, nothing in the way.
        assert_eq!(starts(&plan(&jobs, &[])), ["a", "b"]);
    }

    #[test]
    fn the_concurrency_limit_is_the_number_started() {
        let jobs: Vec<Job> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| job(id, Status::Pending))
            .collect();
        let limits = Limits {
            concurrency: 1,
            ..Limits::default()
        };
        assert_eq!(starts(&next(&jobs, &[], &limits, T0)), ["a"]);
    }

    #[test]
    fn a_running_job_takes_one_of_the_slots() {
        let jobs = vec![
            running("a", "s1"),
            job("b", Status::Pending),
            job("c", Status::Pending),
        ];
        // One slot left of the default two, so only `b`.
        assert_eq!(
            starts(&plan(&jobs, &[session("s1", SessionState::Working)])),
            ["b"]
        );
    }

    #[test]
    fn a_job_is_never_started_twice() {
        let mut jobs = vec![job("a", Status::Pending)];
        let first = plan(&jobs, &[]);
        assert_eq!(starts(&first), ["a"]);
        for action in &first {
            assert!(apply(&mut jobs, action, T0));
        }
        // The same plan again, with the job now taken: nothing to start, and
        // replaying the action changes nothing either.
        assert!(starts(&plan(&jobs, &[])).is_empty());
        assert!(!apply(&mut jobs, &first[0], T0 + 1));
        assert_eq!(jobs[0].started_at, Some(T0));
    }

    #[test]
    fn two_jobs_never_run_in_one_directory() {
        let same = |id: &str| Job {
            cwd: "C:\\repo\\one".into(),
            ..job(id, Status::Pending)
        };
        let jobs = vec![same("a"), same("b")];
        // Two free slots, but one tree.
        assert_eq!(starts(&plan(&jobs, &[])), ["a"]);
    }

    #[test]
    fn a_pending_job_waits_for_the_directory_a_running_one_holds() {
        let jobs = vec![
            Job {
                cwd: "C:\\repo\\one".into(),
                ..running("a", "s1")
            },
            Job {
                cwd: "C:\\repo\\one".into(),
                ..job("b", Status::Pending)
            },
        ];
        assert!(starts(&plan(&jobs, &[session("s1", SessionState::Working)])).is_empty());
    }

    // --- dependencies -----------------------------------------------------

    #[test]
    fn a_dependent_waits_for_its_predecessor() {
        let jobs = vec![job("a", Status::Pending), after("b", "a")];
        assert_eq!(starts(&plan(&jobs, &[])), ["a"]);
    }

    #[test]
    fn a_dependent_runs_once_its_predecessor_is_done() {
        let jobs = vec![job("a", Status::Done), after("b", "a")];
        assert_eq!(starts(&plan(&jobs, &[])), ["b"]);
    }

    #[test]
    fn a_dependent_does_not_start_in_the_tick_its_predecessor_finishes() {
        let mut jobs = vec![running("a", "s1"), after("b", "a")];
        let actions = plan(&jobs, &[quiet("s1", GRACE_MS)]);
        assert_eq!(actions, [Action::Finish { id: "a".into() }]);
        // The next scan, with the finish written, is when `b` goes.
        for action in &actions {
            apply(&mut jobs, action, T0);
        }
        assert_eq!(starts(&plan(&jobs, &[])), ["b"]);
    }

    #[test]
    fn a_failed_predecessor_leaves_its_dependents_pending() {
        for status in [Status::Failed, Status::Cancelled] {
            let jobs = vec![job("a", status), after("b", "a"), after("c", "b")];
            assert!(
                starts(&plan(&jobs, &[])).is_empty(),
                "{status:?} must not release its dependents"
            );
        }
    }

    #[test]
    fn a_predecessor_that_does_not_exist_is_never_satisfied() {
        let jobs = vec![after("b", "gone"), after("c", "c")];
        assert!(starts(&plan(&jobs, &[])).is_empty());
    }

    // --- finishing --------------------------------------------------------

    #[test]
    fn the_session_s_own_report_finishes_the_job() {
        let jobs = vec![running("a", "s1")];
        let done = Session {
            handoff_done: true,
            ..session("s1", SessionState::Working)
        };
        assert_eq!(plan(&jobs, &[done]), [Action::Finish { id: "a".into() }]);
    }

    #[test]
    fn an_idle_session_has_to_stay_idle() {
        let jobs = vec![running("a", "s1")];
        assert!(plan(&jobs, &[quiet("s1", GRACE_MS - 1)]).is_empty());
        assert_eq!(
            plan(&jobs, &[quiet("s1", GRACE_MS)]),
            [Action::Finish { id: "a".into() }]
        );
    }

    #[test]
    fn a_session_quiet_since_before_its_job_started_is_left_running() {
        // The ordinary cold start: the job has just been taken, the session
        // has been opened, and the row still reads idle from before any of it
        // — for longer than the grace period, on a slow machine. Nothing in
        // it has happened since the job began, so nothing in it is evidence
        // the job is over.
        let jobs = vec![running("a", "s1")];
        let stale = quiet("s1", TAKEN_AGO + 1);
        assert!(plan(&jobs, &[stale]).is_empty());
        // One beat of its own after the job started, settled since: finished.
        let own = quiet("s1", TAKEN_AGO - GRACE_MS);
        assert_eq!(plan(&jobs, &[own]), [Action::Finish { id: "a".into() }]);
    }

    #[test]
    fn a_job_with_no_start_time_still_finishes_on_the_grace_period() {
        // A worklist written by a build that did not record one, or a row
        // hand-edited: the rule above has nothing to compare against and the
        // grace period is the whole of the decision, as it was before.
        let jobs = vec![Job {
            started_at: None,
            ..running("a", "s1")
        }];
        assert_eq!(
            plan(&jobs, &[quiet("s1", GRACE_MS)]),
            [Action::Finish { id: "a".into() }]
        );
    }

    #[test]
    fn a_session_that_says_nothing_about_when_it_stopped_is_left_running() {
        let jobs = vec![running("a", "s1")];
        // Idle, long enough in principle, but with no timestamp to measure.
        assert!(plan(&jobs, &[session("s1", SessionState::Idle)]).is_empty());
    }

    #[test]
    fn a_state_the_registry_would_not_name_is_not_a_finish() {
        let jobs = vec![running("a", "s1")];
        for state in [SessionState::Working, SessionState::Unknown] {
            let mut row = session("s1", state);
            row.last_activity_at = Some(T0 - GRACE_MS * 10);
            assert!(plan(&jobs, &[row]).is_empty(), "{state:?}");
        }
    }

    #[test]
    fn an_idle_session_with_a_question_pending_is_not_finished() {
        let jobs = vec![running("a", "s1")];
        let asking = Session {
            pending_question: Some("overwrite?".into()),
            ..quiet("s1", GRACE_MS * 10)
        };
        assert!(plan(&jobs, &[asking]).is_empty());
    }

    #[test]
    fn an_idle_session_that_asked_in_prose_is_not_finished_either() {
        // No tool, so no pending question and nothing stalled: idle for ten
        // times the grace and still waiting to be answered.
        let jobs = vec![running("a", "s1")];
        let asking = Session {
            asked_question: true,
            ..quiet("s1", GRACE_MS * 10)
        };
        assert!(plan(&jobs, &[asking]).is_empty());
    }

    #[test]
    fn a_question_asked_in_prose_stops_the_rest_of_the_queue_too() {
        let jobs = vec![running("a", "s1"), job("b", Status::Pending)];
        let asking = Session {
            asked_question: true,
            ..quiet("s1", GRACE_MS * 10)
        };
        assert!(plan(&jobs, &[asking]).is_empty());
    }

    #[test]
    fn a_job_is_found_by_its_background_job_id_too() {
        let jobs = vec![running("a", "bg-7")];
        let row = Session {
            job_id: Some("bg-7".into()),
            ..quiet("s1", GRACE_MS)
        };
        assert_eq!(plan(&jobs, &[row]), [Action::Finish { id: "a".into() }]);
    }

    // --- stopping for a person --------------------------------------------

    #[test]
    fn a_session_waiting_on_the_user_stops_the_whole_queue() {
        let jobs = vec![running("a", "s1"), job("b", Status::Pending)];
        for state in [
            SessionState::Permission,
            SessionState::NeedsYou,
            SessionState::Asleep,
        ] {
            let actions = plan(&jobs, &[session("s1", state)]);
            assert!(actions.is_empty(), "{state:?} produced {actions:?}");
        }
        let asking = Session {
            pending_question: Some("which branch?".into()),
            ..session("s1", SessionState::Working)
        };
        assert!(plan(&jobs, &[asking]).is_empty());
    }

    #[test]
    fn one_blocked_job_holds_back_a_job_in_another_directory() {
        let jobs = vec![
            running("a", "s1"),
            running("b", "s2"),
            job("c", Status::Pending),
        ];
        let limits = Limits {
            concurrency: 3,
            ..Limits::default()
        };
        let rows = [
            session("s1", SessionState::Permission),
            quiet("s2", GRACE_MS),
        ];
        // `b` is genuinely finished and says so; `c` still waits, because
        // `a` is about to ask the user something.
        assert_eq!(
            next(&jobs, &rows, &limits, T0),
            [Action::Finish { id: "b".into() }]
        );
    }

    // --- giving up --------------------------------------------------------

    #[test]
    fn a_session_that_vanished_fails_its_job() {
        let jobs = vec![Job {
            started_at: Some(T0 - START_MS),
            ..running("a", "s1")
        }];
        assert_eq!(
            plan(&jobs, &[]),
            [Action::Fail {
                id: "a".into(),
                why: Why::Vanished,
            }]
        );
    }

    #[test]
    fn a_session_the_scan_has_not_listed_yet_is_not_a_vanished_one() {
        // Attached a moment ago and not in the list: the scan that would
        // show it has not run yet. Failing here is what marked a session
        // that was alive and working as gone, one tick after it started.
        let jobs = vec![Job {
            started_at: Some(T0 - 1),
            ..running("a", "s1")
        }];
        assert!(plan(&jobs, &[]).is_empty());
    }

    #[test]
    fn a_job_that_never_got_a_session_is_given_up_on_eventually() {
        let claimed = vec![Job {
            started_at: Some(T0),
            ..job("a", Status::Running)
        }];
        // Still within the grace: the runner may simply be slow.
        assert!(next(&claimed, &[], &Limits::default(), T0 + START_MS - 1).is_empty());
        assert_eq!(
            next(&claimed, &[], &Limits::default(), T0 + START_MS),
            [Action::Fail {
                id: "a".into(),
                why: Why::NeverStarted,
            }]
        );
    }

    #[test]
    fn a_finish_frees_its_slot_in_the_same_tick() {
        let jobs = vec![
            running("a", "s1"),
            running("b", "s2"),
            job("c", Status::Pending),
        ];
        let actions = plan(
            &jobs,
            &[quiet("s1", GRACE_MS), session("s2", SessionState::Working)],
        );
        assert_eq!(
            actions.first(),
            Some(&Action::Finish { id: "a".into() }),
            "transitions come before starts"
        );
        assert_eq!(starts(&actions), ["c"]);
    }

    // --- applying ---------------------------------------------------------

    #[test]
    fn applying_records_when_each_job_moved() {
        let mut jobs = vec![job("a", Status::Pending), job("b", Status::Pending)];
        let start = Action::Start {
            job: jobs[0].clone(),
        };
        assert!(apply(&mut jobs, &start, T0));
        assert_eq!(jobs[0].status, Status::Running);
        assert_eq!(jobs[0].started_at, Some(T0));
        assert_eq!(jobs[0].session_id, None, "the session does not exist yet");

        assert!(attach(&mut jobs, "a", "s1"));
        assert_eq!(jobs[0].session_id.as_deref(), Some("s1"));

        assert!(apply(&mut jobs, &Action::Finish { id: "a".into() }, T0 + 5));
        assert_eq!(jobs[0].status, Status::Done);
        assert_eq!(jobs[0].ended_at, Some(T0 + 5));

        // A job that never ran cannot be finished, and one that is over
        // cannot be finished again.
        assert!(!apply(&mut jobs, &Action::Finish { id: "b".into() }, T0));
        assert!(!apply(
            &mut jobs,
            &Action::Finish { id: "a".into() },
            T0 + 9
        ));
        assert_eq!(jobs[0].ended_at, Some(T0 + 5));
    }

    #[test]
    fn an_action_for_a_job_that_is_gone_is_ignored() {
        let mut jobs = vec![job("a", Status::Pending)];
        assert!(!apply(
            &mut jobs,
            &Action::Finish { id: "ghost".into() },
            T0
        ));
        assert!(!attach(&mut jobs, "ghost", "s1"));
        assert!(!cancel(&mut jobs, "ghost", T0));
        // And a job that has not been taken has no session to record.
        assert!(!attach(&mut jobs, "a", "s1"));
        assert_eq!(jobs, [job("a", Status::Pending)]);
    }

    #[test]
    fn cancelling_stops_a_job_and_strands_what_follows_it() {
        let mut jobs = vec![job("a", Status::Pending), after("b", "a")];
        assert!(cancel(&mut jobs, "a", T0));
        assert_eq!(jobs[0].status, Status::Cancelled);
        assert_eq!(jobs[0].ended_at, Some(T0));
        assert!(!cancel(&mut jobs, "a", T0 + 1), "already over");
        assert!(starts(&plan(&jobs, &[])).is_empty());
    }

    // --- housekeeping -----------------------------------------------------

    #[test]
    fn pruning_trims_finished_jobs_and_nothing_else() {
        let mut jobs: Vec<Job> = (0..KEEP_DONE + 20)
            .map(|i| job(&format!("done{i}"), Status::Done))
            .collect();
        jobs.insert(0, job("waiting", Status::Pending));
        jobs.insert(1, running("live", "s1"));

        prune(&mut jobs);

        assert_eq!(
            jobs.iter().filter(|j| j.status.is_over()).count(),
            KEEP_DONE
        );
        assert_eq!(jobs[0].id, "waiting");
        assert_eq!(jobs[1].id, "live");
        // The oldest finished jobs are the ones dropped.
        assert_eq!(jobs[2].id, "done20");
    }

    #[test]
    fn a_short_queue_is_left_alone() {
        let mut jobs = vec![job("a", Status::Done), job("b", Status::Pending)];
        let before = jobs.clone();
        prune(&mut jobs);
        assert_eq!(jobs, before);
    }

    #[test]
    fn the_stored_shape_survives_a_round_trip() {
        let queue = Queue {
            jobs: vec![
                Job {
                    model: Some("opus".into()),
                    effort: Some("high".into()),
                    ..running("a", "s1")
                },
                after("b", "a"),
            ],
        };
        let text = serde_json::to_string(&queue).expect("serialise");
        assert!(text.contains("\"dependsOn\""), "camelCase on the wire");
        assert!(text.contains("\"sessionId\""));
        assert_eq!(serde_json::from_str::<Queue>(&text).expect("parse"), queue);
    }

    #[test]
    fn a_stored_job_missing_its_newer_fields_still_reads() {
        let stored = r#"{"jobs":[{"id":"a","cwd":"C:\\repo","prompt":"go"}]}"#;
        let queue: Queue = serde_json::from_str(stored).expect("parse");
        assert_eq!(queue.jobs.len(), 1);
        assert_eq!(queue.jobs[0].status, Status::Pending);
        assert_eq!(queue.jobs[0].depends_on, None);
    }

    // --- limits -----------------------------------------------------------

    #[test]
    fn the_concurrency_limit_comes_out_of_the_stored_preferences() {
        assert_eq!(
            Limits::parse(r#"{"queue":{"concurrency":4}}"#).concurrency,
            4
        );
        assert_eq!(
            Limits::parse(r#"{"queue":{"concurrency":500}}"#).concurrency,
            CONCURRENCY_MAX
        );
    }

    #[test]
    fn an_unreadable_limit_falls_back_to_the_default() {
        for json in [
            "",
            "not json",
            "{}",
            r#"{"queue":{}}"#,
            r#"{"queue":{"concurrency":"two"}}"#,
            r#"{"queue":{"concurrency":0}}"#,
            r#"{"queue":{"concurrency":-1}}"#,
            r#"{"queue":"off"}"#,
        ] {
            assert_eq!(
                Limits::parse(json),
                Limits::default(),
                "{json} should leave the defaults"
            );
        }
    }

    // --- merge ------------------------------------------------------------

    /// The split the whole command rests on: the panel cannot hand back a
    /// status, and the host cannot overwrite an edited prompt.
    #[test]
    fn each_side_keeps_its_own_half_of_a_row() {
        let stored = vec![running("a", "s1")];
        let edited = Job {
            prompt: "a different prompt".into(),
            model: Some("opus".into()),
            // Everything below is the host's, and is sent back stale on
            // purpose: a panel that read the row before the scan started it.
            status: Status::Pending,
            session_id: None,
            started_at: None,
            ..job("a", Status::Pending)
        };
        let merged = merge(&stored, vec![edited]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].prompt, "a different prompt");
        assert_eq!(merged[0].model.as_deref(), Some("opus"));
        assert_eq!(merged[0].status, Status::Running);
        assert_eq!(merged[0].session_id.as_deref(), Some("s1"));
        assert_eq!(merged[0].started_at, Some(T0 - TAKEN_AGO));
    }

    #[test]
    fn a_job_the_panel_has_just_added_arrives_pending() {
        let claimed = Job {
            status: Status::Done,
            session_id: Some("s9".into()),
            ended_at: Some(T0),
            ..job("new", Status::Done)
        };
        let merged = merge(&[], vec![claimed]);
        assert_eq!(merged[0].status, Status::Pending);
        assert_eq!(merged[0].session_id, None);
        assert_eq!(merged[0].ended_at, None);
    }

    /// Dropping a row is how a job is deleted — except a running one, whose
    /// slot the host is still accounting for.
    #[test]
    fn a_dropped_row_goes_unless_it_is_running() {
        let stored = vec![
            job("waiting", Status::Pending),
            job("over", Status::Done),
            running("live", "s1"),
        ];
        let merged = merge(&stored, Vec::new());
        assert_eq!(ids(&merged), vec!["live"]);
    }

    #[test]
    fn the_panel_s_order_is_the_order_that_is_stored() {
        let stored = vec![job("a", Status::Pending), job("b", Status::Pending)];
        let merged = merge(
            &stored,
            vec![job("b", Status::Pending), job("a", Status::Pending)],
        );
        assert_eq!(ids(&merged), vec!["b", "a"]);
    }

    // --- the runner -------------------------------------------------------

    /// A runner over a given worklist. Built by hand rather than through
    /// `from_stored`, which reads the machine's own state directory; nothing
    /// in these tests writes it either — see `Runner::persist`.
    fn runner(jobs: Vec<Job>) -> Runner {
        Runner {
            queue: Queue { jobs },
            limits: Limits::default(),
        }
    }

    #[test]
    fn a_tick_records_what_it_hands_out() {
        let mut runner = runner(vec![job("a", Status::Pending)]);
        let actions = runner.tick(&[], T0);
        assert_eq!(starts(&actions), vec!["a"]);
        let stored = &runner.queue().jobs[0];
        assert_eq!(stored.status, Status::Running);
        assert_eq!(stored.started_at, Some(T0));
        // And the next tick does not hand the same job out again: the slot is
        // taken, by the record the first one wrote.
        assert!(runner.tick(&[], T0).is_empty());
    }

    #[test]
    fn a_quiet_scan_produces_nothing() {
        let mut runner = runner(Vec::new());
        assert!(runner.tick(&[quiet("s1", 60_000)], T0).is_empty());
    }

    #[test]
    fn a_job_cancelled_between_two_ticks_is_not_started() {
        let mut runner = runner(vec![job("a", Status::Pending), job("b", Status::Pending)]);
        assert!(runner.cancel("a", T0));
        assert_eq!(starts(&runner.tick(&[], T0)), vec!["b"]);
        assert_eq!(runner.queue().jobs[0].status, Status::Cancelled);
        // Cancelling it twice is not an error, and changes nothing.
        assert!(!runner.cancel("a", T0));
        assert!(!runner.cancel("nobody", T0));
    }

    #[test]
    fn attaching_names_the_session_the_panel_opened() {
        let mut runner = runner(vec![job("a", Status::Pending)]);
        runner.tick(&[], T0);
        assert!(runner.attach("a", "s1"));
        assert_eq!(runner.queue().jobs[0].session_id.as_deref(), Some("s1"));
        // A job that is not running has no session to name.
        assert!(!runner.attach("nobody", "s2"));
    }

    /// The limit is the user's, and it applies from the tick after the save.
    #[test]
    fn the_runner_takes_its_limit_from_the_preferences() {
        let mut runner = runner(vec![
            job("a", Status::Pending),
            job("b", Status::Pending),
            job("c", Status::Pending),
        ]);
        runner.load_prefs(r#"{"queue":{"concurrency":1}}"#);
        assert_eq!(starts(&runner.tick(&[], T0)), vec!["a"]);
    }
}
