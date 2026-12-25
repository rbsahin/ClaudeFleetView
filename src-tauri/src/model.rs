//! The canonical session shape shared with the UI.
//!
//! Every field that comes from a file Claude Code writes is optional or has a
//! default: the on-disk shapes are not a documented API, so a missing or
//! renamed field must degrade a column, never break the list.

use serde::{Deserialize, Serialize};

use crate::git::GitStatus;
use crate::transcript::{Context, Usage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Working,
    Idle,
    /// Stopped on something only a person can answer: a question, or a tool
    /// call held up by an approval prompt. The two were separate states once;
    /// the split cost a reader a distinction they never acted on differently,
    /// and it asked the panel to be sure which of the two it was looking at
    /// when the evidence on disk cannot tell them apart.
    NeedsYou,
    /// Stopped on purpose and kept in the list: no process, no memory, no
    /// client on the daemon, but the conversation is one click from running
    /// again. Never read from a registry record — nothing writes it but the
    /// sleeping store.
    Asleep,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    /// Started by FleetView, so it can be driven.
    Attached,
    /// Started elsewhere, so it is read-only.
    Observed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Terminal,
    VsCode,
    JetBrains,
    FleetView,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub session_id: String,
    pub pid: u32,
    /// Windows FILETIME of the process, as the registry recorded it. Guards
    /// against a recycled pid being read as a live session.
    pub proc_start: Option<String>,

    pub name: String,
    pub cwd: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    /// What the repository has that is not saved anywhere yet. Absent when
    /// the session is not in a repository, or git could not be read.
    pub git: Option<GitStatus>,
    pub version: Option<String>,

    pub state: SessionState,
    /// The registry's own status string, kept verbatim. An unrecognised value
    /// is shown as-is rather than hidden.
    pub raw_status: Option<String>,
    pub state_since: Option<i64>,
    pub ownership: Ownership,
    pub source: Source,
    /// The registry's own `kind` ("interactive", "bg", …), kept verbatim: the
    /// Manage controls only apply to a background session.
    pub kind: Option<String>,
    /// The short id `claude attach|logs|stop|rm` take. Present only for a
    /// background session — an interactive one has nothing to address.
    pub job_id: Option<String>,
    /// The session is bridged to Remote Control, so it can also be driven
    /// from claude.ai.
    pub remote: bool,

    /// Everything below comes from the transcript, and is absent when the
    /// transcript cannot be found or read.
    pub context: Option<Context>,
    pub model: Option<String>,
    /// Reasoning effort, from the transcript. Absent for a session whose
    /// transcript does not record it.
    pub effort: Option<String>,
    /// Everything the session has spent so far, per model. Absent until at
    /// least one response has been counted.
    pub usage: Option<Usage>,
    /// Templated summary of the current tool call — no model is asked.
    pub doing: Option<String>,
    pub last_user_message: Option<String>,
    pub pending_question: Option<String>,
    /// The session's turn ended on a question asked in prose, rather than
    /// through `AskUserQuestion`. It is waiting on a person just the same.
    pub asked_question: bool,
    /// The brief the session left for its own next run, when it is running
    /// under FleetView's auto-continue protocol.
    pub handoff: Option<String>,
    /// And its report that the whole job is finished.
    pub handoff_done: bool,

    pub started_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub last_activity_at: Option<i64>,
}

/// One `~/.claude/sessions/<pid>.json` record, read permissively.
///
/// Every field is optional and every field is read through `flex`, so a
/// missing, null, or retyped value costs that one field and nothing else. An
/// unrecognised field is ignored: the CLI is free to add them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RegistryRecord {
    #[serde(deserialize_with = "flex::as_u32")]
    pub pid: Option<u32>,
    #[serde(deserialize_with = "flex::as_string")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub cwd: Option<String>,
    #[serde(deserialize_with = "flex::as_i64")]
    pub started_at: Option<i64>,
    #[serde(deserialize_with = "flex::as_string")]
    pub proc_start: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub version: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub entrypoint: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub name: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub status: Option<String>,
    #[serde(deserialize_with = "flex::as_string")]
    pub job_id: Option<String>,
    #[serde(deserialize_with = "flex::as_i64")]
    pub updated_at: Option<i64>,
    #[serde(deserialize_with = "flex::as_i64")]
    pub status_updated_at: Option<i64>,
    /// Written once the session has registered with Remote Control.
    #[serde(deserialize_with = "flex::as_string")]
    pub bridge_session_id: Option<String>,
}

/// Readers that take a field in whatever shape the file carries it.
///
/// None of these on-disk shapes is a documented API. A field that is a number
/// today can be written as a string tomorrow, and plain `Option<u32>` makes
/// serde reject the *whole record* over one retyped field — the session would
/// drop out of the panel entirely. Degrading that one field to `None` is the
/// behaviour the rest of this module promises.
mod flex {
    use serde::{Deserialize, Deserializer};
    use serde_json::Value;

    fn raw<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
        Option::<Value>::deserialize(d)
    }

    pub fn as_u32<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
        Ok(match raw(d)? {
            Some(Value::Number(n)) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
            Some(Value::String(s)) => s.trim().parse().ok(),
            _ => None,
        })
    }

    /// Epoch milliseconds. A JSON writer that has been through a float — and
    /// most have — can render these with a fractional part.
    pub fn as_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
        fn trunc(f: f64) -> Option<i64> {
            f.is_finite().then(|| f.trunc() as i64)
        }
        Ok(match raw(d)? {
            Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().and_then(trunc)),
            Some(Value::String(s)) => {
                let s = s.trim();
                s.parse::<i64>()
                    .ok()
                    .or_else(|| s.parse::<f64>().ok().and_then(trunc))
            }
            _ => None,
        })
    }

    /// Text fields are shown to a person, so a number or a flag is worth
    /// rendering rather than dropping.
    pub fn as_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        Ok(match raw(d)? {
            Some(Value::String(s)) => Some(s),
            Some(Value::Number(n)) => Some(n.to_string()),
            Some(Value::Bool(b)) => Some(b.to_string()),
            _ => None,
        })
    }
}

impl SessionState {
    /// Maps the registry's status string onto a displayable state.
    ///
    /// Matching is substring-based on purpose: new status values are likelier
    /// to extend the existing words than to replace them.
    pub fn from_raw(status: Option<&str>) -> Self {
        let Some(raw) = status else {
            return SessionState::Unknown;
        };
        let s = raw.to_ascii_lowercase();
        // `blocked` is what a background session reports while it sits on a
        // prompt it cannot answer itself; from the panel's side that is the
        // same thing as waiting on you, and so is an approval prompt.
        if s.contains("permission")
            || s.contains("approval")
            || s.contains("question")
            || s.contains("waiting")
            || s.contains("input")
            || s.contains("blocked")
        {
            SessionState::NeedsYou
        } else if s.contains("busy") || s.contains("running") || s.contains("work") {
            SessionState::Working
        } else if s.contains("idle") || s.contains("ready") {
            SessionState::Idle
        } else {
            SessionState::Unknown
        }
    }
}

impl Source {
    pub fn classify(kind: Option<&str>, entrypoint: Option<&str>) -> Self {
        let hay = format!(
            "{} {}",
            kind.unwrap_or("").to_ascii_lowercase(),
            entrypoint.unwrap_or("").to_ascii_lowercase()
        );
        // The product's own name contains "code", so a plain terminal session
        // reporting `claude-code` would be read as an editor. Drop the name
        // before looking for one.
        let hay = hay
            .replace("claude-code", " ")
            .replace("claude code", " ")
            .replace("claudecode", " ");
        if hay.contains("jetbrains") || hay.contains("intellij") || hay.contains("idea") {
            Source::JetBrains
        // "ide" with nothing more specific attached is VS Code far more often
        // than not, and the column says so rather than saying nothing.
        } else if hay.contains("vscode")
            || hay.contains("vs-code")
            || hay.contains("code")
            || hay.contains("ide")
        {
            Source::VsCode
        } else if hay.contains("cli") || hay.contains("interactive") {
            Source::Terminal
        } else {
            Source::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RegistryRecord, SessionState, Source};

    #[test]
    fn blocked_counts_as_needing_you() {
        assert_eq!(
            SessionState::from_raw(Some("blocked")),
            SessionState::NeedsYou
        );
    }

    #[test]
    fn an_unseen_status_is_not_guessed_at() {
        assert_eq!(
            SessionState::from_raw(Some("compacting")),
            SessionState::Unknown
        );
        assert_eq!(SessionState::from_raw(None), SessionState::Unknown);
    }

    #[test]
    fn a_record_survives_a_field_that_changed_type() {
        // One retyped field used to take the whole record down with it, and
        // with it the session's row.
        let rec: RegistryRecord = serde_json::from_str(
            r#"{
                "pid": "4312",
                "sessionId": "abc-123",
                "startedAt": "1704067200000",
                "updatedAt": 1704067200000.0,
                "name": 7,
                "procStart": 133485408000000000
            }"#,
        )
        .expect("a retyped field is not a parse error");

        assert_eq!(rec.pid, Some(4312));
        assert_eq!(rec.started_at, Some(1_704_067_200_000));
        assert_eq!(rec.updated_at, Some(1_704_067_200_000));
        assert_eq!(rec.name.as_deref(), Some("7"));
        assert_eq!(rec.proc_start.as_deref(), Some("133485408000000000"));
    }

    #[test]
    fn a_field_that_cannot_be_read_costs_only_itself() {
        let rec: RegistryRecord = serde_json::from_str(
            r#"{
                "pid": 4312,
                "sessionId": "abc-123",
                "cwd": ["C:\\repo"],
                "status": {"state": "busy"},
                "startedAt": null,
                "jobId": true
            }"#,
        )
        .expect("an unreadable field is not a parse error");

        assert_eq!(rec.pid, Some(4312), "the identity still arrives");
        assert_eq!(rec.session_id.as_deref(), Some("abc-123"));
        assert_eq!(rec.cwd, None, "an array is no path");
        assert_eq!(rec.status, None, "an object is no status");
        assert_eq!(rec.started_at, None);
        assert_eq!(rec.job_id.as_deref(), Some("true"));
    }

    #[test]
    fn an_empty_record_and_an_unknown_field_both_parse() {
        let empty: RegistryRecord = serde_json::from_str("{}").expect("every field is optional");
        assert_eq!(empty.pid, None);
        assert_eq!(empty.session_id, None);

        // The CLI is free to add fields; reading one record must not depend on
        // knowing all of them.
        let extended: RegistryRecord =
            serde_json::from_str(r#"{"pid": 9, "somethingNew": {"a": [1, 2]}}"#)
                .expect("an unknown field is ignored");
        assert_eq!(extended.pid, Some(9));
    }

    #[test]
    fn a_pid_too_large_for_the_field_is_dropped_not_wrapped() {
        let rec: RegistryRecord =
            serde_json::from_str(r#"{"pid": 99999999999, "sessionId": "x"}"#).unwrap();
        // Truncating would name some other, live process.
        assert_eq!(rec.pid, None);
    }

    #[test]
    fn the_clis_own_name_is_not_read_as_an_editor() {
        // "claude-code" contains "code". Matching that as VS Code mislabelled
        // every plain terminal session.
        assert_eq!(
            Source::classify(Some("interactive"), Some("claude-code")),
            Source::Terminal
        );
        assert_eq!(
            Source::classify(Some("bg"), Some("claude code cli")),
            Source::Terminal
        );
    }

    #[test]
    fn an_editor_is_still_recognised_by_either_field() {
        assert_eq!(Source::classify(None, Some("vscode")), Source::VsCode);
        assert_eq!(
            Source::classify(Some("vs-code-extension"), None),
            Source::VsCode
        );
        assert_eq!(Source::classify(Some("ide"), None), Source::VsCode);
        assert_eq!(
            Source::classify(None, Some("jetbrains-plugin")),
            Source::JetBrains
        );
        assert_eq!(Source::classify(Some("IntelliJ"), None), Source::JetBrains);
    }

    #[test]
    fn an_unrecognised_source_is_not_guessed_at() {
        assert_eq!(Source::classify(None, None), Source::Unknown);
        assert_eq!(Source::classify(Some(""), Some("")), Source::Unknown);
        assert_eq!(Source::classify(None, Some("zed")), Source::Unknown);
    }
}
