//! User preferences, stored as one JSON file in FleetView's state directory.
//!
//! The shape is owned by the frontend: the panel is the only thing that reads
//! the fields, and a stored file from a newer build must not stop an older one
//! from starting. So this module moves an opaque string and only guarantees it
//! is valid JSON, which keeps a half-written file from being handed back as
//! preferences.

use std::fs;
use std::path::PathBuf;

const FILE: &str = "prefs.json";
/// Where builds up to 0.1 kept it.
const LEGACY: &str = ".fleetview.json";

pub fn path() -> Option<PathBuf> {
    crate::paths::state_file(FILE, LEGACY)
}

/// `None` when nothing is stored yet, or when what is stored cannot be parsed:
/// defaults are a better answer than an error on a corrupt file.
pub fn load() -> Option<String> {
    let text = fs::read_to_string(path()?).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?;
    Some(text)
}

/// Written through a temporary file in the same directory, so a crash mid-write
/// leaves the previous preferences intact rather than a truncated file.
pub fn save(json: &str) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(json).map_err(|e| format!("not valid JSON: {e}"))?;
    let target = path().ok_or_else(|| "no home directory".to_string())?;
    let temp = target.with_extension("json.tmp");
    fs::write(&temp, json).map_err(|e| e.to_string())?;
    fs::rename(&temp, &target).map_err(|e| e.to_string())
}
