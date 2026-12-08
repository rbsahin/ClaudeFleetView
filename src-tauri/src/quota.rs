//! Account rate-limit usage: how much of the 5-hour and 7-day allowance is
//! spent.
//!
//! Nothing here is measured. Two sources, freshest first:
//!
//! 1. `~/.claude/fleetview-quota.json`, written by the user's status line
//!    from the live `rate_limits` block the CLI hands it. Rewritten on every
//!    status-line render, so it is as current as the session is.
//! 2. `~/.claude.json`'s `cachedUsageUtilization`, the CLI's own cache. It is
//!    only refreshed when the CLI asks the API, which can be days apart — so
//!    it is a fallback, and the payload says the figures came from it.

use std::fs;
use std::path::PathBuf;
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

/// The last parse of each file, keyed by its mtime. `.claude.json` is ~100 KB
/// and the sampler ticks every two seconds; re-parsing an unchanged file that
/// often is pure waste.
type Cache = Mutex<Vec<(PathBuf, SystemTime, Quota)>>;
static CACHE: OnceLock<Cache> = OnceLock::new();

pub fn read() -> Quota {
    let Some(home) = home() else {
        return Quota::default();
    };
    let live = read_file(
        &home.join(".claude").join("fleetview-quota.json"),
        parse_live,
    );
    if live.source != Source::None {
        return live;
    }
    read_file(&home.join(".claude.json"), parse_cached)
}

fn read_file(path: &PathBuf, parse: fn(&Value) -> Quota) -> Quota {
    let Ok(stamp) = fs::metadata(path).and_then(|m| m.modified()) else {
        return Quota::default();
    };
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut cached = cache.lock().expect("quota cache poisoned");
    if let Some((_, _, quota)) = cached
        .iter()
        .find(|(p, seen, _)| p == path && *seen == stamp)
    {
        return quota.clone();
    }
    let quota = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|json| parse(&json))
        .unwrap_or_default();
    cached.retain(|(p, _, _)| p != path);
    cached.push((path.clone(), stamp, quota.clone()));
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

    #[test]
    fn missing_blocks_are_none() {
        let q = parse_cached(&serde_json::json!({}));
        assert!(q.five_hour.is_none() && q.seven_day.is_none() && q.source == Source::None);
    }
}
