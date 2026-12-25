//! Account rate-limit usage: how much of the 5-hour and 7-day allowance is
//! spent.
//!
//! Nothing here is measured. Two sources, freshest first:
//!
//! 1. `<config>/fleetview-quota.json`, written by the user's status line
//!    from the live `rate_limits` block the CLI hands it. Rewritten on every
//!    status-line render, so it is as current as the session is.
//! 2. `.claude.json`'s `cachedUsageUtilization`, the CLI's own cache. It is
//!    only refreshed when the CLI asks the API, which can be days apart — so
//!    it is a fallback, and the payload says the figures came from it.
//!
//! Both are read relative to a *configuration directory* rather than a fixed
//! path, because a machine can hold more than one Claude account and each one
//! keeps its own (see [`config_dir`]). The preferences name them; a file that
//! names none asks for the single directory the CLI would use itself, which
//! is what every build before this one read.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::Serialize;
use serde_json::Value;

/// One window's usage, as a percentage of the allowance.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// 0–100.
    pub pct: f32,
    /// Unix ms. Absent from the cached source, which carries a timestamp this
    /// crate has no date parser for.
    pub resets_at: Option<i64>,
}

/// Where the figures came from, so the UI can mark the stale source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The status line's dump: live.
    Live,
    /// The CLI's own cache: as old as its last API call.
    Cache,
    None,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    /// Unix ms the figures were written, not read.
    pub fetched_at: Option<i64>,
    pub source: Source,
}

impl Default for Quota {
    fn default() -> Self {
        Quota {
            five_hour: None,
            seven_day: None,
            fetched_at: None,
            source: Source::None,
        }
    }
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// Ceiling on how many accounts are read. Each one costs up to three file
/// stats per sample tick, and a preferences file naming fifty is a mistake
/// rather than a fleet.
pub const ACCOUNTS_MAX: usize = 8;

/// The id the single, unnamed account carries, so the payload has a key even
/// when the user has never opened the accounts settings.
pub const DEFAULT_ID: &str = "default";

/// One account to read the allowance of.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    /// Stable across restarts: the panel keys its rows on it.
    pub id: String,
    /// What to call it in the header. Empty for the default account, which
    /// needs no name while it is the only one.
    pub label: String,
    /// The configuration directory, when the preferences name one. `None`
    /// asks for whatever directory the CLI itself would use — see
    /// [`config_dir`].
    pub config_dir: Option<String>,
}

impl Account {
    fn default_account() -> Self {
        Account {
            id: DEFAULT_ID.to_string(),
            label: String::new(),
            config_dir: None,
        }
    }
}

/// The accounts as the stored preferences name them.
///
/// The frontend owns the shape of `prefs.json` (see [`crate::prefs`]), so this
/// is parsed permissively out of it: an entry that is not an object, or that
/// carries no id, is dropped on its own rather than costing the list. An empty
/// or absent list means the one default account, which is exactly what every
/// build before this one read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accounts(Vec<Account>);

impl Default for Accounts {
    fn default() -> Self {
        Accounts(vec![Account::default_account()])
    }
}

impl Accounts {
    pub fn parse(json: &str) -> Self {
        let Ok(root) = serde_json::from_str::<Value>(json) else {
            return Self::default();
        };
        let Some(list) = root.get("accounts").and_then(|v| v.as_array()) else {
            return Self::default();
        };
        let mut out: Vec<Account> = Vec::new();
        for entry in list {
            if out.len() == ACCOUNTS_MAX {
                break;
            }
            let Some(id) = entry.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let id = id.trim();
            // Two rows under one id would draw one gauge and silently drop
            // the other; the second is the one the user can still remove.
            if id.is_empty() || out.iter().any(|a| a.id == id) {
                continue;
            }
            let dir = entry
                .get("configDir")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(str::to_string);
            out.push(Account {
                id: id.to_string(),
                label: entry
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                config_dir: dir,
            });
        }
        if out.is_empty() {
            return Self::default();
        }
        Accounts(out)
    }

    /// Read at startup, and again whenever the panel saves — the file is the
    /// frontend's, and polling it on every sample tick would be a disk read
    /// every two seconds for a value that changes twice a year.
    pub fn from_stored() -> Self {
        crate::prefs::load()
            .map(|json| Self::parse(&json))
            .unwrap_or_default()
    }

    pub fn all(&self) -> &[Account] {
        &self.0
    }
}

/// One account's usage, with the name to show it under.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuota {
    pub id: String,
    pub label: String,
    pub quota: Quota,
}

/// Claude's own configuration directory for one account.
///
/// `over` is the directory the preferences name for it. Failing that,
/// `CLAUDE_CONFIG_DIR` — which is how the CLI itself is pointed at a
/// directory of its own, so a machine set up that way is read correctly
/// without naming anything twice — and failing that `~/.claude`.
///
/// Only the allowance is resolved this way so far. The session list still
/// reads `~/.claude/sessions` (see [`crate::registry::claude_home`]); moving
/// that to be per-account is the second half of this feature and a far larger
/// change, because every session row then needs to say which account it
/// belongs to.
pub fn config_dir(over: Option<&str>) -> Option<PathBuf> {
    if let Some(dir) = over.map(str::trim).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
    {
        return Some(PathBuf::from(dir));
    }
    home().map(|h| h.join(".claude"))
}

/// The last parse of each file, keyed by its mtime. `.claude.json` is ~100 KB
/// and the sampler ticks every two seconds; re-parsing an unchanged file that
/// often is pure waste.
type Cache = Mutex<Vec<(PathBuf, SystemTime, Quota)>>;
static CACHE: OnceLock<Cache> = OnceLock::new();

/// Every account's figures, in the order the preferences list them.
///
/// A directory that cannot be read yields that account's default — no
/// figures, source `none` — and never costs the others theirs: one account
/// signed out is one gauge showing a dash.
pub fn read_all(accounts: &Accounts) -> Vec<AccountQuota> {
    accounts
        .all()
        .iter()
        .map(|a| AccountQuota {
            id: a.id.clone(),
            label: a.label.clone(),
            quota: config_dir(a.config_dir.as_deref())
                .map(|dir| read(&dir))
                .unwrap_or_default(),
        })
        .collect()
}

/// One configuration directory's figures: the live dump if the status line has
/// left one, else the CLI's cache.
pub fn read(dir: &Path) -> Quota {
    let live = read_file(&dir.join("fleetview-quota.json"), parse_live);
    if live.source != Source::None {
        return live;
    }
    for path in cached_paths(dir) {
        let cached = read_file(&path, parse_cached);
        if cached.source != Source::None {
            return cached;
        }
    }
    Quota::default()
}

/// Where `.claude.json` is: inside the configuration directory when the CLI
/// was pointed at one of its own, and beside it in a default install, where
/// the directory is `~/.claude` and the file is `~/.claude.json`. Both are
/// tried, the nearer one first.
fn cached_paths(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.join(".claude.json")];
    if let Some(parent) = dir.parent() {
        out.push(parent.join(".claude.json"));
    }
    out
}

/// One file's figures, re-parsed only when its mtime has moved.
///
/// Only a parse that yielded figures is remembered, and a read that yields
/// none falls back to the last one that did. Both halves matter on Windows,
/// where these files are rewritten underneath the sampler: the status line
/// replaces its dump by rename, and the CLI rewrites a 150 KB `.claude.json`
/// in place. A tick that lands inside either one sees a denied open or half a
/// document, and the old code both answered that tick with "no figures"
/// *and* pinned that answer to the mtime it had just read — so the gauges
/// could fall to a dash and stay there until the file changed again, which
/// for the cached file can be hours. A transient failure now costs nothing
/// but its own tick.
fn read_file(path: &Path, parse: fn(&Value) -> Quota) -> Quota {
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut cached = cache.lock().expect("quota cache poisoned");
    let last_good = |cached: &Vec<(PathBuf, SystemTime, Quota)>| {
        cached
            .iter()
            .find(|(p, _, _)| p == path)
            .map(|(_, _, q)| q.clone())
            .unwrap_or_default()
    };
    let stamp = match fs::metadata(path).and_then(|m| m.modified()) {
        Ok(stamp) => stamp,
        // A file that is genuinely not there is an answer: the dump has never
        // been written, or the hook writing it was removed, and the next
        // source down is the one to use. Any other error — a share violation
        // from the rename replacing it, a lock, a transient denial — is this
        // tick failing to read a file that exists.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            cached.retain(|(p, _, _)| p != path);
            return Quota::default();
        }
        Err(_) => return last_good(&cached),
    };
    if let Some((_, _, quota)) = cached
        .iter()
        .find(|(p, seen, _)| p == path && *seen == stamp)
    {
        return quota.clone();
    }
    let parsed = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|json| parse(&json))
        .filter(|quota| quota.source != Source::None);
    let Some(quota) = parsed else {
        return last_good(&cached);
    };
    cached.retain(|(p, _, _)| p != path);
    cached.push((path.to_path_buf(), stamp, quota.clone()));
    quota
}

/// The status line's dump: `rate_limits`, as the CLI hands it, with the write
/// time beside it.
fn parse_live(json: &Value) -> Quota {
    let limits = &json["rateLimits"];
    let five = live_limit(&limits["five_hour"]);
    let seven = live_limit(&limits["seven_day"]).or_else(|| live_limit(&limits["weekly"]));
    if five.is_none() && seven.is_none() {
        return Quota::default();
    }
    Quota {
        five_hour: five,
        seven_day: seven,
        fetched_at: json["writtenAt"].as_i64(),
        source: Source::Live,
    }
}

/// `used_percentage` is what the live block carries; `utilization` covers the
/// shape the cached block uses, in case the CLI ever hands the status line
/// that one instead.
fn live_limit(node: &Value) -> Option<Limit> {
    let pct = node["used_percentage"]
        .as_f64()
        .or_else(|| node["utilization_precise"].as_f64())
        .or_else(|| node["utilization"].as_f64())?;
    Some(Limit {
        pct: pct.clamp(0.0, 100.0) as f32,
        // Unix seconds in this block; the UI works in milliseconds.
        resets_at: node["resets_at"].as_i64().map(|s| s * 1000),
    })
}

fn parse_cached(json: &Value) -> Quota {
    let root = &json["cachedUsageUtilization"];
    let util = &root["utilization"];
    let five = cached_limit(&util["five_hour"]);
    let seven = cached_limit(&util["seven_day"]);
    if five.is_none() && seven.is_none() {
        return Quota::default();
    }
    Quota {
        five_hour: five,
        seven_day: seven,
        fetched_at: root["fetchedAtMs"].as_i64(),
        source: Source::Cache,
    }
}

fn cached_limit(node: &Value) -> Option<Limit> {
    let pct = node["utilization_precise"]
        .as_f64()
        .or_else(|| node["utilization"].as_f64())?;
    Some(Limit {
        pct: pct.clamp(0.0, 100.0) as f32,
        // `resets_at` here is ISO 8601; left to the UI's sense of time rather
        // than parsed with a hand-rolled calendar.
        resets_at: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn live_dump_wins_and_carries_reset_in_ms() {
        let json: Value = serde_json::from_str(
            r#"{"writtenAt":1796717129730,"rateLimits":{
                 "five_hour":{"used_percentage":51,"resets_at":1796728200},
                 "seven_day":{"used_percentage":25,"resets_at":1797055200}}}"#,
        )
        .unwrap();
        let q = parse_live(&json);
        assert_eq!(q.source, Source::Live);
        assert_eq!(q.fetched_at, Some(1796717129730));
        assert_eq!(q.five_hour.unwrap().resets_at, Some(1796728200000));
        assert!((q.seven_day.unwrap().pct - 25.0).abs() < 1e-6);
    }

    /// A status line that has not run yet, or a CLI that hands it no limits,
    /// leaves nothing behind — and must not shadow the cached source.
    #[test]
    fn empty_live_dump_is_no_source() {
        assert_eq!(parse_live(&serde_json::json!({})).source, Source::None);
        assert_eq!(
            parse_live(&serde_json::json!({"writtenAt": 1, "rateLimits": {}})).source,
            Source::None
        );
    }

    #[test]
    fn cached_block_reads_both_windows() {
        let json: Value = serde_json::from_str(
            r#"{"cachedUsageUtilization":{"fetchedAtMs":17,"utilization":{
                 "five_hour":{"utilization":3,"utilization_precise":3.4,
                              "resets_at":"2026-12-02T11:40:00Z"},
                 "seven_day":{"utilization":26,"utilization_precise":26.0}}}}"#,
        )
        .unwrap();
        let q = parse_cached(&json);
        assert_eq!(q.source, Source::Cache);
        assert_eq!(q.fetched_at, Some(17));
        let five = q.five_hour.unwrap();
        assert!((five.pct - 3.4).abs() < 1e-6);
        assert_eq!(five.resets_at, None);
    }

    /// A directory of this test's own, so the real `~/.claude` is never what
    /// decides whether these pass.
    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-quota-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    const LIVE: &str = r#"{"writtenAt":1796717129730,"rateLimits":{
         "five_hour":{"used_percentage":51,"resets_at":1796728200},
         "seven_day":{"used_percentage":25,"resets_at":1797055200}}}"#;
    const CACHED: &str = r#"{"cachedUsageUtilization":{"fetchedAtMs":17,
         "utilization":{"five_hour":{"utilization_precise":3.4},
                        "seven_day":{"utilization_precise":26.0}}}}"#;

    /// The whole point of the parameterisation: two accounts, two directories,
    /// two different figures, read in one pass.
    #[test]
    fn each_account_is_read_from_its_own_directory() {
        let root = scratch("per-account");
        let one = root.join("one");
        let two = root.join("two");
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        fs::write(one.join("fleetview-quota.json"), LIVE).unwrap();
        fs::write(two.join(".claude.json"), CACHED).unwrap();

        let accounts = Accounts(vec![
            Account {
                id: "a".into(),
                label: "work".into(),
                config_dir: Some(one.display().to_string()),
            },
            Account {
                id: "b".into(),
                label: "personal".into(),
                config_dir: Some(two.display().to_string()),
            },
        ]);
        let read = read_all(&accounts);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].id, "a");
        assert_eq!(read[0].label, "work");
        assert_eq!(read[0].quota.source, Source::Live);
        assert!((read[0].quota.five_hour.as_ref().unwrap().pct - 51.0).abs() < 1e-6);
        assert_eq!(read[1].quota.source, Source::Cache);
        assert!((read[1].quota.five_hour.as_ref().unwrap().pct - 3.4).abs() < 1e-6);

        let _ = fs::remove_dir_all(&root);
    }

    /// One account signed out, or pointed at a directory that is not there, is
    /// one gauge showing a dash — not a header with no figures in it.
    #[test]
    fn an_unreadable_directory_does_not_cost_the_others() {
        let root = scratch("unreadable");
        let good = root.join("good");
        fs::create_dir_all(&good).unwrap();
        fs::write(good.join("fleetview-quota.json"), LIVE).unwrap();

        let accounts = Accounts(vec![
            Account {
                id: "gone".into(),
                label: String::new(),
                config_dir: Some(root.join("not-here").display().to_string()),
            },
            Account {
                id: "good".into(),
                label: String::new(),
                config_dir: Some(good.display().to_string()),
            },
        ]);
        let read = read_all(&accounts);
        assert_eq!(read[0].quota.source, Source::None);
        assert!(read[0].quota.five_hour.is_none());
        assert_eq!(read[1].quota.source, Source::Live);

        let _ = fs::remove_dir_all(&root);
    }

    /// `.claude.json` lives beside the directory in a default install, so the
    /// parent is tried too — that is what keeps `~/.claude` + `~/.claude.json`
    /// reading as it did before this was parameterised.
    #[test]
    fn the_cached_file_is_found_beside_the_directory_too() {
        let root = scratch("beside");
        let config = root.join(".claude");
        fs::create_dir_all(&config).unwrap();
        fs::write(root.join(".claude.json"), CACHED).unwrap();

        let q = read(&config);
        assert_eq!(q.source, Source::Cache);
        assert_eq!(q.fetched_at, Some(17));

        let _ = fs::remove_dir_all(&root);
    }

    /// The dash this is here to prevent: a file that is there but cannot be
    /// read this tick — half-written, or locked by the writer — keeps the
    /// figures it last gave, rather than reporting none and pinning that to
    /// the mtime it just read.
    #[test]
    fn an_unparseable_rewrite_keeps_the_last_good_figures() {
        let root = scratch("half-written");
        let path = root.join("fleetview-quota.json");
        fs::write(&path, LIVE).unwrap();
        assert_eq!(read_file(&path, parse_live).source, Source::Live);

        // What a reader sees inside a non-atomic rewrite. The mtime moves, so
        // this is not the cache answering — it is the failure being survived.
        fs::write(&path, r#"{"writtenAt":1796717129730,"rateLi"#).unwrap();
        let q = read_file(&path, parse_live);
        assert_eq!(q.source, Source::Live);
        assert!((q.five_hour.unwrap().pct - 51.0).abs() < 1e-6);
        // And the figures are still stamped with when they were written, so
        // the header fades them rather than presenting them as current.
        assert_eq!(q.fetched_at, Some(1796717129730));

        // A file that is genuinely gone is an answer, not a failure: the next
        // source down has to get its turn.
        fs::remove_file(&path).unwrap();
        assert_eq!(read_file(&path, parse_live).source, Source::None);

        let _ = fs::remove_dir_all(&root);
    }

    /// Same again one level up: the dump going unreadable must not stop the
    /// cached file from being consulted.
    #[test]
    fn a_vanished_dump_falls_through_to_the_cache() {
        let root = scratch("fall-through");
        let live = root.join("fleetview-quota.json");
        fs::write(&live, LIVE).unwrap();
        fs::write(root.join(".claude.json"), CACHED).unwrap();
        assert_eq!(read(&root).source, Source::Live);

        fs::remove_file(&live).unwrap();
        assert_eq!(read(&root).source, Source::Cache);

        let _ = fs::remove_dir_all(&root);
    }

    /// The live dump still wins over the cache when both are there, whichever
    /// directory they are in.
    #[test]
    fn live_beats_cache_within_one_directory() {
        let root = scratch("both");
        fs::write(root.join("fleetview-quota.json"), LIVE).unwrap();
        fs::write(root.join(".claude.json"), CACHED).unwrap();

        assert_eq!(read(&root).source, Source::Live);

        let _ = fs::remove_dir_all(&root);
    }

    /// Backwards compatibility, in one assertion: a file from any older build
    /// — and a file that has never been written — asks for the one directory
    /// the CLI would use itself.
    #[test]
    fn no_accounts_block_means_one_default_account() {
        for json in [
            "{}",
            r#"{"accounts":[]}"#,
            r#"{"accounts":"nonsense"}"#,
            "not json",
        ] {
            let accounts = Accounts::parse(json);
            assert_eq!(accounts.all().len(), 1, "{json}");
            assert_eq!(accounts.all()[0].id, DEFAULT_ID);
            assert_eq!(accounts.all()[0].config_dir, None);
        }
    }

    #[test]
    fn stored_accounts_are_read_field_by_field() {
        let accounts = Accounts::parse(
            r#"{"accounts":[
                 {"id":"a","label":" work ","configDir":" D:/accounts/work "},
                 {"id":"b"},
                 {"id":"c","label":7,"configDir":12},
                 {"id":"a","label":"duplicate"},
                 {"label":"no id"},
                 "nonsense",
                 {"id":"   "}]}"#,
        );
        let all = accounts.all();
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0].label, "work");
        assert_eq!(all[0].config_dir.as_deref(), Some("D:/accounts/work"));
        // A missing label is not a missing account: the id is what identifies
        // it, and the header falls back to showing that.
        assert_eq!(all[1].id, "b");
        assert_eq!(all[1].label, "");
        assert_eq!(all[1].config_dir, None);
        // A field whose type has changed costs that field alone.
        assert_eq!(all[2].id, "c");
        assert_eq!(all[2].label, "");
        assert_eq!(all[2].config_dir, None);
    }

    #[test]
    fn the_account_list_is_capped() {
        let entries: Vec<String> = (0..ACCOUNTS_MAX + 5)
            .map(|i| format!(r#"{{"id":"a{i}"}}"#))
            .collect();
        let json = format!(r#"{{"accounts":[{}]}}"#, entries.join(","));
        assert_eq!(Accounts::parse(&json).all().len(), ACCOUNTS_MAX);
    }

    /// An account that names no directory of its own follows the CLI's own
    /// environment variable, so a machine already set up that way needs no
    /// second answer here.
    #[test]
    fn config_dir_prefers_the_account_then_the_environment() {
        assert_eq!(
            config_dir(Some(" D:/named ")),
            Some(PathBuf::from("D:/named"))
        );
        // Set and read in one test: the variable is process-wide, and two
        // tests touching it would race.
        let key = "CLAUDE_CONFIG_DIR";
        let before = std::env::var_os(key);
        std::env::set_var(key, " D:/from-env ");
        assert_eq!(config_dir(None), Some(PathBuf::from("D:/from-env")));
        assert_eq!(
            config_dir(Some("D:/named")),
            Some(PathBuf::from("D:/named")),
            "an account's own directory still wins"
        );
        std::env::set_var(key, "");
        assert_eq!(
            config_dir(None),
            home().map(|h| h.join(".claude")),
            "an empty variable is not a directory"
        );
        match before {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }

    #[test]
    fn missing_blocks_are_none() {
        let q = parse_cached(&serde_json::json!({}));
        assert!(q.five_hour.is_none() && q.seven_day.is_none() && q.source == Source::None);
    }
}
