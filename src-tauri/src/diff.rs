//! What a session's repository changed, file by file and line by line.
//!
//! The Git column counts changes; this answers what they are. It follows
//! `git.rs` exactly: one call per repository behind a TTL that grows for a
//! slow tree, `--no-optional-locks` so the panel never takes a lock the
//! session's own git wants, and no window flashing up on Windows.
//!
//! Unlike the status counts, nothing here is read on a scan: a diff is asked
//! for when somebody opens the drawer on a row. The cache is still per
//! repository, because the drawer polls while it is open and a person
//! clicking between two files must not spawn a git per click.
//!
//! Two shapes come back. [`summary`] is the file list with its added/removed
//! counts; [`file`] is one file's unified diff, classified into lines by the
//! frontend rather than here.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Shortest gap between two reads of the same repository. The drawer polls
/// while it is open; inside one of those ticks the answer cannot have become
/// interesting enough to pay a spawn for.
const MIN_TTL: Duration = Duration::from_secs(2);

/// A repository that took a while to answer is asked this many times less
/// often. Same reasoning, and the same number, as the status cache.
const SLOW_FACTOR: u32 = 12;

/// However slow it was, this is the longest a stale file list is shown.
const MAX_TTL: Duration = Duration::from_secs(30);

/// Nothing is retried faster than this after a failure.
const FAILURE_TTL: Duration = Duration::from_secs(30);

/// A tree with more changed files than this is shown cut off. The number is
/// well past what anyone reads in a drawer; the point is that a generated
/// directory committed by accident cannot make the payload unbounded.
const MAX_FILES: usize = 1000;

/// Per-file limits for the unified diff. A diff longer than either is cut and
/// marked as cut — the alternative is sending a megabyte to a webview that
/// will not draw it.
const MAX_BYTES: usize = 200 * 1024;
const MAX_LINES: usize = 2000;

/// How much context `file` will produce, whatever it is asked for. 0 is
/// allowed: a diff with no context at all is a legitimate thing to want.
const MAX_CONTEXT: u32 = 20;

/// How a path changed. `Unknown` keeps a status letter a future version may
/// add from dropping the row.
///
/// camelCase on the wire, like the events in `watch.rs`: one payload spelling
/// for the whole panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Unmerged,
    /// Not in the index at all. Never comes from `git diff`, which does not
    /// see untracked files; read from `git status` and merged in, because a
    /// file the agent just wrote is the one the user most wants to look at.
    Untracked,
    Unknown,
}

/// One changed path in the file list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    /// Where a rename or copy came from. Absent for every other status.
    pub old_path: Option<String>,
    pub status: Change,
    pub added: u32,
    pub removed: u32,
    /// git refused to count lines, so there are none to show either.
    pub binary: bool,
}

impl FileChange {
    fn of(path: String, status: Change) -> Self {
        Self {
            path,
            old_path: None,
            status,
            added: 0,
            removed: 0,
            binary: false,
        }
    }
}

/// The file list for one side of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffSummary {
    pub files: Vec<FileChange>,
    /// The list itself was cut at [`MAX_FILES`]. Per-file text truncation is
    /// reported by [`FileDiff`], where the text is.
    pub truncated: bool,
}

/// One file's unified diff.
///
/// A struct rather than the plain string the plan named: a string cannot say
/// that it stops short of the end, and a diff that was cut silently is worse
/// than no diff at all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub text: String,
    pub truncated: bool,
    /// git said "Binary files … differ" instead of lines.
    pub binary: bool,
}

/// Per-repository file lists, kept between requests.
#[derive(Default)]
pub struct DiffCache {
    entries: HashMap<(PathBuf, bool), Entry>,
}

struct Entry {
    summary: Option<DiffSummary>,
    read_at: Instant,
    ttl: Duration,
}

impl DiffCache {
    /// The repository's file list, from cache while it is still fresh.
    ///
    /// `staged` picks the side: the index against HEAD, or the working tree
    /// against the index. They are cached separately because the drawer shows
    /// one at a time and reading the other is not free.
    pub fn summary(&mut self, root: &Path, staged: bool) -> Option<DiffSummary> {
        let key = (root.to_path_buf(), staged);
        if let Some(entry) = self.entries.get(&key) {
            if entry.read_at.elapsed() < entry.ttl {
                return entry.summary.clone();
            }
        }

        let started = Instant::now();
        let summary = read_summary(root, staged);
        let ttl = if summary.is_none() {
            FAILURE_TTL
        } else {
            (started.elapsed() * SLOW_FACTOR).clamp(MIN_TTL, MAX_TTL)
        };
        self.entries.insert(
            key,
            Entry {
                summary: summary.clone(),
                read_at: Instant::now(),
                ttl,
            },
        );
        summary
    }

    /// Forgets repositories no live session is in, like the status cache: a
    /// panel left open for a week must not hold a file list per directory
    /// ever visited.
    pub fn retain(&mut self, live: &[PathBuf]) {
        self.entries.retain(|(root, _), _| live.contains(root));
    }
}

/// Runs the file-list reads and merges them. `None` when git could not be run
/// or reported a failure.
fn read_summary(root: &Path, staged: bool) -> Option<DiffSummary> {
    // `--raw` and `--numstat` together give two blocks, one after the other:
    // the statuses, then the counts. `--name-status` cannot be used for the
    // first half — asked for alongside `--numstat` it *replaces* it, and the
    // counts vanish without a word.
    let mut args = vec!["--no-optional-locks", "diff"];
    if staged {
        args.push("--cached");
    }
    args.extend(["--raw", "--numstat", "-z", "--find-renames"]);
    let out = run(root, &args)?;
    let mut files = parse_changes(&out);

    // Untracked files are not in any diff — git does not look at them — and
    // they are exactly what an agent produces when it writes a new file. They
    // belong on the working-tree side only: the index has nothing to say
    // about a path it has never heard of.
    if !staged {
        if let Some(text) = run(
            root,
            &["--no-optional-locks", "status", "--porcelain", "-z"],
        ) {
            files.extend(parse_untracked(&text));
        }
    }

    let truncated = files.len() > MAX_FILES;
    files.truncate(MAX_FILES);
    Some(DiffSummary { files, truncated })
}

/// One file's unified diff, with `context` lines around each change.
///
/// An untracked file is diffed against nothing: `git diff` would print
/// nothing at all for it, and "no changes" is the wrong answer about a file
/// that is entirely new.
pub fn file(root: &Path, path: &str, staged: bool, context: u32) -> Result<FileDiff, String> {
    if !safe_path(path) {
        return Err(format!("`{path}` is not a path inside the repository"));
    }
    let context = context.min(MAX_CONTEXT).to_string();
    let unified = format!("--unified={context}");

    let mut args = vec!["--no-optional-locks", "diff"];
    if staged {
        args.push("--cached");
    }
    args.extend([unified.as_str(), "--find-renames", "--", path]);
    let text = run(root, &args).ok_or_else(|| format!("could not read the diff for {path}"))?;

    // Empty means git had nothing to say about this path on this side. For a
    // tracked file that is the truth; for an untracked one it is an artefact
    // of git not looking, so ask the other way before believing it.
    let text = if text.trim().is_empty() && !staged {
        untracked_file(root, path).unwrap_or(text)
    } else {
        text
    };

    let binary = text.lines().any(|l| l.starts_with("Binary files"));
    let (text, truncated) = cut(&text, MAX_BYTES, MAX_LINES);
    Ok(FileDiff {
        text,
        truncated,
        binary,
    })
}

/// A whole file as additions, via the one form of `git diff` that reads a
/// path git is not tracking.
fn untracked_file(root: &Path, path: &str) -> Option<String> {
    // `/dev/null` on Windows too: git recognises it itself as the empty side,
    // whatever the platform's own name for nothing is.
    //
    // `--no-index` reports differences the way diff(1) does: exit code 1
    // means "they differ", which is the whole point of the call.
    run_ok(
        root,
        &[
            "--no-optional-locks",
            "diff",
            "--no-index",
            "--unified=3",
            "--",
            "/dev/null",
            path,
        ],
        &[0, 1],
    )
}

/// Rejects anything that is not a plain relative path inside the repository.
/// `--` already stops a path being read as an option; this stops a caller
/// reaching outside the tree it asked about.
fn safe_path(path: &str) -> bool {
    if path.is_empty() || path.len() > 4096 {
        return false;
    }
    let p = Path::new(path);
    p.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn run(root: &Path, args: &[&str]) -> Option<String> {
    run_ok(root, args, &[0])
}

/// Spawns git and returns its stdout, for the exit codes the caller counts as
/// success.
fn run_ok(root: &Path, args: &[&str], ok: &[i32]) -> Option<String> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(root);

    // FleetView is a GUI process with no console, so Windows would hand git a
    // fresh one: a window flashing up on every read.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let out = cmd.output().ok()?;
    if !ok.contains(&out.status.code().unwrap_or(-1)) {
        return None;
    }
    // Paths and file contents are bytes on disk and need not be UTF-8; the
    // diff must survive a file that is not.
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Reads `git diff --raw --numstat -z`.
///
/// Both halves arrive in one stream of NUL-separated fields, raw records
/// first, counts second. They are told apart by shape rather than by
/// position, so a git that emits them the other way round still parses:
///
/// - raw: `:100644 100644 abc def M` NUL `path` NUL — a rename or copy is
///   followed by two paths, old then new
/// - numstat: `3 TAB 1 TAB path` NUL, or for a rename `3 TAB 1 TAB` NUL `old`
///   NUL `new` NUL
///
/// The raw block decides the order of the list and the status of each path;
/// the numstat block fills in the counts. A path in only one of the two still
/// becomes a row — a half-read diff is better than a missing file.
pub fn parse_changes(text: &str) -> Vec<FileChange> {
    let mut files: Vec<FileChange> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut fields = text.split('\0').filter(|f| !f.is_empty());

    while let Some(field) = fields.next() {
        if let Some(rest) = field.strip_prefix(':') {
            // The status is the last token; everything before it is modes and
            // blob ids, which the panel has no use for.
            let code = rest.split_whitespace().next_back().unwrap_or("");
            let status = classify(code);
            let (old_path, path) = match status {
                Change::Renamed | Change::Copied => {
                    let old = fields.next();
                    match (old, fields.next()) {
                        (Some(old), Some(new)) => (Some(old.to_string()), new.to_string()),
                        // Output cut mid-record: there is no path to show.
                        _ => break,
                    }
                }
                _ => match fields.next() {
                    Some(path) => (None, path.to_string()),
                    None => break,
                },
            };
            let at = *index.entry(path.clone()).or_insert_with(|| {
                files.push(FileChange::of(path, status));
                files.len() - 1
            });
            files[at].status = status;
            files[at].old_path = old_path;
        } else if let Some((added, rest)) = field.split_once('\t') {
            let (removed, tail) = rest.split_once('\t').unwrap_or((rest, ""));
            let path = if tail.is_empty() {
                // A rename's counts carry no path; the two that follow do.
                match (fields.next(), fields.next()) {
                    (Some(_old), Some(new)) => new.to_string(),
                    _ => break,
                }
            } else {
                tail.to_string()
            };
            // git writes `-` for both counts of a file it will not diff.
            let binary = added == "-" || removed == "-";
            let at = *index.entry(path.clone()).or_insert_with(|| {
                files.push(FileChange::of(path, Change::Modified));
                files.len() - 1
            });
            files[at].added = added.parse().unwrap_or(0);
            files[at].removed = removed.parse().unwrap_or(0);
            files[at].binary = binary;
        }
        // Anything else is a field shape this version does not know. Skipping
        // it costs one row at worst; guessing could cost the whole list.
    }
    files
}

/// Reads the `??` entries of `git status --porcelain -z`, and only those: the
/// tracked changes in the same output are the diff's business, and it knows
/// more about them.
///
/// An untracked *directory* arrives as one entry ending in `/`, as git
/// reports it, rather than being walked file by file.
pub fn parse_untracked(text: &str) -> Vec<FileChange> {
    let mut out = Vec::new();
    let mut fields = text.split('\0').filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        // `XY path`: two status marks, a space, then the path.
        if field.len() < 4 {
            continue;
        }
        let (code, path) = field.split_at(3);
        // A rename entry spends a second field on its old path. Stepping over
        // it keeps that path from being read as a record of its own.
        if code.starts_with('R') || code.starts_with('C') {
            fields.next();
            continue;
        }
        if code.starts_with("??") {
            out.push(FileChange::of(path.to_string(), Change::Untracked));
        }
    }
    out
}

fn classify(code: &str) -> Change {
    match code.chars().next() {
        Some('A') => Change::Added,
        Some('M') => Change::Modified,
        Some('D') => Change::Deleted,
        Some('R') => Change::Renamed,
        Some('C') => Change::Copied,
        Some('T') => Change::TypeChanged,
        Some('U') => Change::Unmerged,
        _ => Change::Unknown,
    }
}

/// Cuts a diff to the per-file limits, on a line boundary, and says whether
/// it cut anything. Cutting mid-line would hand the frontend a line it would
/// classify and draw as if it were whole.
pub fn cut(text: &str, max_bytes: usize, max_lines: usize) -> (String, bool) {
    let mut out = String::new();
    for (lines, line) in text.split_inclusive('\n').enumerate() {
        if lines >= max_lines || out.len() + line.len() > max_bytes {
            return (out, true);
        }
        out.push_str(line);
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact bytes `git diff --raw --numstat -z` writes, with NULs where
    /// git writes them.
    fn z(fields: &[&str]) -> String {
        fields.iter().map(|f| format!("{f}\0")).collect()
    }

    #[test]
    fn a_modified_file_gets_its_status_and_its_counts() {
        let files = parse_changes(&z(&[
            ":100644 100644 de98044 0000000 M",
            "src/main.rs",
            "3\t1\tsrc/main.rs",
        ]));
        assert_eq!(files.len(), 1, "one row, not one per block");
        assert_eq!(files[0].path, "src/main.rs");
        assert_eq!(files[0].status, Change::Modified);
        assert_eq!(files[0].added, 3);
        assert_eq!(files[0].removed, 1);
        assert!(!files[0].binary);
    }

    #[test]
    fn a_path_with_a_space_survives_both_blocks() {
        // The whole reason for -z: without it this path would arrive quoted
        // in one block and bare in the other, and the two halves would never
        // meet.
        let files = parse_changes(&z(&[
            ":100644 100644 de98044 0000000 M",
            "docs/with space.md",
            "1\t0\tdocs/with space.md",
        ]));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "docs/with space.md");
        assert_eq!(files[0].added, 1);
    }

    #[test]
    fn a_rename_keeps_both_names_and_is_counted_once() {
        let files = parse_changes(&z(&[
            ":100644 100644 587be6b 587be6b R100",
            "old.txt",
            "new.txt",
            "0\t0\t",
            "old.txt",
            "new.txt",
        ]));
        assert_eq!(files.len(), 1, "a rename is one row keyed by the new path");
        assert_eq!(files[0].path, "new.txt");
        assert_eq!(files[0].old_path.as_deref(), Some("old.txt"));
        assert_eq!(files[0].status, Change::Renamed);
        assert_eq!(files[0].added, 0);
    }

    #[test]
    fn a_binary_file_is_marked_rather_than_counted_as_zero() {
        // git writes `-` for both counts. Read as a number that would be 0,
        // which reads as "nothing changed" — the opposite of the truth.
        let files = parse_changes(&z(&[
            ":100644 100644 6d16585 0000000 M",
            "blob.bin",
            "-\t-\tblob.bin",
        ]));
        assert_eq!(files.len(), 1);
        assert!(files[0].binary);
        assert_eq!(files[0].added, 0);
        assert_eq!(files[0].removed, 0);
    }

    #[test]
    fn every_status_letter_becomes_a_change_and_an_unknown_one_stays_a_row() {
        let files = parse_changes(&z(&[
            ":000000 100644 0000000 abc A",
            "added.rs",
            ":100644 000000 abc 0000000 D",
            "gone.rs",
            ":100644 120000 abc def T",
            "link.rs",
            ":100644 100644 abc def U",
            "conflict.rs",
            ":100644 100644 abc def X",
            "future.rs",
        ]));
        let got: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.status)).collect();
        assert_eq!(
            got,
            vec![
                ("added.rs", Change::Added),
                ("gone.rs", Change::Deleted),
                ("link.rs", Change::TypeChanged),
                ("conflict.rs", Change::Unmerged),
                ("future.rs", Change::Unknown),
            ]
        );
    }

    #[test]
    fn the_raw_block_decides_the_order_of_the_list() {
        // numstat comes back in its own order; the list the user reads is the
        // one git listed the statuses in.
        let files = parse_changes(&z(&[
            ":100644 100644 abc def M",
            "b.rs",
            ":100644 100644 abc def M",
            "a.rs",
            "1\t1\ta.rs",
            "2\t2\tb.rs",
        ]));
        assert_eq!(files[0].path, "b.rs");
        assert_eq!(files[0].added, 2);
        assert_eq!(files[1].path, "a.rs");
        assert_eq!(files[1].added, 1);
    }

    #[test]
    fn a_path_in_only_one_block_still_becomes_a_row() {
        // A git that gives counts and no status, or the other way round, is a
        // worse diff than expected — not a reason to show nothing.
        let files = parse_changes(&z(&["4\t2\tonly-counted.rs"]));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].status, Change::Modified);
        assert_eq!(files[0].added, 4);

        let files = parse_changes(&z(&[":100644 100644 abc def M", "only-status.rs"]));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].added, 0);
    }

    #[test]
    fn output_cut_mid_record_is_dropped_rather_than_guessed() {
        assert_eq!(parse_changes(""), vec![]);
        // A raw record with no path, a rename with one name, counts with no
        // path: none of these may panic or invent a row.
        assert_eq!(parse_changes(&z(&[":100644 100644 abc def M"])), vec![]);
        assert_eq!(
            parse_changes(&z(&[":100644 100644 abc def R100", "old.txt"])),
            vec![]
        );
        assert_eq!(parse_changes(&z(&["1\t0\t"])), vec![]);
        assert_eq!(parse_changes(&z(&["", "nonsense", ":"])), vec![]);
    }

    #[test]
    fn untracked_entries_are_read_and_tracked_ones_left_to_the_diff() {
        let files = parse_untracked(&z(&[
            " M blob.bin",
            "R  new.txt",
            "old.txt",
            " M with space.txt",
            "?? un.txt",
            "?? scratch/",
        ]));
        let got: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            got,
            vec!["un.txt", "scratch/"],
            "an untracked directory counts once"
        );
        assert!(files.iter().all(|f| f.status == Change::Untracked));
    }

    #[test]
    fn a_rename_in_the_status_output_does_not_leak_its_old_path() {
        // `R  new\0old\0`: read field by field, `old` would look like a record
        // of its own. It is too short to be one here, but a long path would
        // not be — so the rename's second field is stepped over explicitly.
        let files = parse_untracked(&z(&[
            "R  a/new/name.txt",
            "?? a/old/name.txt",
            "?? real.txt",
        ]));
        let got: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(got, vec!["real.txt"], "the old path is not a record");
    }

    #[test]
    fn a_truncated_status_line_is_skipped() {
        assert_eq!(parse_untracked(&z(&["??", "?? ", "x"])), vec![]);
    }

    #[test]
    fn a_status_crosses_the_wire_in_the_spelling_the_panel_reads() {
        // `diff.ts` matches these strings exactly: a snake_case `type_changed`
        // would arrive as a status it has never heard of and be drawn as
        // "unknown", in every diff that contains one.
        let got =
            serde_json::to_string(&FileChange::of("link.rs".into(), Change::TypeChanged)).unwrap();
        assert!(got.contains("\"status\":\"typeChanged\""), "{got}");
        assert!(got.contains("\"oldPath\":null"), "{got}");
    }

    #[test]
    fn a_long_diff_is_cut_on_a_line_boundary_and_says_so() {
        let text = "a\nb\nc\nd\n";
        assert_eq!(cut(text, 1000, 100), (text.to_string(), false));
        assert_eq!(cut(text, 1000, 2), ("a\nb\n".to_string(), true));
        // The byte limit stops before the line that would cross it, never in
        // the middle of one.
        assert_eq!(cut(text, 5, 100), ("a\nb\n".to_string(), true));
        assert_eq!(cut("", 10, 10), (String::new(), false));
    }

    #[test]
    fn a_path_reaching_outside_the_repository_is_refused() {
        assert!(safe_path("src/main.rs"));
        assert!(safe_path("with space.txt"));
        assert!(safe_path("./a.rs"));
        assert!(!safe_path(""));
        assert!(!safe_path("../secrets"));
        assert!(!safe_path("a/../../b"));
        assert!(!safe_path("/etc/passwd"));
        #[cfg(windows)]
        {
            assert!(!safe_path("C:/Windows/system.ini"));
            assert!(!safe_path("\\\\server\\share\\x"));
        }
    }

    #[test]
    fn a_directory_that_is_no_repository_is_cached_as_unreadable() {
        let dir = std::env::temp_dir().join("fleetview-diff-not-a-repo");
        std::fs::create_dir_all(&dir).unwrap();
        let mut cache = DiffCache::default();
        assert_eq!(cache.summary(&dir, false), None);
        // And the answer is remembered, so the next request spawns nothing.
        assert_eq!(cache.summary(&dir, false), None);
    }

    #[test]
    fn the_two_sides_of_a_repository_are_cached_apart() {
        let mut cache = DiffCache::default();
        let root = PathBuf::from("C:/repo/one");
        for staged in [false, true] {
            cache.entries.insert(
                (root.clone(), staged),
                Entry {
                    summary: Some(DiffSummary {
                        truncated: staged,
                        ..Default::default()
                    }),
                    read_at: Instant::now(),
                    ttl: MAX_TTL,
                },
            );
        }
        assert!(!cache.summary(&root, false).unwrap().truncated);
        assert!(cache.summary(&root, true).unwrap().truncated);
    }

    #[test]
    fn a_repository_no_session_is_in_is_forgotten() {
        let mut cache = DiffCache::default();
        let kept = PathBuf::from("C:/repo/kept");
        let gone = PathBuf::from("C:/repo/gone");
        for root in [&kept, &gone] {
            for staged in [false, true] {
                cache.entries.insert(
                    (root.clone(), staged),
                    Entry {
                        summary: Some(DiffSummary::default()),
                        read_at: Instant::now(),
                        ttl: MIN_TTL,
                    },
                );
            }
        }
        cache.retain(std::slice::from_ref(&kept));
        assert_eq!(cache.entries.len(), 2, "both sides of the kept repository");
        assert!(cache.entries.contains_key(&(kept, false)));
        assert!(!cache.entries.contains_key(&(gone, true)));
    }

    /// The parser against a real repository, because the two-block shape is
    /// the one thing the unit tests above take on trust.
    #[test]
    fn a_real_repository_is_read_the_way_the_parser_expects() {
        let root = std::env::temp_dir().join("fleetview-diff-real");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            assert!(ok, "git {args:?} failed");
        };
        git(&["init", "-q", "."]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "test"]);
        std::fs::write(root.join("with space.txt"), "a\nb\nc\n").unwrap();
        std::fs::write(root.join("old.txt"), "x\n").unwrap();
        std::fs::write(root.join("blob.bin"), [0u8, 1, 2, 0]).unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "init"]);

        std::fs::write(root.join("with space.txt"), "a\nb\nc\nd\n").unwrap();
        std::fs::write(root.join("blob.bin"), [0u8, 9, 9, 0]).unwrap();
        std::fs::write(root.join("new file.txt"), "fresh\n").unwrap();
        git(&["mv", "old.txt", "renamed.txt"]);

        let tree = read_summary(&root, false).expect("the working tree reads");
        let by_path = |s: &DiffSummary, p: &str| s.files.iter().find(|f| f.path == p).cloned();
        let edited = by_path(&tree, "with space.txt").expect("the edited file is listed");
        assert_eq!(edited.added, 1);
        assert_eq!(edited.status, Change::Modified);
        assert!(by_path(&tree, "blob.bin").unwrap().binary);
        assert_eq!(
            by_path(&tree, "new file.txt").unwrap().status,
            Change::Untracked,
            "an untracked file is merged into the working-tree side"
        );
        assert!(!tree.truncated);

        let index = read_summary(&root, true).expect("the index reads");
        let renamed = by_path(&index, "renamed.txt").expect("the rename is staged");
        assert_eq!(renamed.status, Change::Renamed);
        assert_eq!(renamed.old_path.as_deref(), Some("old.txt"));
        assert!(
            by_path(&index, "new file.txt").is_none(),
            "the index knows nothing of an untracked path"
        );

        let d = file(&root, "with space.txt", false, 3).expect("a path with a space diffs");
        assert!(d.text.contains("+d"), "the added line is in the diff");
        assert!(!d.truncated);
        assert!(!d.binary);

        let b = file(&root, "blob.bin", false, 3).unwrap();
        assert!(
            b.binary,
            "git says `Binary files … differ` instead of lines"
        );

        let u = file(&root, "new file.txt", false, 3).expect("an untracked file diffs");
        assert!(
            u.text.contains("+fresh"),
            "a whole new file reads as additions, not as no changes: {:?}",
            u.text
        );

        assert!(file(&root, "../escape.txt", false, 3).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
