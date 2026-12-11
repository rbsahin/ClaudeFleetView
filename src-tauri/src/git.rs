//! What a session's repository has that is not yet saved anywhere.
//!
//! Two questions the panel could not answer before: how many changes are
//! uncommitted, and how many commits have not been pushed. Both come from one
//! `git status --porcelain=v2 --branch` per repository, parsed here.
//!
//! The status is read for every session on every scan, so three things matter
//! as much as the parsing: sessions sharing a repository share one call, a
//! repository that answers slowly is asked less often, and the call never
//! takes a lock the session's own git might want.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Shortest gap between two calls for the same repository. The scan's own
/// heartbeat is 5s; a status that costs nothing is still not worth repeating
/// inside one burst of file events.
const MIN_TTL: Duration = Duration::from_secs(4);

/// A repository that took a while to answer is asked this many times less
/// often — a large tree on a cold cache can cost hundreds of milliseconds,
/// and nothing here is worth spending a scan on.
const SLOW_FACTOR: u32 = 12;

/// However slow it was, this is the longest the panel will show a stale count.
const MAX_TTL: Duration = Duration::from_secs(90);

/// Nothing is retried faster than this after a failure: a machine with no git
/// on its PATH must not pay a spawn per scan per session.
const FAILURE_TTL: Duration = Duration::from_secs(60);

/// The counts behind the Git column.
///
/// `changed` is the headline: one per path git reports as changed, however it
/// changed. The breakdown below it can overlap — a file with a staged hunk and
/// an unstaged one is counted in both `staged` and `unstaged`, because that is
/// what the person reading the column needs to know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    /// Distinct paths with something uncommitted: tracked edits, renames,
    /// conflicts and untracked entries together.
    pub changed: u32,
    pub staged: u32,
    pub unstaged: u32,
    /// Untracked entries. An untracked *directory* counts once, as git
    /// reports it, rather than being walked file by file.
    pub untracked: u32,
    pub conflicts: u32,
    /// Commits on this branch that the upstream does not have, and the other
    /// way round. Both are 0 when there is no upstream — `upstream` says
    /// which case it is.
    pub ahead: u32,
    pub behind: u32,
    /// The tracking branch, e.g. `origin/main`. Absent for a branch that has
    /// none, and for a detached head: then nothing is waiting to be pushed,
    /// because there is nowhere for it to go.
    pub upstream: Option<String>,
}

/// Per-repository status, kept between scans.
#[derive(Default)]
pub struct GitCache {
    entries: HashMap<PathBuf, Entry>,
}

struct Entry {
    status: Option<GitStatus>,
    read_at: Instant,
    ttl: Duration,
}

impl GitCache {
    /// The repository's status, from cache while it is still fresh.
    pub fn status(&mut self, root: &Path) -> Option<GitStatus> {
        if let Some(entry) = self.entries.get(root) {
            if entry.read_at.elapsed() < entry.ttl {
                return entry.status.clone();
            }
        }

        let started = Instant::now();
        let status = read(root);
        let ttl = if status.is_none() {
            FAILURE_TTL
        } else {
            (started.elapsed() * SLOW_FACTOR).clamp(MIN_TTL, MAX_TTL)
        };
        self.entries.insert(
            root.to_path_buf(),
            Entry {
                status: status.clone(),
                read_at: Instant::now(),
                ttl,
            },
        );
        status
    }

    /// Forgets repositories no live session is in, so a long-running panel
    /// does not hold an entry per directory ever visited.
    pub fn retain(&mut self, live: &[PathBuf]) {
        self.entries.retain(|root, _| live.contains(root));
    }
}

/// Runs one `git status` and parses it. `None` when git could not be run or
/// reported a failure — a directory that is no longer a repository, a git that
/// is not installed, a repository mid-clone.
fn read(root: &Path) -> Option<GitStatus> {
    let mut cmd = Command::new("git");
    cmd.args([
        // The panel is a reader. Without this, status would refresh the index
        // and take `index.lock` — exactly the lock the session's own git
        // commands need, and a scan must never be the reason one of those
        // fails.
        "--no-optional-locks",
        "status",
        "--porcelain=v2",
        "--branch",
    ])
    .current_dir(root);

    // FleetView is a GUI process with no console, so Windows would hand git a
    // fresh one: a window flashing up on every scan.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    // Paths are bytes on disk and need not be UTF-8; the counts must survive
    // one that is not.
    Some(parse(&String::from_utf8_lossy(&out.stdout)))
}

/// Reads `git status --porcelain=v2 --branch` output.
///
/// v2 rather than the short format because only its header lines carry the
/// ahead/behind counts, and its record layout is documented as stable.
pub fn parse(text: &str) -> GitStatus {
    let mut s = GitStatus::default();
    for line in text.lines() {
        match line.split_once(' ') {
            // `# branch.upstream origin/main`, `# branch.ab +2 -1`
            Some(("#", rest)) => header(&mut s, rest),
            // `1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>` — one changed
            // tracked path; `2` is the same, with a rename or copy.
            Some(("1", rest)) | Some(("2", rest)) => {
                s.changed += 1;
                let xy = rest.split(' ').next().unwrap_or("");
                let mut marks = xy.chars();
                if marks.next().is_some_and(|c| c != '.') {
                    s.staged += 1;
                }
                if marks.next().is_some_and(|c| c != '.') {
                    s.unstaged += 1;
                }
            }
            // `u` is an unmerged path: a conflict, which is uncommitted work
            // of its own kind.
            Some(("u", _)) => {
                s.changed += 1;
                s.conflicts += 1;
            }
            Some(("?", _)) => {
                s.changed += 1;
                s.untracked += 1;
            }
            // `!` is an ignored path, which git lists only when asked, and
            // anything unrecognised: a future line type costs nothing here.
            _ => {}
        }
    }
    s
}

fn header(s: &mut GitStatus, rest: &str) {
    let Some((key, value)) = rest.split_once(' ') else {
        return;
    };
    match key {
        "branch.upstream" => s.upstream = Some(value.trim().to_string()),
        // `+2 -1`: ahead 2, behind 1. Absent entirely when there is no
        // upstream to compare against.
        "branch.ab" => {
            for part in value.split_whitespace() {
                let (mark, count) = part.split_at(1);
                match (mark, count.parse::<u32>()) {
                    ("+", Ok(n)) => s.ahead = n,
                    ("-", Ok(n)) => s.behind = n,
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_tree_in_sync_counts_nothing() {
        let s = parse(
            "# branch.oid 3cfbfd6aa1\n\
             # branch.head main\n\
             # branch.upstream origin/main\n\
             # branch.ab +0 -0\n",
        );
        assert_eq!(s.changed, 0);
        assert_eq!(s.ahead, 0);
        assert_eq!(s.behind, 0);
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
    }

    #[test]
    fn every_kind_of_uncommitted_change_is_counted_once_per_path() {
        let s = parse(
            "# branch.oid 3cfbfd6aa1\n\
             # branch.head main\n\
             # branch.upstream origin/main\n\
             # branch.ab +2 -1\n\
             1 M. N... 100644 100644 100644 aaa bbb src/staged.rs\n\
             1 .M N... 100644 100644 100644 aaa bbb src/edited.rs\n\
             1 MM N... 100644 100644 100644 aaa bbb src/both.rs\n\
             2 R. N... 100644 100644 100644 aaa bbb R100 src/new.rs\tsrc/old.rs\n\
             u UU N... 100644 100644 100644 100644 aaa bbb ccc src/conflict.rs\n\
             ? notes.md\n\
             ? scratch/\n",
        );
        assert_eq!(s.changed, 7, "one per path, however it changed");
        assert_eq!(s.staged, 3, "M., MM and the rename");
        assert_eq!(s.unstaged, 2, ".M and MM");
        assert_eq!(s.untracked, 2, "an untracked directory counts once");
        assert_eq!(s.conflicts, 1);
        assert_eq!(s.ahead, 2, "two commits waiting to be pushed");
        assert_eq!(s.behind, 1);
    }

    #[test]
    fn a_branch_with_no_upstream_has_nothing_to_push_to() {
        // git writes neither header, so nothing may be read as "0 ahead of
        // somewhere": the column has to say "no upstream" instead.
        let s = parse(
            "# branch.oid 3cfbfd6aa1\n\
             # branch.head feature/local\n\
             1 .M N... 100644 100644 100644 aaa bbb src/edited.rs\n",
        );
        assert_eq!(s.upstream, None);
        assert_eq!(s.ahead, 0);
        assert_eq!(s.changed, 1);
    }

    #[test]
    fn a_detached_head_parses_like_any_other() {
        let s = parse("# branch.oid 3cfbfd6aa1\n# branch.head (detached)\n");
        assert_eq!(s.changed, 0);
        assert_eq!(s.upstream, None);
    }

    #[test]
    fn ignored_and_unknown_lines_are_skipped_not_counted() {
        // `!` arrives only with --ignored, and a future git may add a line
        // type: either way the counts must not move.
        let s = parse("! dist/app.js\n# branch.head main\nx something new\n\n");
        assert_eq!(s.changed, 0);
        assert_eq!(s.staged, 0);
    }

    #[test]
    fn a_truncated_status_is_zeroed_rather_than_guessed() {
        assert_eq!(parse(""), GitStatus::default());
        // A header cut short mid-write must not panic.
        assert_eq!(
            parse("#\n# branch.ab\n# branch.ab +\n1\n"),
            GitStatus::default()
        );
    }

    #[test]
    fn a_directory_that_is_no_repository_is_cached_as_unreadable() {
        let dir = std::env::temp_dir().join("fleetview-git-not-a-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = GitCache::default();
        assert_eq!(cache.status(&dir), None);
        // And the answer is remembered, so the next scan spawns nothing.
        assert_eq!(cache.status(&dir), None);
    }

    #[test]
    fn a_repository_no_session_is_in_is_forgotten() {
        let mut cache = GitCache::default();
        let kept = PathBuf::from("C:/repo/kept");
        let gone = PathBuf::from("C:/repo/gone");
        for root in [&kept, &gone] {
            cache.entries.insert(
                root.clone(),
                Entry {
                    status: Some(GitStatus::default()),
                    read_at: Instant::now(),
                    ttl: MIN_TTL,
                },
            );
        }
        cache.retain(std::slice::from_ref(&kept));
        assert!(cache.entries.contains_key(&kept));
        assert!(!cache.entries.contains_key(&gone));
    }
}
