//! Reading what a session is actually doing.
//!
//! Each session appends to `~/.claude/projects/<encoded-cwd>/<id>.jsonl`.
//! Only the tail is read: the window below is enough to hold the current turn,
//! and a file that has not grown since the last read is not reopened at all.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much of the end of a transcript to parse, in steps.
///
/// The first step is the usual case: a turn with large tool results can
/// exceed it, and the fields that matter are rewritten on every assistant
/// message, so the next one recovers them.
///
/// The steps exist because a single record can be larger than the window on
/// its own. Claude Code writes `attachment` records of a few hundred
/// kilobytes, and one of those landing after the session's last message put
/// every field this parse reads out of view - the handoff with it, which left
/// an armed session sitting idle with nothing to carry it on, the one moment
/// it had to work. So the window grows until it holds an assistant record.
/// The last step is the cap: a transcript whose newest message is megabytes
/// back has nothing to say about what the session is doing now either.
const TAIL_STEPS: [u64; 3] = [96 * 1024, 768 * 1024, 6 * 1024 * 1024];

/// What a widened read is looking for. Matched as text, before any parsing:
/// the only question is whether this window is worth folding or whether to
/// reach further back.
const ASSISTANT_RECORD: &str = "\"type\":\"assistant\"";

/// Context window sizes to choose between, smallest first. Nothing on disk
/// records the window a session was started with, so it is inferred from how
/// much context the session has actually used: the smallest size that still
/// fits. A session is therefore shown against the smaller window until it
/// grows past it.
const WINDOW_TIERS: [u64; 2] = [200_000, 1_000_000];

/// How far back the first pass over a transcript reads when the file is
/// already large. Everything older than this is not counted, and the row says
/// so: a 400 MB transcript is not worth a cold read to put a dollar sign on.
const USAGE_SCAN_CAP: u64 = 64 * 1024 * 1024;

/// How often the usage file is rewritten, at most. The totals change on every
/// scan; the disk does not need to hear about each one.
const FLUSH_EVERY: Duration = Duration::from_secs(10);

/// Usage records kept in the file. Beyond this the oldest are dropped: the
/// file is a cache, and a dead session's totals are of no use to anyone.
const USAGE_KEEP: usize = 400;

/// How much of a summary is kept — a tool's target as well as the session's
/// own last answer. Both are carried whole, newlines and all: the cell shows
/// one line, the selected row and the tooltip show the rest, and cutting to
/// the first line left the useful half of a heredoc on the floor. The cap is
/// only here to keep a runaway line out of the payload.
const TEXT_MAX: usize = 2000;

/// The handoff a supervised session writes before it stops: everything a
/// session with no memory needs to pick the work up again. FleetView types it
/// back in after `/clear`, so it is collapsed to one line and kept short.
const HANDOFF_OPEN: &str = "<<<FLEETVIEW-CONTINUE";
const HANDOFF_CLOSE: &str = "FLEETVIEW-CONTINUE>>>";
const HANDOFF_DONE: &str = "<<<FLEETVIEW-DONE>>>";
const HANDOFF_MAX: usize = 900;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    pub tokens: u64,
    pub input: u64,
    pub cache_read: u64,
    pub cache_create: u64,
    pub window_limit: u64,
}

/// What one model cost a session, in tokens. Kept per model - and per speed,
/// since fast mode is priced differently - because a session that switched
/// models cannot be priced at one rate.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelUsage {
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// Cache writes at the 5-minute rate and at the 1-hour rate, which costs
    /// more. The transcript breaks the two down, so the price can too.
    pub cache_write5m: u64,
    pub cache_write1h: u64,
}

/// A session's cumulative usage, accumulated forward rather than recomputed:
/// the transcript only ever grows, so each pass reads the bytes that are new.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    /// Keyed by model id, with `#fast` appended where the response was billed
    /// at fast-mode rates.
    pub by_model: HashMap<String, ModelUsage>,
    /// Set when the first pass had to start mid-file: the totals are a floor,
    /// not the whole session.
    pub partial: bool,
    /// Byte offset the next pass starts from - always at a record boundary.
    pub offset: u64,
    /// Id of the last response counted. Claude Code writes one record per
    /// content block and repeats the whole response's usage on each, so
    /// without this a two-block answer would be billed twice.
    pub last_message: Option<String>,
    /// Unix seconds, for pruning the file.
    pub seen_at: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub context: Context,
    pub model: Option<String>,
    /// The reasoning effort the session is running at, as the transcript
    /// records it on every assistant message — a per-turn override wins.
    pub effort: Option<String>,
    /// Rendered summary of the current tool call, e.g. `Bash: npm test`.
    pub doing: Option<String>,
    pub last_user_message: Option<String>,
    /// Set when the session asked a question and nothing has answered it.
    pub pending_question: Option<String>,
    /// The last thing the session said was a question, asked in prose. No
    /// tool is involved, so nothing else records it, and a session that has
    /// asked one is as stopped as one holding up a permission prompt.
    pub asked_question: bool,
    /// A tool call with no result yet — the session is either running it or
    /// waiting for the user to allow it.
    pub pending_tool: bool,
    /// The name of that call, so a reader can tell a prompt the session is
    /// parked on from a tool that simply takes a long time without burning
    /// any CPU. `None` when nothing is open.
    pub pending_tool_name: Option<String>,
    /// The brief the session left for its own next run, with the markers
    /// stripped. Present only while it is the last thing it said.
    pub handoff: Option<String>,
    /// The session reported the whole job finished, so nothing should carry
    /// it any further.
    pub handoff_done: bool,
    pub last_activity_at: Option<i64>,
}

/// One thing the session said or did, as the reader sees it.
///
/// The prose renderer above answers "show me this conversation" with a block
/// of text, which is all a report needs. A panel that draws the conversation
/// itself needs to know what each part *is* — a prompt, an answer, a tool
/// call and how it went — so it gets the same records in pieces.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    /// The tool call's own id where there is one, so a result can find the
    /// call it belongs to, and a stable key for the list either way.
    pub id: String,
    /// `user`, `assistant`, `thinking`, `tool`, or `system` for the
    /// machinery around a slash command — what it printed, a background task
    /// reporting in — which nobody typed but a reader still wants to see.
    pub kind: &'static str,
    pub text: Option<String>,
    /// Tool blocks only: the name, and the one line that says what it is
    /// being asked to do — the same summary the table's Doing column shows.
    pub tool: Option<String>,
    pub target: Option<String>,
    /// What came back. `None` while the call is still out, which is also how
    /// a call waiting on a permission prompt looks from here.
    pub result: Option<String>,
    pub failed: bool,
    /// ISO 8601, as the transcript writes it; the panel formats it.
    pub at: Option<String>,
    /// The choices an `AskUserQuestion` call is putting to the person, so a
    /// panel can draw them as buttons instead of as a tool call there is no
    /// way to answer. `None` for every other tool, and for a question whose
    /// input is not shaped the way this reads.
    pub questions: Option<Vec<Question>>,
}

/// One question out of an `AskUserQuestion` call.
///
/// The TUI draws these as a list the arrow keys walk and return takes; the
/// conversation view draws the same options as buttons and sends the keys
/// that would have walked to one. Either way the options are the call's own —
/// nothing here invents a choice the session did not offer.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// The short chip the prompt shows above the list, where there is one.
    pub header: Option<String>,
    pub question: String,
    /// More than one option can be taken. Kept so the panel can say so; the
    /// keys it sends are the same either way.
    pub multi_select: bool,
    pub options: Vec<QuestionOption>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub blocks: Vec<Block>,
    /// The transcript is longer than the window that was read.
    pub clipped: bool,
    /// The file length this was read at. Handed back on the next call so an
    /// unchanged file costs a `stat` instead of a parse.
    pub len: u64,
    /// Nothing has been written since `since`, and `blocks` is empty for
    /// that reason rather than because the session has said nothing.
    pub unchanged: bool,
}

#[derive(Default)]
pub struct TranscriptCache {
    paths: HashMap<String, PathBuf>,
    /// sessionId -> (file length at last read, parsed result)
    seen: HashMap<String, (u64, Activity)>,
    /// sessionId -> cumulative usage, carried across restarts on disk.
    usage: HashMap<String, Usage>,
    usage_loaded: bool,
    dirty: bool,
    flushed: Option<Instant>,
}

/// How much of a transcript is read back for the reader. A long-running
/// session's file runs to tens of megabytes; the end of it is the part
/// somebody is looking for, and the start is one `--resume` away.
const READBACK_BYTES: u64 = 2 * 1024 * 1024;

/// And how much of what that holds is rendered. The report strip is for
/// reading, not for archiving.
const READBACK_CHARS: usize = 60_000;

impl TranscriptCache {
    /// The conversation itself, rendered for reading.
    ///
    /// Read straight off the transcript rather than through `claude logs`:
    /// that subcommand takes the short job id, which a stopped session no
    /// longer has, and this is for exactly the session that has stopped.
    ///
    /// `None` only when the transcript cannot be found at all; a file that is
    /// there but holds nothing renders as an empty string, which the caller
    /// reports as "nothing recorded yet".
    pub fn conversation(&mut self, session_id: &str, cwd: &str) -> Option<String> {
        let path = self.resolve(session_id, cwd)?;
        let (text, clipped) = read_tail(&path, READBACK_BYTES)?;
        Some(render_conversation(&text, clipped))
    }

    /// The same conversation, in pieces, for a panel that draws it itself.
    ///
    /// `since` is the file length the caller last saw. A transcript that has
    /// not grown since then answers `unchanged` without being parsed, which
    /// is what makes polling this a few times a second cheap enough to feel
    /// live.
    pub fn blocks(&mut self, session_id: &str, cwd: &str, since: u64) -> Option<Conversation> {
        let path = self.resolve(session_id, cwd)?;
        let len = fs::metadata(&path).ok()?.len();
        if since > 0 && since == len {
            return Some(Conversation {
                len,
                unchanged: true,
                ..Conversation::default()
            });
        }
        let (text, clipped) = read_tail(&path, READBACK_BYTES)?;
        let mut parsed = parse_blocks(&text);
        parsed.clipped = clipped || parsed.clipped;
        parsed.len = len;
        Some(parsed)
    }

    pub fn activity(&mut self, session_id: &str, cwd: &str) -> Option<Activity> {
        let path = self.resolve(session_id, cwd)?;
        let len = fs::metadata(&path).ok()?.len();

        if let Some((seen_len, activity)) = self.seen.get(session_id) {
            if *seen_len == len {
                return Some(activity.clone());
            }
        }

        // Counted before the tail is parsed, and whatever the parse makes of
        // it: the two read the same file for different reasons, and a turn
        // this build cannot summarise was still paid for.
        self.accumulate(session_id, &path, len);

        // Only the last 96 KB is parsed, so a turn with large tool results can
        // push the fields that were read off the top of the window. What the
        // window no longer shows has not stopped being true, so the previous
        // answer is carried forward rather than blanking the row; a parse that
        // failed outright is the same case.
        let previous = self.seen.get(session_id).map(|(_, a)| a.clone());
        let mut activity = match parse_tail(&path) {
            Some(parsed) => parsed,
            None => previous.clone().unwrap_or_default(),
        };
        if let Some(previous) = previous {
            carry_forward(&mut activity, &previous);
        }

        self.seen
            .insert(session_id.to_string(), (len, activity.clone()));
        Some(activity)
    }

    /// A session's cumulative usage, or `None` before anything has been
    /// counted - an empty row reads better than a confident zero.
    pub fn usage(&self, session_id: &str) -> Option<Usage> {
        let usage = self.usage.get(session_id)?;
        if usage.by_model.is_empty() {
            return None;
        }
        Some(usage.clone())
    }

    /// Folds the bytes added since the last pass into the session's totals.
    ///
    /// Nothing is re-read: the offset is kept at a record boundary, so a
    /// growing transcript costs one read of the new tail per scan. A file that
    /// shrank was replaced, and starts over.
    fn accumulate(&mut self, session_id: &str, path: &PathBuf, len: u64) {
        self.load_usage();
        let entry = self.usage.entry(session_id.to_string()).or_default();
        if entry.offset > len {
            *entry = Usage::default();
        }
        if entry.offset == len {
            return;
        }

        // A cold read of a huge transcript is skipped past rather than paid
        // for; the row shows the totals as partial.
        let mut start = entry.offset;
        let mut mid_record = false;
        if start == 0 && len > USAGE_SCAN_CAP {
            start = len - USAGE_SCAN_CAP;
            mid_record = true;
            entry.partial = true;
        }

        let Ok(mut file) = fs::File::open(path) else {
            return;
        };
        if file.seek(SeekFrom::Start(start)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            return;
        }

        // Whole records only. The offset stops at the last newline, so a
        // record still being written is read again on the next pass - and the
        // count is taken in bytes, not in characters, so a lossy decode cannot
        // shift it.
        let Some(last) = buf.iter().rposition(|b| *b == b'\n') else {
            return;
        };
        let consumed = last + 1;
        let mut slice = &buf[..consumed];
        if mid_record {
            match slice.iter().position(|b| *b == b'\n') {
                Some(i) => slice = &slice[i + 1..],
                None => return,
            }
        }

        for line in String::from_utf8_lossy(slice).lines() {
            count_line(entry, line);
        }

        entry.offset = start + consumed as u64;
        entry.seen_at = now_secs();
        self.dirty = true;
    }

    fn load_usage(&mut self) {
        if self.usage_loaded {
            return;
        }
        self.usage_loaded = true;
        let Some(path) = usage_path() else { return };
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        if let Ok(stored) = serde_json::from_str::<HashMap<String, Usage>>(&text) {
            self.usage = stored;
        }
    }

    /// Writes the usage cache back, at most every [`FLUSH_EVERY`]. Without the
    /// file every restart would re-read every transcript from the top.
    pub fn flush(&mut self, force: bool) {
        if !self.dirty {
            return;
        }
        if !force {
            if let Some(at) = self.flushed {
                if at.elapsed() < FLUSH_EVERY {
                    return;
                }
            }
        }
        let Some(path) = usage_path() else { return };

        if self.usage.len() > USAGE_KEEP {
            let mut ages: Vec<(String, i64)> = self
                .usage
                .iter()
                .map(|(id, u)| (id.clone(), u.seen_at))
                .collect();
            ages.sort_by_key(|(_, at)| *at);
            let excess = self.usage.len() - USAGE_KEEP;
            for (id, _) in ages.iter().take(excess) {
                self.usage.remove(id);
            }
        }

        let Ok(json) = serde_json::to_string(&self.usage) else {
            return;
        };
        let temp = path.with_extension("json.tmp");
        if fs::write(&temp, json).is_ok() && fs::rename(&temp, &path).is_ok() {
            self.dirty = false;
            self.flushed = Some(Instant::now());
        }
    }

    /// Finds the transcript, preferring the encoded-path convention and
    /// falling back to a scan — the encoding is not documented, and a wrong
    /// guess should cost a directory listing, not the column.
    fn resolve(&mut self, session_id: &str, cwd: &str) -> Option<PathBuf> {
        if let Some(p) = self.paths.get(session_id) {
            if p.exists() {
                return Some(p.clone());
            }
            self.paths.remove(session_id);
        }

        let projects = crate::registry::claude_home()?.join("projects");
        let file = format!("{session_id}.jsonl");

        let guess = projects.join(encode_cwd(cwd)).join(&file);
        if guess.exists() {
            self.paths.insert(session_id.to_string(), guess.clone());
            return Some(guess);
        }

        for entry in fs::read_dir(&projects).ok()?.flatten() {
            let candidate = entry.path().join(&file);
            if candidate.exists() {
                self.paths.insert(session_id.to_string(), candidate.clone());
                return Some(candidate);
            }
        }
        None
    }
}

/// `C:\Users\me\code\app` becomes `C--Users-me-code-app`.
fn encode_cwd(cwd: &str) -> String {
    cwd.chars()
        .map(|c| match c {
            ':' | '\\' | '/' | '.' | ' ' => '-',
            other => other,
        })
        .collect()
}

/// Fills in what this pass could not see from what the last one did.
///
/// Only fields that describe a standing fact — what the session is on, which
/// model, how much context — are carried. Nothing that means "right now" is:
/// a pending question that has been answered must go, and an open tool call
/// that has closed must not be reported as still running.
fn carry_forward(fresh: &mut Activity, previous: &Activity) {
    if fresh.doing.is_none() {
        fresh.doing = previous.doing.clone();
    }
    if fresh.model.is_none() {
        fresh.model = previous.model.clone();
    }
    if fresh.effort.is_none() {
        fresh.effort = previous.effort.clone();
    }
    if fresh.last_user_message.is_none() {
        fresh.last_user_message = previous.last_user_message.clone();
    }
    if fresh.last_activity_at.is_none() {
        fresh.last_activity_at = previous.last_activity_at;
    }
    // The context is a running total, never a decreasing one within a
    // session: a window with no usage record in it says nothing, not zero.
    if fresh.context.tokens == 0 {
        fresh.context = previous.context.clone();
    }
}

/// The last complete handoff block in a message, as a single line. An
/// unterminated block is ignored: half a brief is worse than none.
fn read_handoff(text: &str) -> Option<String> {
    let open = text.rfind(HANDOFF_OPEN)? + HANDOFF_OPEN.len();
    let rest = &text[open..];
    let close = rest.find(HANDOFF_CLOSE)?;
    let body = rest[..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let body = body.trim().to_string();
    if body.is_empty() {
        return None;
    }
    Some(clip(&body, HANDOFF_MAX))
}

/// Whether the session signed off, as opposed to telling its successor how
/// to. `<<<FLEETVIEW-DONE>>>` counts only outside a handoff block: a brief
/// routinely ends with "say the date, then emit the done marker", and reading
/// that mention as this session's own sign-off disarmed the loop at the first
/// handoff - the one moment it had to carry.
/// Whether a message ends on a question put to the user.
///
/// The same rule the panel's `looksLikeQuestion` applies, and for the same
/// reason: a session that signed off by asking something is waiting on a
/// person, and nothing else in the record says so — no tool was called, so
/// there is no pending question and no stalled tool to read. A handoff block
/// ends on its closing marker, so a brief is never mistaken for a question.
fn ends_on_a_question(text: &str) -> bool {
    let Some(last) = text.lines().map(str::trim).rfind(|l| !l.is_empty()) else {
        return false;
    };
    // Trailing emphasis, quotes and brackets are punctuation, not an answer.
    let tail = last.trim_end_matches(['*', '_', '"', '\'', '`', ')', ']']);
    tail.ends_with('?') || tail.ends_with('？')
}

fn says_done(text: &str) -> bool {
    let mut rest = text;
    loop {
        let Some(open) = rest.find(HANDOFF_OPEN) else {
            return rest.contains(HANDOFF_DONE);
        };
        if rest[..open].contains(HANDOFF_DONE) {
            return true;
        }
        let after = &rest[open + HANDOFF_OPEN.len()..];
        // An unterminated block swallows the rest of the message, exactly as
        // `read_handoff` ignores it: half a brief is not a sign-off either.
        let Some(close) = after.find(HANDOFF_CLOSE) else {
            return false;
        };
        rest = &after[close + HANDOFF_CLOSE.len()..];
    }
}

fn usage_path() -> Option<PathBuf> {
    crate::paths::state_file("usage.json", ".fleetview-usage.json")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Adds one record's usage to the running totals, if it has any.
fn count_line(entry: &mut Usage, line: &str) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let Ok(rec) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if rec.get("type").and_then(Value::as_str) != Some("assistant") {
        return;
    }
    let msg = &rec["message"];
    let Some(usage) = msg.get("usage") else {
        return;
    };

    // One response, however many records it was written as.
    let id = msg.get("id").and_then(Value::as_str);
    if id.is_some() && id.map(str::to_string) == entry.last_message {
        return;
    }
    entry.last_message = id.map(str::to_string);

    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let key = if usage.get("speed").and_then(Value::as_str) == Some("fast") {
        format!("{model}#fast")
    } else {
        model.to_string()
    };
    let totals = entry.by_model.entry(key).or_default();
    let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);

    totals.requests += 1;
    totals.input += n("input_tokens");
    totals.output += n("output_tokens");
    totals.cache_read += n("cache_read_input_tokens");

    // The per-TTL breakdown is what the two write rates need; a build that
    // does not write it is counted at the cheaper rate rather than guessed at.
    let split = usage.get("cache_creation");
    let ttl = |k: &str| {
        split
            .and_then(|c| c.get(k))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let w5 = ttl("ephemeral_5m_input_tokens");
    let w1 = ttl("ephemeral_1h_input_tokens");
    if w5 + w1 > 0 {
        totals.cache_write5m += w5;
        totals.cache_write1h += w1;
    } else {
        totals.cache_write5m += n("cache_creation_input_tokens");
    }
}

fn parse_tail(path: &PathBuf) -> Option<Activity> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let last = TAIL_STEPS.len() - 1;

    for (step, bytes) in TAIL_STEPS.iter().enumerate() {
        let start = len.saturating_sub(*bytes);
        file.seek(SeekFrom::Start(start)).ok()?;

        let mut buf = Vec::with_capacity((len - start) as usize);
        file.read_to_end(&mut buf).ok()?;

        // A mid-record start would not parse; drop everything before the
        // first newline unless the read began at the top of the file.
        let text = String::from_utf8_lossy(&buf);
        let body = if start == 0 {
            text.as_ref()
        } else {
            match text.find('\n') {
                Some(first) => &text[first + 1..],
                // One record, longer than the window, and not even its
                // start: there is nothing here to parse at any price.
                None => "",
            }
        };

        // A wider read is worth it only while there is more file behind this
        // window and nothing in it that the row is drawn from.
        if start == 0 || step == last || body.contains(ASSISTANT_RECORD) {
            return Some(fold(body));
        }
    }

    None
}

fn fold(body: &str) -> Activity {
    let mut activity = Activity::default();
    // Open tool calls, in the order they were issued: (id, name, target).
    let mut open_tools: Vec<(String, String, Option<String>)> = Vec::new();
    let mut last_text: Option<String> = None;

    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        match rec.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let msg = &rec["message"];
                if let Some(usage) = msg.get("usage") {
                    activity.context = read_usage(usage, msg.get("model").and_then(Value::as_str));
                }
                if let Some(model) = msg.get("model").and_then(Value::as_str) {
                    activity.model = Some(model.to_string());
                }
                // Effort sits on the record, not on the message, and is absent
                // on a build that did not write it: the column stays empty
                // rather than the row losing its model.
                if let Some(effort) = rec
                    .get("perTurnEffort")
                    .and_then(Value::as_str)
                    .or_else(|| rec.get("effort").and_then(Value::as_str))
                {
                    activity.effort = Some(effort.to_string());
                }
                if let Some(ts) = timestamp(&rec) {
                    activity.last_activity_at = Some(ts);
                }
                for block in msg["content"].as_array().into_iter().flatten() {
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_use") => {
                            let id = block["id"].as_str().unwrap_or_default().to_string();
                            let name = block["name"].as_str().unwrap_or("tool").to_string();
                            let target = tool_target(&name, &block["input"]);
                            if name == "AskUserQuestion" {
                                activity.pending_question =
                                    first_question(&block["input"]).or_else(|| target.clone());
                            }
                            open_tools.push((id, name, target));
                        }
                        Some("text") => {
                            if let Some(t) = block["text"].as_str() {
                                let t = t.trim();
                                if !t.is_empty() {
                                    last_text = Some(t.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                if let Some(ts) = timestamp(&rec) {
                    activity.last_activity_at = Some(ts);
                }
                let content = &rec["message"]["content"];
                let meta = rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
                if let Some(text) = content.as_str() {
                    // Only what a person actually said. A slash command's
                    // caveat and whatever it printed are not the last thing
                    // anyone told this session.
                    if let Some(("user", text)) = read_user_text(text, meta) {
                        activity.last_user_message = Some(clip(&text, 160));
                    }
                } else {
                    for block in content.as_array().into_iter().flatten() {
                        match block.get("type").and_then(Value::as_str) {
                            Some("tool_result") => {
                                if let Some(id) = block["tool_use_id"].as_str() {
                                    open_tools.retain(|(open, _, _)| open != id);
                                    // An answer closes the question too.
                                    activity.pending_question = None;
                                }
                            }
                            Some("text") => {
                                if let Some(t) = block["text"].as_str() {
                                    if let Some(("user", t)) = read_user_text(t, meta) {
                                        activity.last_user_message = Some(clip(&t, 160));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Read before `last_text` is consumed below, and from the text itself
    // rather than from the summary: the summary is clipped for the cell, and
    // the handoff sits at the end of a message.
    if let Some(text) = last_text.as_deref() {
        activity.handoff_done = says_done(text);
        activity.handoff = read_handoff(text);
    }

    // Read while `last_text` is still here, and only when no tool is open:
    // a question in the middle of a turn is rhetoric, one at the end of it
    // is the turn's last word.
    activity.asked_question =
        open_tools.is_empty() && last_text.as_deref().is_some_and(ends_on_a_question);

    activity.pending_tool = !open_tools.is_empty();
    activity.pending_tool_name = open_tools.last().map(|(_, name, _)| name.clone());
    activity.doing = match open_tools.last() {
        Some((_, name, target)) => Some(render(name, target.as_deref())),
        None => last_text.map(|t| clip(&t, TEXT_MAX)),
    };
    if open_tools.is_empty() {
        activity.pending_question = None;
    }
    activity
}

fn read_usage(usage: &Value, model: Option<&str>) -> Context {
    let n = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
    let input = n("input_tokens");
    let cache_read = n("cache_read_input_tokens");
    let cache_create = n("cache_creation_input_tokens");
    let tokens = input + cache_read + cache_create;
    Context {
        tokens,
        input,
        cache_read,
        cache_create,
        window_limit: window_for(model, tokens),
    }
}

fn window_for(model: Option<&str>, tokens: u64) -> u64 {
    if model.is_some_and(|m| m.contains("[1m]")) {
        return 1_000_000;
    }
    *WINDOW_TIERS
        .iter()
        .find(|tier| tokens <= **tier)
        .unwrap_or(WINDOW_TIERS.last().expect("tiers are not empty"))
}

/// Parses `2026-12-04T17:10:03.123Z` into epoch milliseconds, without pulling
/// in a date crate for the one format that appears here.
fn timestamp(rec: &Value) -> Option<i64> {
    let raw = rec.get("timestamp")?.as_str()?;
    let (date, rest) = raw.split_once('T')?;
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;

    let time = rest.trim_end_matches('Z');
    let mut t = time.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let s: f64 = t.next()?.parse().ok()?;

    let days = days_from_civil(y, mo, da);
    Some((days * 86_400 + h * 3600 + mi * 60 + s as i64) * 1000)
}

/// Howard Hinnant's days_from_civil.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The one field of a tool's input that says what it is working on.
fn tool_target(name: &str, input: &Value) -> Option<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let target = match name {
        "Bash" | "PowerShell" => s("command").or_else(|| s("description")),
        "Read" | "Edit" | "Write" | "NotebookEdit" => s("file_path").map(short_path),
        "Grep" | "Glob" => s("pattern"),
        "Task" | "Agent" => s("description"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        "Skill" => s("skill"),
        _ => s("description")
            .or_else(|| s("file_path").map(short_path))
            .or_else(|| s("command"))
            .or_else(|| s("query")),
    };
    target.map(|t| clip(&t, TEXT_MAX))
}

fn first_question(input: &Value) -> Option<String> {
    let q = input.get("questions")?.as_array()?.first()?;
    q.get("question")
        .or_else(|| q.get("header"))?
        .as_str()
        .map(|s| clip(s, 120))
}

/// What a user record actually says, and whether it is the person talking.
///
/// Not everything written down as a user turn was typed by one. Running a
/// slash command leaves three records behind — a caveat telling the model to
/// ignore the next ones, the command and its arguments, and whatever the
/// command printed — and a background task finishing leaves another. The TUI
/// shows none of that as a message: it shows `/resume`, and the line the
/// command printed, which is what a reader is looking for.
///
/// So each record is read into what it is. `None` drops it, and the kind that
/// comes back is `user` for something a person wrote and `system` for the
/// machinery around it — the panel draws the two differently.
fn read_user_text(text: &str, meta: bool) -> Option<(&'static str, String)> {
    // Reminders are injected into a turn, not written by anyone; a turn that
    // was nothing else goes with them.
    let text = strip_tag(text, "system-reminder");
    let text = strip_ansi(text.trim());
    let text = text.trim();
    if text.is_empty() {
        return None;
    }

    // The slash command itself, as it was typed. The message and the caveat
    // beside it are the CLI talking to the model about it.
    if let Some(name) = inner(text, "command-name") {
        let args = inner(text, "command-args").unwrap_or_default();
        let args = args.trim();
        let name = name.trim();
        return Some((
            "user",
            if args.is_empty() {
                name.to_string()
            } else {
                format!("{name} {args}")
            },
        ));
    }
    if text.starts_with("<local-command-caveat>") {
        return None;
    }
    if let Some(out) = inner(text, "local-command-stdout") {
        return note(&out);
    }
    // A background task reporting in. It carries its own one-line summary,
    // which is the whole of what a reader wants from it.
    if text.starts_with("<task-notification>") {
        let summary = inner(text, "summary").unwrap_or_default();
        let event = inner(text, "event").unwrap_or_default();
        return note(&format!("{} {}", summary.trim(), event.trim()));
    }
    // The `!` prompt: what was run is the person's, what it printed is not.
    if let Some(command) = inner(text, "bash-input") {
        return Some(("user", format!("!{}", command.trim())));
    }
    if let Some(out) = inner(text, "bash-stdout").or_else(|| inner(text, "bash-stderr")) {
        return note(&out);
    }

    // What is left and still marked meta is the CLI writing in the person's
    // place — a continuation prompt, a block of instructions handed to the
    // session. The exception is an attachment: `[Image: source: …]` is how a
    // picture someone attached is written down, and that is their message.
    if meta && !text.starts_with("[Image:") {
        return None;
    }
    Some(("user", text.to_string()))
}

/// A system note, or nothing when there was nothing in it.
fn note(text: &str) -> Option<(&'static str, String)> {
    let text = strip_ansi(text.trim());
    let text = text.trim();
    (!text.is_empty()).then(|| ("system", text.to_string()))
}

/// What one `<tag>…</tag>` holds, where the text has one.
fn inner(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].to_string())
}

/// The text with every `<tag>…</tag>` span removed.
fn strip_tag(text: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        let after = &rest[start + open.len()..];
        match after.find(&close) {
            Some(end) => rest = &after[end + close.len()..],
            // An unclosed span runs to the end of the text, and taking the
            // rest is safer than keeping half of one.
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Colour, dropped.
///
/// A command's own output is captured as it was printed, escapes and all —
/// `/compact` reports itself in dim text — and a panel that draws its own
/// cards has no use for a terminal's codes.
fn strip_ansi(text: &str) -> String {
    if !text.contains('\x1b') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        // CSI: everything up to and including the final byte, which is the
        // first character in the `@`..`~` range.
        if chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if ('\x40'..='\x7e').contains(&c) {
                    break;
                }
            }
        } else {
            // Any other escape is the escape and one character after it.
            chars.next();
        }
    }
    out
}

/// The questions and options an `AskUserQuestion` call is putting, read
/// whole.
///
/// `first_question` above takes one line out of the same input for the
/// table's cell; this takes the lot, for a panel that means to answer it.
/// Read permissively — a question with no options is still a question worth
/// showing, and a call shaped some other way costs the buttons and nothing
/// else.
fn read_questions(input: &Value) -> Option<Vec<Question>> {
    let asked = input.get("questions")?.as_array()?;
    let mut out = Vec::new();
    for q in asked {
        let question = q
            .get("question")
            .and_then(Value::as_str)
            .or_else(|| q.get("header").and_then(Value::as_str))
            .unwrap_or_default()
            .trim()
            .to_string();
        if question.is_empty() {
            continue;
        }
        let options = q
            .get("options")
            .and_then(Value::as_array)
            .map(|opts| {
                opts.iter()
                    .filter_map(|o| {
                        let label = o
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        if label.is_empty() {
                            return None;
                        }
                        Some(QuestionOption {
                            label,
                            description: o
                                .get("description")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|d| !d.is_empty())
                                .map(|d| clip(d, 200)),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Question {
            header: q
                .get("header")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(str::to_string),
            question: clip(&question, 400),
            multi_select: q
                .get("multiSelect")
                .or_else(|| q.get("multi_select"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            options,
        });
    }
    (!out.is_empty()).then_some(out)
}

/// Keeps the last two path segments: enough to recognise a file, short enough
/// for a table cell.
fn short_path(path: String) -> String {
    let parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    match parts.len() {
        0 => path,
        1 => parts[0].to_string(),
        n => format!("{}/{}", parts[n - 2], parts[n - 1]),
    }
}

fn render(name: &str, target: Option<&str>) -> String {
    match target {
        Some(t) if !t.is_empty() => format!("{name}: {t}"),
        _ => name.to_string(),
    }
}

/// The last `want` bytes of a file, and whether anything was left in front of
/// them. A cut lands mid-line and mid-character: the first partial line is
/// dropped rather than parsed, and the bytes are decoded lossily so a cut
/// through a multi-byte character costs that character and nothing else.
fn read_tail(path: &std::path::Path, want: u64) -> Option<(String, bool)> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let from = len.saturating_sub(want);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if from == 0 {
        return Some((text, false));
    }
    let rest = match text.find('\n') {
        Some(at) => text[at + 1..].to_string(),
        None => String::new(),
    };
    Some((rest, true))
}

/// One JSONL transcript as a conversation.
///
/// Only what a person said and what the session said back, plus a line per
/// tool call so the gaps are not silent. Tool results are left out: they are
/// the bulk of the file and the least of what is being looked for.
/// How much of one block is kept. A tool that printed a megabyte is not
/// something to hand the panel in full: the card shows the head of it and the
/// terminal is one click away for the rest.
const BLOCK_CHARS: usize = 6_000;
const RESULT_CHARS: usize = 1_200;

/// And how many blocks. The end of the conversation is what is being read;
/// everything above it is `--resume` territory.
const BLOCK_MAX: usize = 400;

/// The conversation as blocks.
///
/// Two passes in one: assistant records contribute text, thinking and tool
/// calls in the order they were written, and a later user record carrying a
/// `tool_result` finds the call it answers by id and fills its result in.
/// A call with no result is left as it is — from here, a tool still running
/// and a tool waiting for someone to allow it look the same, which is why the
/// panel asks the session list rather than the transcript which one it is.
fn parse_blocks(jsonl: &str) -> Conversation {
    let mut blocks: Vec<Block> = Vec::new();
    let mut by_tool_id: HashMap<String, usize> = HashMap::new();

    for line in jsonl.lines() {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let at = rec
            .get("timestamp")
            .and_then(Value::as_str)
            .map(str::to_string);
        let kind = rec.get("type").and_then(Value::as_str);
        // A subagent's own conversation, where a build writes it into the same
        // file. It is a conversation of its own, and interleaving it with this
        // one reads as the session talking to itself.
        if rec.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let content = &rec["message"]["content"];

        match kind {
            Some("user") => {
                // Written by the CLI rather than by the person: the caveat
                // around a slash command, a continuation prompt, a block of
                // instructions handed to the session.
                let meta = rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
                // A prompt is a plain string; an array is the tool results
                // the session is being handed back.
                if let Some(text) = content.as_str() {
                    if let Some((kind, text)) = read_user_text(text, meta) {
                        blocks.push(Block {
                            id: block_id(&rec, blocks.len()),
                            kind,
                            text: Some(clip(&text, BLOCK_CHARS)),
                            tool: None,
                            target: None,
                            result: None,
                            failed: false,
                            at,
                            questions: None,
                        });
                    }
                    continue;
                }
                for block in content.as_array().into_iter().flatten() {
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_result") => {
                            let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                                continue;
                            };
                            let Some(&at_index) = by_tool_id.get(id) else {
                                continue;
                            };
                            let failed = block
                                .get("is_error")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let text = result_text(&block["content"]);
                            let slot = &mut blocks[at_index];
                            slot.result = Some(clip(&text, RESULT_CHARS));
                            slot.failed = failed;
                        }
                        Some("text") => {
                            // A user turn that carries text beside a result is
                            // still something the person said — read the same
                            // way, so the machinery is sorted out here too.
                            if let Some(text) = block["text"].as_str() {
                                if let Some((kind, text)) = read_user_text(text, meta) {
                                    blocks.push(Block {
                                        id: block_id(&rec, blocks.len()),
                                        kind,
                                        text: Some(clip(&text, BLOCK_CHARS)),
                                        tool: None,
                                        target: None,
                                        result: None,
                                        failed: false,
                                        at: at.clone(),
                                        questions: None,
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("assistant") => {
                for block in content.as_array().into_iter().flatten() {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let Some(text) = block["text"].as_str() else {
                                continue;
                            };
                            let text = text.trim();
                            if text.is_empty() {
                                continue;
                            }
                            blocks.push(Block {
                                id: block_id(&rec, blocks.len()),
                                kind: "assistant",
                                text: Some(clip(text, BLOCK_CHARS)),
                                tool: None,
                                target: None,
                                result: None,
                                failed: false,
                                at: at.clone(),
                                questions: None,
                            });
                        }
                        Some("thinking") => {
                            let Some(text) = block["thinking"].as_str() else {
                                continue;
                            };
                            let text = text.trim();
                            if text.is_empty() {
                                continue;
                            }
                            blocks.push(Block {
                                id: block_id(&rec, blocks.len()),
                                kind: "thinking",
                                text: Some(clip(text, BLOCK_CHARS)),
                                tool: None,
                                target: None,
                                result: None,
                                failed: false,
                                at: at.clone(),
                                questions: None,
                            });
                        }
                        Some("tool_use") => {
                            let name = block["name"].as_str().unwrap_or("tool").to_string();
                            let id = block["id"]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| format!("tool-{}", blocks.len()));
                            by_tool_id.insert(id.clone(), blocks.len());
                            let questions = if name == "AskUserQuestion" {
                                read_questions(&block["input"])
                            } else {
                                None
                            };
                            blocks.push(Block {
                                id,
                                kind: "tool",
                                text: None,
                                target: tool_target(&name, &block["input"]),
                                tool: Some(name),
                                result: None,
                                failed: false,
                                at: at.clone(),
                                questions,
                            });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    // The tail is what is being read. Dropping from the front keeps the
    // results attached to their calls, which a cut from the other end would
    // not.
    let clipped = blocks.len() > BLOCK_MAX;
    if clipped {
        blocks.drain(..blocks.len() - BLOCK_MAX);
    }

    Conversation {
        blocks,
        clipped,
        len: 0,
        unchanged: false,
    }
}

/// A key the list can be drawn against. The record's own uuid where it has
/// one — several blocks can come out of one record, so the index goes on the
/// end.
fn block_id(rec: &Value, index: usize) -> String {
    match rec.get("uuid").and_then(Value::as_str) {
        Some(uuid) => format!("{uuid}-{index}"),
        None => format!("b{index}"),
    }
}

/// What a tool handed back, whether that is a bare string or the usual list
/// of text blocks.
fn result_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.trim().to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        if let Some(text) = block.get("text").and_then(Value::as_str) {
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text.to_string());
            }
        }
    }
    parts.join("\n")
}

fn render_conversation(jsonl: &str, clipped: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in jsonl.lines() {
        let Ok(rec) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match rec.get("type").and_then(Value::as_str) {
            Some("user") => {
                let meta = rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false);
                if let Some(text) = message_text(&rec["message"]["content"]) {
                    // Read the same way the panel reads it, so a readback and
                    // the drawn conversation say the same thing.
                    match read_user_text(&text, meta) {
                        Some(("user", text)) => out.push(format!("You:\n{text}")),
                        Some((_, text)) => out.push(format!("\u{00b7} {text}")),
                        None => {}
                    }
                }
            }
            Some("assistant") => {
                let content = &rec["message"]["content"];
                if let Some(text) = message_text(content) {
                    out.push(format!("Claude:\n{text}"));
                }
                for block in content.as_array().into_iter().flatten() {
                    if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                        continue;
                    }
                    let name = block["name"].as_str().unwrap_or("tool");
                    match tool_target(name, &block["input"]) {
                        Some(target) => out.push(format!("  \u{2192} {name} {target}")),
                        None => out.push(format!("  \u{2192} {name}")),
                    }
                }
            }
            _ => {}
        }
    }

    let mut text = out.join("\n\n");
    // Trimmed from the front: the end is the recent half of the conversation,
    // which is what the reader wants on screen first.
    let mut cut = clipped;
    if text.chars().count() > READBACK_CHARS {
        let skip = text.chars().count() - READBACK_CHARS;
        text = text.chars().skip(skip).collect();
        cut = true;
    }
    if cut {
        format!("[earlier turns not shown]\n\n{text}")
    } else {
        text
    }
}

/// The readable text of one message, whether the content is a bare string or
/// a list of blocks. A message that is only a tool result renders as nothing,
/// which drops it from the conversation.
fn message_text(content: &Value) -> Option<String> {
    if let Some(text) = content.as_str() {
        let text = text.trim();
        return (!text.is_empty()).then(|| text.to_string());
    }
    let mut parts: Vec<String> = Vec::new();
    for block in content.as_array().into_iter().flatten() {
        if block.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        if let Some(text) = block["text"].as_str() {
            let text = text.trim();
            if !text.is_empty() {
                parts.push(text.to_string());
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let kept: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

#[cfg(test)]
mod tail_tests {
    use super::parse_tail;
    use std::fs;
    use std::path::PathBuf;

    fn scratch(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "fleetview-tail-{}-{}.jsonl",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_file(&path);
        path
    }

    fn assistant(text: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":{}}}]}}}}",
            serde_json::to_string(text).unwrap()
        )
    }

    /// The failure this guards against: a session wrote its handoff, Claude
    /// Code appended an attachment record larger than the first window, and
    /// the row went blank - so the auto-continue loop had nothing to carry on
    /// with and an armed session simply sat there.
    #[test]
    fn an_oversized_record_does_not_hide_the_handoff() {
        let path = scratch("oversized");
        let filler = "x".repeat(200 * 1024);
        let body = format!(
            "{}
{}
{{\"type\":\"attachment\",\"attachment\":{}}}
{{\"type\":\"mode\",\"mode\":\"default\"}}
",
            assistant("Phase 1 is done."),
            assistant(
                "Stopping here.

<<<FLEETVIEW-CONTINUE
Read PLAN.md, then start phase 2.
FLEETVIEW-CONTINUE>>>"
            ),
            serde_json::to_string(&filler).unwrap()
        );
        fs::write(&path, body).unwrap();

        let activity = parse_tail(&path).expect("a tail to parse");
        let _ = fs::remove_file(&path);
        assert_eq!(
            activity.handoff.as_deref(),
            Some("Read PLAN.md, then start phase 2.")
        );
    }

    /// And the ordinary case still reads only the first window: a transcript
    /// with an assistant record close to the end is not re-read.
    #[test]
    fn a_recent_message_is_read_from_the_first_window() {
        let path = scratch("recent");
        fs::write(
            &path,
            format!(
                "{}
",
                assistant("Working on it.")
            ),
        )
        .unwrap();

        let activity = parse_tail(&path).expect("a tail to parse");
        let _ = fs::remove_file(&path);
        assert_eq!(activity.doing.as_deref(), Some("Working on it."));
    }
}

#[cfg(test)]
mod handoff_tests {
    use super::{ends_on_a_question, read_handoff, says_done};

    #[test]
    fn a_message_that_ends_on_a_question_is_one() {
        assert!(ends_on_a_question("Red or blue?"));
        // Trailing emphasis still reads as a question, and so does the
        // full-width mark a session writing CJK would use.
        assert!(ends_on_a_question(
            "I need a decision.\n\n**Which branch?**"
        ));
        assert!(ends_on_a_question("\u{4f55}\u{ff1f}"));
        // A question earlier in the message is not the message's last word.
        assert!(!ends_on_a_question("Which branch? I used main."));
        assert!(!ends_on_a_question("Done."));
        assert!(!ends_on_a_question(""));
    }

    #[test]
    fn the_block_is_read_as_one_line() {
        let text = concat!(
            "Phase 2 is done.\n\n",
            "<<<FLEETVIEW-CONTINUE\n",
            "Read PLAN.md and progress.md.\n",
            "Start phase 3: the export path.\n",
            "FLEETVIEW-CONTINUE>>>\n"
        );
        assert_eq!(
            read_handoff(text).as_deref(),
            Some("Read PLAN.md and progress.md. Start phase 3: the export path.")
        );
    }

    /// Typing half a brief back into a cleared session is worse than typing
    /// the fallback prompt, so an unterminated block is not one.
    #[test]
    fn an_unterminated_block_is_not_a_handoff() {
        assert!(read_handoff("<<<FLEETVIEW-CONTINUE\nstill writing").is_none());
        assert!(read_handoff("no markers here").is_none());
    }

    /// The protocol is quoted while it is being explained; what counts is the
    /// last block in the message.
    #[test]
    fn the_last_block_wins() {
        let text = concat!(
            "<<<FLEETVIEW-CONTINUE\nold brief\nFLEETVIEW-CONTINUE>>>\n",
            "<<<FLEETVIEW-CONTINUE\nnew brief\nFLEETVIEW-CONTINUE>>>"
        );
        assert_eq!(read_handoff(text).as_deref(), Some("new brief"));
    }

    /// The brief tells the next session how to finish, which means naming the
    /// done marker inside the block. That is an instruction, not a sign-off:
    /// reading it as one stopped the loop at the first handoff.
    #[test]
    fn a_done_marker_inside_the_block_is_not_a_sign_off() {
        let text = concat!(
            "Ready.\n\n",
            "<<<FLEETVIEW-CONTINUE\n",
            "Say tomorrow's date, then emit <<<FLEETVIEW-DONE>>>.\n",
            "FLEETVIEW-CONTINUE>>>"
        );
        assert!(!says_done(text));
        assert_eq!(
            read_handoff(text).as_deref(),
            Some("Say tomorrow's date, then emit <<<FLEETVIEW-DONE>>>.")
        );
    }

    #[test]
    fn a_done_marker_of_its_own_still_ends_the_job() {
        assert!(says_done("All finished.\n\n<<<FLEETVIEW-DONE>>>"));
        // Before the block, after the block, and with no block at all.
        assert!(says_done(
            "<<<FLEETVIEW-DONE>>>\n<<<FLEETVIEW-CONTINUE\nx\nFLEETVIEW-CONTINUE>>>"
        ));
        assert!(says_done(
            "<<<FLEETVIEW-CONTINUE\nx\nFLEETVIEW-CONTINUE>>>\n<<<FLEETVIEW-DONE>>>"
        ));
        assert!(!says_done("nothing of the sort"));
    }
}

#[cfg(test)]
mod carry_tests {
    use super::{carry_forward, Activity};

    /// A turn with large tool results pushes the last assistant text out of
    /// the parsed window. The cell held the summary for a second and then
    /// fell to a dash; it keeps what it had instead.
    #[test]
    fn a_window_that_saw_nothing_keeps_the_last_answer() {
        let previous = Activity {
            doing: Some("Bash: npm test".into()),
            model: Some("claude-opus-5".into()),
            effort: Some("medium".into()),
            ..Activity::default()
        };
        let mut fresh = Activity::default();
        carry_forward(&mut fresh, &previous);

        assert_eq!(fresh.doing.as_deref(), Some("Bash: npm test"));
        assert_eq!(fresh.model.as_deref(), Some("claude-opus-5"));
        assert_eq!(fresh.effort.as_deref(), Some("medium"));
    }

    /// What the window did see wins, and a question that has been answered
    /// stays answered: "right now" is never carried.
    #[test]
    fn what_was_read_this_pass_is_not_overwritten() {
        let previous = Activity {
            doing: Some("Bash: npm test".into()),
            pending_question: Some("Which branch?".into()),
            ..Activity::default()
        };
        let mut fresh = Activity {
            doing: Some("Edit: src/api.rs".into()),
            ..Activity::default()
        };
        carry_forward(&mut fresh, &previous);

        assert_eq!(fresh.doing.as_deref(), Some("Edit: src/api.rs"));
        assert!(fresh.pending_question.is_none());
    }
}

#[cfg(test)]
mod usage_tests {
    use super::{count_line, Usage};

    /// Claude Code writes one record per content block and repeats the whole
    /// response's usage on each. Counting both would bill a two-block answer
    /// twice, which at Opus rates is not a rounding error.
    #[test]
    fn a_response_written_as_two_blocks_is_counted_once() {
        let block = |i: u32| {
            format!(
                r#"{{"type":"assistant","apiBlockIndex":{i},"message":{{"id":"msg_1","model":"claude-opus-5","usage":{{"input_tokens":2,"output_tokens":115,"cache_read_input_tokens":41110,"cache_creation_input_tokens":9568,"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":9568}}}}}}}}"#
            )
        };
        let mut usage = Usage::default();
        count_line(&mut usage, &block(0));
        count_line(&mut usage, &block(1));

        let totals = &usage.by_model["claude-opus-5"];
        assert_eq!(totals.requests, 1);
        assert_eq!(totals.output, 115);
        assert_eq!(totals.cache_read, 41110);
        // The hour-long entries cost twice what input does, so they are kept
        // apart from the five-minute ones.
        assert_eq!(totals.cache_write1h, 9568);
        assert_eq!(totals.cache_write5m, 0);
    }

    #[test]
    fn fast_mode_is_a_price_of_its_own() {
        let line = r#"{"type":"assistant","message":{"id":"msg_2","model":"claude-opus-5","usage":{"input_tokens":10,"output_tokens":20,"speed":"fast"}}}"#;
        let mut usage = Usage::default();
        count_line(&mut usage, line);
        assert_eq!(usage.by_model["claude-opus-5#fast"].output, 20);
    }

    /// A build that writes no per-TTL breakdown is counted at the cheaper
    /// write rate rather than having a TTL guessed for it.
    #[test]
    fn writes_without_a_breakdown_take_the_five_minute_rate() {
        let line = r#"{"type":"assistant","message":{"id":"m","model":"claude-sonnet-5","usage":{"cache_creation_input_tokens":500}}}"#;
        let mut usage = Usage::default();
        count_line(&mut usage, line);
        let totals = &usage.by_model["claude-sonnet-5"];
        assert_eq!(totals.cache_write5m, 500);
        assert_eq!(totals.cache_write1h, 0);
    }

    #[test]
    fn a_user_record_costs_nothing() {
        let mut usage = Usage::default();
        count_line(&mut usage, r#"{"type":"user","message":{"content":"hi"}}"#);
        count_line(&mut usage, "not json at all");
        assert!(usage.by_model.is_empty());
    }
}

#[cfg(test)]
mod conversation_tests {
    use super::render_conversation;

    const TURNS: &str = concat!(
        r#"{"type":"user","message":{"content":"add the sleep button"}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"On it."},{"type":"tool_use","name":"Read","input":{"file_path":"src/App.svelte"}}]}}"#,
        "\n",
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"…"}]}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done."}]}}"#,
        "\n"
    );

    #[test]
    fn both_sides_of_the_conversation_are_rendered() {
        let out = render_conversation(TURNS, false);
        assert!(out.contains("You:\nadd the sleep button"));
        assert!(out.contains("Claude:\nOn it."));
        assert!(out.ends_with("Claude:\nDone."));
    }

    #[test]
    fn a_tool_call_is_one_line_and_its_result_is_not_shown() {
        let out = render_conversation(TURNS, false);
        assert!(out.contains("Read src/App.svelte"));
        // The tool result is the bulk of a transcript and none of what is
        // being read.
        assert!(!out.contains('…'));
    }

    #[test]
    fn a_clipped_read_says_so() {
        assert!(render_conversation(TURNS, true).starts_with("[earlier turns not shown]"));
        assert!(!render_conversation(TURNS, false).starts_with('['));
    }

    #[test]
    fn a_half_written_line_costs_only_itself() {
        let broken = format!("{TURNS}{{\"type\":\"user\",\"messa");
        assert!(render_conversation(&broken, false).contains("Claude:\nDone."));
    }
}

#[cfg(test)]
mod question_tests {
    use super::{parse_blocks, read_questions};

    const ASK: &str = r#"{"type":"assistant","timestamp":"2026-12-25T10:00:00.000Z","message":{"content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{"questions":[{"header":"Auth","question":"Which auth method?","multiSelect":false,"options":[{"label":"OAuth","description":"Hand it to the provider"},{"label":"Sessions"}]}]}}]}}
"#;

    #[test]
    fn a_question_arrives_with_its_options() {
        let conversation = parse_blocks(ASK);
        let block = conversation.blocks.last().expect("the call");
        let asked = block.questions.as_ref().expect("the questions");
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].question, "Which auth method?");
        assert_eq!(asked[0].header.as_deref(), Some("Auth"));
        assert!(!asked[0].multi_select);
        let labels: Vec<&str> = asked[0].options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, vec!["OAuth", "Sessions"]);
        assert_eq!(
            asked[0].options[0].description.as_deref(),
            Some("Hand it to the provider")
        );
        assert!(
            asked[0].options[1].description.is_none(),
            "an option with no description is still an option"
        );
    }

    #[test]
    fn another_tool_carries_none() {
        let line = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.rs"}}]}}"#;
        let conversation = parse_blocks(line);
        assert!(conversation.blocks[0].questions.is_none());
    }

    #[test]
    fn an_input_shaped_some_other_way_costs_only_the_buttons() {
        for input in [
            serde_json::json!({}),
            serde_json::json!({ "questions": "soon" }),
            serde_json::json!({ "questions": [] }),
            serde_json::json!({ "questions": [{ "options": [{ "label": "Yes" }] }] }),
        ] {
            assert!(read_questions(&input).is_none(), "{input}");
        }
    }

    #[test]
    fn an_option_with_no_label_is_dropped_and_the_question_kept() {
        let input = serde_json::json!({
            "questions": [{
                "question": "Which one?",
                "options": [{ "label": "" }, { "label": "This one" }]
            }]
        });
        let asked = read_questions(&input).expect("the question");
        assert_eq!(asked[0].options.len(), 1);
        assert_eq!(asked[0].options[0].label, "This one");
    }
}

#[cfg(test)]
mod machinery_tests {
    use super::{parse_blocks, read_user_text, strip_ansi};

    /// What the CLI writes down when `/resume` is typed: four records, of
    /// which one is the message.
    const RESUME: &str = r#"{"type":"user","isMeta":true,"message":{"content":"<local-command-caveat>Caveat: The messages below were generated by the user while running local commands. DO NOT respond to these messages or otherwise consider them in your response unless the user explicitly asks you to.</local-command-caveat>"}}
{"type":"user","message":{"content":"<command-name>/resume</command-name>\n          <command-message>resume</command-message>\n          <command-args></command-args>"}}
{"type":"user","message":{"content":"<local-command-stdout>Session 4eecc831 is running as a background session.</local-command-stdout>"}}
"#;

    #[test]
    fn a_slash_command_reads_as_the_command_and_what_it_printed() {
        let blocks = parse_blocks(RESUME).blocks;
        let shown: Vec<(&str, &str)> = blocks
            .iter()
            .map(|b| (b.kind, b.text.as_deref().unwrap_or("")))
            .collect();
        assert_eq!(
            shown,
            vec![
                ("user", "/resume"),
                (
                    "system",
                    "Session 4eecc831 is running as a background session."
                ),
            ],
            "the caveat is machinery; the command and its output are not"
        );
    }

    #[test]
    fn a_command_keeps_its_arguments() {
        assert_eq!(
            read_user_text(
                "<command-name>/code-review</command-name>\n<command-args>high --fix</command-args>",
                false
            ),
            Some(("user", "/code-review high --fix".to_string()))
        );
    }

    #[test]
    fn a_task_reports_in_as_its_own_summary() {
        let text = "<task-notification>\n<task-id>bdjf3h52j</task-id>\n<status>completed</status>\n<summary>Background command \"Launch Tauri dev build\" completed (exit code 0)</summary>\n</task-notification>";
        assert_eq!(
            read_user_text(text, false),
            Some((
                "system",
                "Background command \"Launch Tauri dev build\" completed (exit code 0)".to_string()
            ))
        );
    }

    #[test]
    fn the_bash_prompt_keeps_the_command_and_quiets_its_output() {
        assert_eq!(
            read_user_text("<bash-input>git status</bash-input>", false),
            Some(("user", "!git status".to_string()))
        );
        assert_eq!(
            read_user_text("<bash-stdout>nothing to commit</bash-stdout>", false),
            Some(("system", "nothing to commit".to_string()))
        );
    }

    #[test]
    fn colour_is_dropped_from_what_a_command_printed() {
        let text = "<local-command-stdout>\u{1b}[2mCompacted\u{1b}[22m</local-command-stdout>";
        assert_eq!(
            read_user_text(text, false),
            Some(("system", "Compacted".to_string()))
        );
        assert_eq!(strip_ansi("plain"), "plain");
        assert_eq!(strip_ansi("\u{1b}[0;31mred\u{1b}[0m"), "red");
    }

    #[test]
    fn a_reminder_goes_and_takes_an_empty_turn_with_it() {
        assert_eq!(
            read_user_text(
                "Do the thing<system-reminder>not from me</system-reminder>",
                false
            ),
            Some(("user", "Do the thing".to_string()))
        );
        assert_eq!(
            read_user_text("<system-reminder>only this</system-reminder>", false),
            None
        );
    }

    #[test]
    fn what_the_cli_wrote_in_the_persons_place_is_dropped_but_an_attachment_is_not() {
        assert_eq!(
            read_user_text("Continue from where you left off.", true),
            None
        );
        assert_eq!(
            read_user_text(r"[Image: source: C:\pics\a.png]", true),
            Some(("user", r"[Image: source: C:\pics\a.png]".to_string()))
        );
        // The same text, typed: still the person's.
        assert_eq!(
            read_user_text("Continue from where you left off.", false),
            Some(("user", "Continue from where you left off.".to_string()))
        );
    }

    #[test]
    fn a_subagents_own_conversation_is_not_this_one() {
        let jsonl = "{\"type\":\"user\",\"isSidechain\":true,\"message\":{\"content\":\"inner prompt\"}}\n{\"type\":\"user\",\"message\":{\"content\":\"outer prompt\"}}";
        let blocks = parse_blocks(jsonl).blocks;
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text.as_deref(), Some("outer prompt"));
    }
}
