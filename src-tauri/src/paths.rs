//! Where FleetView keeps the state of its own.
//!
//! One directory under the platform's local application data, rather than a
//! handful of dotfiles in the user's home: three files were there, and a
//! panel's cache has no business sitting next to a person's documents.
//!
//! An older build wrote those dotfiles, so each one is moved across the first
//! time it is asked for. The usage cache in particular is worth carrying: it
//! holds token totals that cannot be recounted once the transcripts behind
//! them have been trimmed.

use std::fs;
use std::path::{Path, PathBuf};

const DIR: &str = "fleetview";

/// The state directory, created if it is not there yet. `None` when the
/// platform will not say where local application data lives, or when the
/// directory cannot be created — every caller treats that as "no state file",
/// which is the same answer a first run gives.
pub fn state_dir() -> Option<PathBuf> {
    let dir = dirs::data_local_dir()?.join(DIR);
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The path to one state file, migrating `~/<legacy>` onto it if that is where
/// this installation's copy still is.
pub fn state_file(name: &str, legacy: &str) -> Option<PathBuf> {
    let dir = state_dir()?;
    let old = dirs::home_dir().map(|home| home.join(legacy));
    Some(resolve(&dir, name, old.as_deref()))
}

/// Returns `dir/name`, having moved `legacy` there first if the file has not
/// been migrated yet.
///
/// A failed move is not reported: the caller gets the new path either way, and
/// an unreadable or unwritable state file already degrades to defaults. The
/// legacy file is left alone in that case rather than deleted.
fn resolve(dir: &Path, name: &str, legacy: Option<&Path>) -> PathBuf {
    let target = dir.join(name);
    if target.exists() {
        return target;
    }
    let Some(old) = legacy else { return target };
    if !old.is_file() {
        return target;
    }
    // `rename` is the atomic move, but home and local application data are not
    // guaranteed to be the same volume; copying covers that, and only then is
    // the original dropped.
    if fs::rename(old, &target).is_ok() {
        return target;
    }
    if fs::copy(old, &target).is_ok() {
        let _ = fs::remove_file(old);
    }
    target
}

#[cfg(test)]
mod tests {
    use super::resolve;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A directory of this test's own under the system temp directory. No
    /// crate is pulled in for it: the tests need a fresh path, not a fixture
    /// framework.
    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-paths-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_legacy_file_is_carried_over_once() {
        let root = scratch("carry");
        let state = root.join("state");
        fs::create_dir_all(&state).unwrap();
        let old = root.join(".fleetview-usage.json");
        fs::write(&old, "{\"totals\":1}").unwrap();

        let path = resolve(&state, "usage.json", Some(&old));
        assert_eq!(path, state.join("usage.json"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"totals\":1}");
        assert!(!old.exists(), "the migrated file is not left behind");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_migrated_file_is_never_overwritten_by_the_old_one() {
        let root = scratch("keep");
        let state = root.join("state");
        fs::create_dir_all(&state).unwrap();
        fs::write(state.join("usage.json"), "current").unwrap();
        let old = root.join(".fleetview-usage.json");
        fs::write(&old, "stale").unwrap();

        let path = resolve(&state, "usage.json", Some(&old));
        assert_eq!(fs::read_to_string(&path).unwrap(), "current");
        assert!(old.exists(), "a stale copy is left alone, not consumed");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_first_run_just_names_the_file() {
        let root = scratch("fresh");
        let missing = root.join(".fleetview-usage.json");

        let path = resolve(&root, "usage.json", Some(&missing));
        assert_eq!(path, root.join("usage.json"));
        assert!(!path.exists(), "naming a state file does not create it");

        assert_eq!(resolve(&root, "prefs.json", None), root.join("prefs.json"));

        let _ = fs::remove_dir_all(&root);
    }
}
