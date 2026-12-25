//! Optional diagnostic logging: what FleetView was doing before it stopped
//! answering.
//!
//! The reports this exists for all sound the same — "it freezes on my other
//! machine", "the list stops updating", "the terminal never opens" — and none
//! of them reproduce here. So the panel can be asked to write down what it
//! does: one line per event, plain text, in hourly files the user can attach
//! to a message.
//!
//! Four decisions worth knowing about:
//!
//! * **Off until asked for.** A panel does not write to disk on a hunch, and a
//!   log nobody has turned on cannot leak anything. The switch, the level and
//!   the directory live in `prefs.json`, which this module reads the way
//!   `notify.rs` reads its own subtree — the host has to work with no frontend
//!   taking part, and a webview that has stopped answering is exactly the case
//!   being diagnosed.
//! * **One file per hour, a day kept.** An hour is small enough to send and
//!   long enough to hold a whole incident; a day of them covers "it happened
//!   last night". Older files are deleted, so leaving this on cannot grow
//!   without bound — see [`prune`].
//! * **Every line is flushed.** Buffering would lose precisely the lines that
//!   matter, since the last thing before a hang is never written back out. The
//!   volume is a few lines a second at the highest level, which is nothing
//!   next to what that buys.
//! * **No conversation content.** Paths, ids, timings, counts and error text —
//!   never a prompt, a transcript line or terminal output. The user is sending
//!   this file to somebody, and they should not have to read it first to know
//!   what is in it.
//!
//! Nothing here can fail upwards: a log that cannot be written is a log that
//! was not written, and the panel carries on.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Hours of history kept. The current file plus a day behind it: a report
/// written in the morning about last night still has the night in it.
const RETAIN_HOURS: i64 = 24;

/// A ceiling on one hour's file. Something failing in a loop can print the
/// same line thousands of times a second, and the point of this is to be
/// attachable to a message — so the file stops growing, and says that it has.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Where the files go when the user has not named a directory.
const DEFAULT_SUBDIR: &str = "logs";

const PREFIX: &str = "fleetview-";
const SUFFIX: &str = ".log";

const HOUR_MS: i64 = 3_600_000;

/// How much is written down. Ordered: a record is kept when its level is at or
/// below the configured one, so `Error` survives every setting but `Off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Off => "OFF",
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }

    fn from_u8(n: u8) -> Level {
        match n {
            1 => Level::Error,
            2 => Level::Warn,
            3 => Level::Info,
            4 => Level::Debug,
            _ => Level::Off,
        }
    }

    /// The names the stored file and the frontend use. Anything unrecognised
    /// reads as `Info`, which is the level the switch turns on.
    pub fn parse(name: &str) -> Level {
        match name.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Level::Off,
            "error" => Level::Error,
            "warn" | "warning" => Level::Warn,
            "debug" | "trace" => Level::Debug,
            _ => Level::Info,
        }
    }
}

/// The `logging` subtree of the stored preferences.
///
/// Every field defaults, and the feature defaults to off: a build starting
/// against a file written before this existed must not begin writing to the
/// disk on its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub enabled: bool,
    /// `error` | `warn` | `info` | `debug`. Kept as the string the frontend
    /// stores rather than as a `Level`, so an unknown name degrades to the
    /// default instead of throwing the whole subtree away.
    pub level: String,
    /// Where the files go. Empty — the default — is FleetView's own state
    /// directory, which is the one place certain to be writable.
    pub dir: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            level: "info".into(),
            dir: String::new(),
        }
    }
}

impl Settings {
    /// The `logging` subtree of a preferences document, or the defaults when
    /// it is absent or malformed.
    pub fn from_prefs_json(json: &str) -> Self {
        #[derive(Deserialize)]
        struct Doc {
            logging: Option<Settings>,
        }
        serde_json::from_str::<Doc>(json)
            .ok()
            .and_then(|doc| doc.logging)
            .unwrap_or_default()
    }

    fn level(&self) -> Level {
        if !self.enabled {
            return Level::Off;
        }
        Level::parse(&self.level)
    }

    fn directory(&self) -> Option<PathBuf> {
        let named = self.dir.trim();
        if named.is_empty() {
            return default_dir();
        }
        Some(PathBuf::from(named))
    }
}

/// The level gate, read on every call and written when the settings change. An
/// atomic rather than the mutex below: a disabled logger must cost one relaxed
/// load, so the call sites can be anywhere.
static LEVEL: AtomicU8 = AtomicU8::new(0);

/// The open file, and what it is.
struct Sink {
    dir: PathBuf,
    /// Hours since the epoch — the file's identity, and what rotation compares
    /// against.
    hour: i64,
    file: File,
    written: u64,
    /// Whether the ceiling has been reported for this file, so it is said once
    /// rather than on every dropped line.
    capped: bool,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// The directory the settings asked for, kept apart from the open file: the
/// user may change it while nothing is being written, and the next line should
/// land in the new place.
static WANTED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The block written at the top of every hourly file, so one file sent on its
/// own still says which build and which machine wrote it.
static HEADER: Mutex<Option<String>> = Mutex::new(None);

/// Whether a record at this level would be kept. Cheap enough to call before
/// formatting the message, which is what the macros do.
pub fn enabled(level: Level) -> bool {
    level != Level::Off && (level as u8) <= LEVEL.load(Ordering::Relaxed)
}

/// The level in force, for the panel to show.
pub fn level() -> Level {
    Level::from_u8(LEVEL.load(Ordering::Relaxed))
}

/// Writes one line, if the level allows it.
///
/// Prefer the macros: they skip the formatting when the level does not.
pub fn record(level: Level, scope: &str, message: &str) {
    if !enabled(level) {
        return;
    }
    append(&compose(crate::metrics::now_ms(), level, scope, message));
}

/// A line the gate does not decide: the two transitions of the switch itself,
/// which have to appear in the file whatever level it is being written at.
fn note(scope: &str, message: &str) {
    append(&compose(
        crate::metrics::now_ms(),
        Level::Info,
        scope,
        message,
    ));
}

/// One record, as it appears in the file.
///
/// A record is one line however many the message had: these files are paged
/// and grepped, and an error whose text spans lines must not read as several
/// records.
fn compose(now: i64, level: Level, scope: &str, message: &str) -> String {
    format!(
        "{} {:<5} {:<9} {}\n",
        stamp(now),
        level.label(),
        scope,
        message.trim_end().replace('\r', "").replace('\n', " | ")
    )
}

/// Opens or rotates as needed and appends.
fn append(line: &str) {
    let Some(dir) = dir() else { return };
    let Ok(mut sink) = SINK.lock() else { return };
    write_line(&mut sink, &dir, crate::metrics::now_ms(), line);
}

/// The whole of the file handling, with the directory and the clock passed in
/// so it can be tested without the globals.
fn write_line(sink: &mut Option<Sink>, dir: &Path, now: i64, line: &str) {
    let hour = now.div_euclid(HOUR_MS);
    let rotate = match sink.as_ref() {
        Some(open) => open.hour != hour || open.dir != dir,
        None => true,
    };
    if rotate {
        *sink = open_file(dir, hour, now);
    }
    let Some(open) = sink.as_mut() else { return };

    if open.written >= MAX_FILE_BYTES {
        if !open.capped {
            open.capped = true;
            let note = compose(
                now,
                Level::Warn,
                "log",
                &format!(
                    "this hour's file reached its {} MiB ceiling; records are dropped \
                     until the next hour",
                    MAX_FILE_BYTES / (1024 * 1024)
                ),
            );
            let _ = open.file.write_all(note.as_bytes());
            let _ = open.file.flush();
        }
        return;
    }

    if open.file.write_all(line.as_bytes()).is_err() {
        // A disk that went away, a directory deleted under us: the handle is
        // dropped so the next line reopens, and nothing is said about it —
        // there is nowhere to say it.
        *sink = None;
        return;
    }
    // Flushed on every line: see the module header. The last line before a
    // freeze is the one being looked for.
    let _ = open.file.flush();
    open.written += line.len() as u64;
}

/// Creates the directory, prunes what has expired, opens the hour's file and
/// writes the header if the file is new.
fn open_file(dir: &Path, hour: i64, now: i64) -> Option<Sink> {
    fs::create_dir_all(dir).ok()?;
    prune(dir, hour);
    let path = dir.join(file_name(hour));
    let fresh = !path.exists();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    if fresh {
        if let Some(header) = HEADER.lock().ok().and_then(|h| h.clone()) {
            let _ = file.write_all(header.as_bytes());
        }
    } else {
        // A file reopened mid-hour — the panel was restarted — gets a rule, so
        // the two runs are not read as one.
        let _ = file.write_all(format!("{} ---- resumed ----\n", stamp(now)).as_bytes());
    }
    let _ = file.flush();
    let written = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some(Sink {
        dir: dir.to_path_buf(),
        hour,
        file,
        written,
        capped: false,
    })
}

/// Deletes the hourly files that have fallen out of the retention window.
///
/// Only files this module named are considered: a directory the user pointed
/// at may be one they keep other things in, and deleting an unrecognised file
/// out of it is not this module's business.
fn prune(dir: &Path, hour: i64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let cutoff = hour - RETAIN_HOURS;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stamped) = hour_of(name) else {
            continue;
        };
        if stamped < cutoff {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// `fleetview-YYYYMMDD-HH.log` for an hour index.
fn file_name(hour: i64) -> String {
    let (y, m, d, h, _, _, _) = civil(hour * HOUR_MS);
    format!("{PREFIX}{y:04}{m:02}{d:02}-{h:02}{SUFFIX}")
}

/// The hour index a file name carries, or `None` when the name is not one of
/// ours.
fn hour_of(name: &str) -> Option<i64> {
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let (date, hour) = rest.split_once('-')?;
    if date.len() != 8 || hour.len() != 2 {
        return None;
    }
    let y: i32 = date[0..4].parse().ok()?;
    let m: u32 = date[4..6].parse().ok()?;
    let d: u32 = date[6..8].parse().ok()?;
    let h: i64 = hour.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 {
        return None;
    }
    Some(days_from_civil(y, m, d) * 24 + h)
}

/// `2026-12-25T14:03:12.481Z`. UTC, and said so: these files are read on a
/// machine other than the one that wrote them, and a bare local time would be
/// compared against the wrong clock.
fn stamp(ms: i64) -> String {
    let (y, mo, d, h, mi, s, milli) = civil(ms);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

/// Days since 1970-01-01 for a civil date, and its inverse below. Howard
/// Hinnant's algorithms, which are the short ones: no date crate is pulled in
/// for two functions that between them are thirty lines.
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(if m <= 2 { y - 1 } else { y });
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(m);
    let d = i64::from(d);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `(year, month, day, hour, minute, second, millisecond)` in UTC.
fn civil(ms: i64) -> (i32, u32, u32, u32, u32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = (if m <= 2 { y + 1 } else { y }) as i32;
    (
        y,
        m,
        d,
        (rest / HOUR_MS) as u32,
        (rest / 60_000 % 60) as u32,
        (rest / 1000 % 60) as u32,
        (rest % 1000) as u32,
    )
}

/// FleetView's own state directory, which is where the files go unless the
/// user has named somewhere else.
pub fn default_dir() -> Option<PathBuf> {
    Some(crate::paths::state_dir()?.join(DEFAULT_SUBDIR))
}

/// The directory in force, whether or not anything has been written to it yet.
pub fn dir() -> Option<PathBuf> {
    WANTED.lock().ok().and_then(|d| d.clone())
}

/* -------------------------------------------------------------- lifecycle -- */

/// Applies a settings block: the level gate, the directory, and a line saying
/// what changed.
///
/// Called at startup and on every preferences write, so turning the switch on
/// takes effect on the next event rather than the next restart.
pub fn configure(settings: &Settings) {
    let before = level();
    let after = settings.level();
    let dir = settings.directory();

    // Said before anything moves: a log that is being switched off, or turned
    // down, should end in the file it was being written to — not in whichever
    // directory the same edit happened to point it at next.
    if after < before {
        note(
            "log",
            &format!(
                "logging {}",
                if after == Level::Off {
                    "off".to_string()
                } else {
                    format!("lowered to level {}", after.label().to_ascii_lowercase())
                }
            ),
        );
    }

    let moved = match WANTED.lock() {
        Ok(mut wanted) => {
            let moved = *wanted != dir;
            *wanted = dir.clone();
            moved
        }
        Err(_) => false,
    };
    if moved {
        // The open handle points at the old directory; the next line reopens in
        // the new one.
        if let Ok(mut sink) = SINK.lock() {
            *sink = None;
        }
    }

    if before == after {
        if moved && after != Level::Off {
            note(
                "log",
                &format!("log directory is now {}", shown(dir.as_deref())),
            );
        }
        return;
    }

    LEVEL.store(after as u8, Ordering::Relaxed);
    // And the opposite case, after: a log being switched on says so in the
    // file it is now writing, with the level and the directory, because that
    // line is the answer to "is this thing actually on". Both notes are
    // written past the gate — a switch being flipped is the one thing a log
    // must not be too quiet to mention.
    if after > before {
        note(
            "log",
            &format!(
                "logging {} at level {} in {}",
                if before == Level::Off { "on" } else { "raised" },
                after.label().to_ascii_lowercase(),
                shown(dir.as_deref())
            ),
        );
    }
}

fn shown(dir: Option<&Path>) -> String {
    dir.map(Path::display).map_or_else(
        || "(nowhere: no state directory)".to_string(),
        |d| d.to_string(),
    )
}

/// Re-reads the `logging` subtree out of a preferences document.
pub fn refresh_from_prefs(json: &str) {
    configure(&Settings::from_prefs_json(json));
}

/// Reads the stored preferences from disk and applies them. The startup path:
/// `save_prefs` has the text in hand, this does not.
pub fn load_from_disk() {
    let settings = crate::prefs::load()
        .map(|json| Settings::from_prefs_json(&json))
        .unwrap_or_default();
    configure(&settings);
    // Retention is otherwise enforced by the act of writing, which a run with
    // the switch off never does: files left by the run that was being
    // diagnosed would then sit there for ever. Pruning here means the window
    // closes on the retention promise regardless of whether logging is still
    // on. Only our own files, as always — see `prune`.
    if let Some(dir) = dir() {
        if dir.exists() {
            prune(&dir, crate::metrics::now_ms().div_euclid(HOUR_MS));
        }
    }
}

/// The block that opens every hourly file. Set once, at startup, before
/// anything else is written.
pub fn set_header(lines: &[String]) {
    if let Ok(mut header) = HEADER.lock() {
        let mut text = String::new();
        for line in lines {
            text.push_str("# ");
            text.push_str(line);
            text.push('\n');
        }
        *header = Some(text);
    }
}

/* --------------------------------------------------------------- the files -- */

/// One hourly file, for the list the settings panel shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub name: String,
    pub bytes: u64,
    /// Start of the hour the file covers, in epoch milliseconds, so the panel
    /// can format it in the user's own locale.
    pub hour_ms: i64,
}

/// What the panel needs to describe the state of this feature in one place:
/// where the files are, which of them exist, and what is being written.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The directory in force, resolved — so the panel can show where an
    /// empty setting actually points.
    pub dir: Option<String>,
    /// The directory an empty setting means, for the "reset to default"
    /// button to compare against.
    pub default_dir: Option<String>,
    pub level: String,
    /// Whether a line written now would land. A folder the user typed or
    /// picked may be read-only, on a drive that is not there, or inside
    /// somewhere Windows will not let an application write — and the symptom
    /// of all three is a log that is silently empty.
    pub writable: bool,
    pub files: Vec<LogFile>,
    pub bytes: u64,
    /// Hours of history kept, so the note under the switch does not restate a
    /// constant that lives here.
    pub retain_hours: i64,
}

/// The files in the log directory, newest first. Only the ones this module
/// named: see [`prune`].
pub fn files() -> Vec<LogFile> {
    let Some(dir) = dir() else { return Vec::new() };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<LogFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let hour = hour_of(&name)?;
            Some(LogFile {
                bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                hour_ms: hour * HOUR_MS,
                name,
            })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.hour_ms));
    found
}

/// Whether the directory in force can actually be written to, by writing to
/// it: permissions on Windows are not something to infer from a path, and the
/// alternative is a user staring at an empty list wondering why.
///
/// The probe file is created and removed; a directory that does not exist yet
/// is created, which is what the first line would have done anyway.
fn writable() -> bool {
    let Some(dir) = dir() else { return false };
    if fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let probe = dir.join(format!("{PREFIX}probe.tmp"));
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

pub fn status() -> Status {
    let files = files();
    Status {
        writable: writable(),
        dir: dir().map(|d| d.display().to_string()),
        default_dir: default_dir().map(|d| d.display().to_string()),
        level: level().label().to_ascii_lowercase(),
        bytes: files.iter().map(|f| f.bytes).sum(),
        files,
        retain_hours: RETAIN_HOURS,
    }
}

/// Deletes every log file in the directory, the one being written included.
pub fn clear() -> Result<(), String> {
    let dir = dir().ok_or_else(|| "no log directory".to_string())?;
    // The open handle first: on Windows the file cannot be removed while it is
    // held, and the next record reopens anyway.
    if let Ok(mut sink) = SINK.lock() {
        *sink = None;
    }
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        // Nothing has been written yet: there is nothing to clear, which is
        // the state the caller asked for.
        Err(_) if !dir.exists() => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let mut failed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // The hourly files and the bundles made from them — nothing else in a
        // directory the user chose.
        if hour_of(name).is_none() && !name.starts_with(PREFIX) {
            continue;
        }
        if fs::remove_file(entry.path()).is_err() {
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!("{failed} file(s) could not be deleted"));
    }
    Ok(())
}

/// Writes every kept file into one text file and returns its path: what the
/// user attaches to a message.
///
/// Named with the moment it was taken rather than overwriting one name, so two
/// bundles a day apart do not produce two files that look the same.
pub fn bundle() -> Result<PathBuf, String> {
    let dir = dir().ok_or_else(|| "no log directory".to_string())?;
    let kept = files();
    if kept.is_empty() {
        return Err("there are no log files yet".into());
    }
    let now = crate::metrics::now_ms();
    let (y, m, d, h, mi, _, _) = civil(now);
    let target = dir.join(format!(
        "{PREFIX}bundle-{y:04}{m:02}{d:02}-{h:02}{mi:02}.txt"
    ));
    let mut out = String::new();
    if let Some(header) = HEADER.lock().ok().and_then(|x| x.clone()) {
        out.push_str(&header);
    }
    out.push_str(&format!("# bundled at {}\n", stamp(now)));
    // Oldest first: a bundle is read forwards.
    for file in kept.iter().rev() {
        out.push_str(&format!("\n===== {} =====\n", file.name));
        match fs::read_to_string(dir.join(&file.name)) {
            Ok(text) => out.push_str(&text),
            Err(e) => out.push_str(&format!("(unreadable: {e})\n")),
        }
    }
    fs::write(&target, out).map_err(|e| e.to_string())?;
    Ok(target)
}

/// Opens the log directory in the desktop's file manager, selecting a file
/// when one is named. The user has to be able to find what they are sending.
pub fn reveal(path: Option<&Path>) -> Result<(), String> {
    let dir = dir().ok_or_else(|| "no log directory".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = path.map(Path::to_path_buf).unwrap_or_else(|| dir.clone());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        /// No console window for the helper.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = std::process::Command::new("explorer.exe");
        if path.is_some() {
            // `explorer /select,<file>` takes the comma form and only that
            // form: a space here opens the user's documents instead.
            cmd.arg(format!("/select,{}", target.display()));
        } else {
            cmd.arg(target.as_os_str());
        }
        // Explorer reports a nonzero status even when it has done what was
        // asked, so only the spawn is checked.
        cmd.creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if path.is_some() {
            cmd.arg("-R");
        }
        cmd.arg(target.as_os_str())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        // No "select the file" on a desktop that may not have a file manager
        // at all; the directory is the useful half.
        let _ = target;
        std::process::Command::new("xdg-open")
            .arg(dir.as_os_str())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/* ------------------------------------------------------------------ macros -- */

/// One record, formatted only if the level is on.
#[macro_export]
macro_rules! log_at {
    ($level:expr, $scope:expr, $($arg:tt)*) => {{
        let level = $level;
        if $crate::log::enabled(level) {
            $crate::log::record(level, $scope, &format!($($arg)*));
        }
    }};
}

/// Something failed that the user will notice.
#[macro_export]
macro_rules! log_error {
    ($scope:expr, $($arg:tt)*) => { $crate::log_at!($crate::log::Level::Error, $scope, $($arg)*) };
}

/// Something failed that the panel recovered from, or took far longer than it
/// should have.
#[macro_export]
macro_rules! log_warn {
    ($scope:expr, $($arg:tt)*) => { $crate::log_at!($crate::log::Level::Warn, $scope, $($arg)*) };
}

/// A thing happening that the user asked for.
#[macro_export]
macro_rules! log_info {
    ($scope:expr, $($arg:tt)*) => { $crate::log_at!($crate::log::Level::Info, $scope, $($arg)*) };
}

/// The detail that is only wanted while a report is being chased.
#[macro_export]
macro_rules! log_debug {
    ($scope:expr, $($arg:tt)*) => { $crate::log_at!($crate::log::Level::Debug, $scope, $($arg)*) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// A directory of this test's own under the system temp directory, in the
    /// style `paths.rs` uses: the tests need a fresh path, not a fixture
    /// framework.
    fn scratch(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fleetview-log-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// 2026-12-27T14:03:12.481Z.
    const NOON: i64 = 1_798_380_192_481;

    #[test]
    fn a_stamp_is_utc_to_the_millisecond() {
        assert_eq!(stamp(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(stamp(NOON), "2026-12-27T14:03:12.481Z");
    }

    #[test]
    fn a_file_is_named_for_the_hour_it_covers() {
        let hour = NOON.div_euclid(HOUR_MS);
        assert_eq!(file_name(hour), "fleetview-20261227-14.log");
        assert_eq!(hour_of("fleetview-20261227-14.log"), Some(hour));
    }

    #[test]
    fn only_our_own_names_are_recognised() {
        // Whatever else is in a directory the user chose is not ours to read
        // or to delete.
        for name in [
            "notes.txt",
            "fleetview.log",
            "fleetview-20261225.log",
            "fleetview-2026122-14.log",
            "fleetview-20261225-24.log",
            "fleetview-20261325-14.log",
            "fleetview-bundle-20261225-1403.txt",
        ] {
            assert_eq!(hour_of(name), None, "{name}");
        }
    }

    #[test]
    fn the_retention_window_is_a_day_of_hours() {
        let dir = scratch("prune");
        let now = NOON.div_euclid(HOUR_MS);

        let keep = file_name(now);
        let edge = file_name(now - RETAIN_HOURS);
        let gone = file_name(now - RETAIN_HOURS - 1);
        let yesterday = file_name(now - 30);
        let foreign = "keep-me.txt";
        for name in [
            keep.as_str(),
            edge.as_str(),
            gone.as_str(),
            yesterday.as_str(),
            foreign,
        ] {
            fs::write(dir.join(name), "x").unwrap();
        }

        prune(&dir, now);

        assert!(dir.join(&keep).exists(), "the current hour stays");
        assert!(dir.join(&edge).exists(), "a day back is still inside");
        assert!(!dir.join(&gone).exists(), "older than a day is deleted");
        assert!(!dir.join(&yesterday).exists(), "yesterday's is cleared");
        assert!(
            dir.join(foreign).exists(),
            "someone else's file is not ours"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_subtree_decides_the_level_and_the_switch_beats_it() {
        let on = Settings::from_prefs_json(
            r#"{"logging":{"enabled":true,"level":"debug","dir":"D:\\logs"},"theme":"dark"}"#,
        );
        assert_eq!(on.level(), Level::Debug);
        assert_eq!(on.directory(), Some(PathBuf::from("D:\\logs")));

        let off = Settings::from_prefs_json(r#"{"logging":{"enabled":false,"level":"debug"}}"#);
        assert_eq!(off.level(), Level::Off);

        // A file written before this existed, and one that is nonsense.
        assert_eq!(Settings::from_prefs_json("{}").level(), Level::Off);
        assert_eq!(Settings::from_prefs_json("not json").level(), Level::Off);
        // An unknown level with the switch on is the level the switch means.
        assert_eq!(
            Settings::from_prefs_json(r#"{"logging":{"enabled":true,"level":"chatty"}}"#).level(),
            Level::Info
        );
        // A directory of blanks is "wherever the default is", not a folder
        // named with a space.
        assert_eq!(
            Settings::from_prefs_json(r#"{"logging":{"enabled":true,"dir":"   "}}"#).directory(),
            default_dir()
        );
    }

    #[test]
    fn a_level_keeps_everything_at_or_above_it() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
    }

    #[test]
    fn a_record_is_one_line_however_many_the_message_had() {
        let line = compose(NOON, Level::Warn, "pty", "spawn failed:\r\nno such file\n");
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.ends_with("spawn failed: | no such file\n"), "{line}");
        assert!(
            line.starts_with("2026-12-27T14:03:12.481Z WARN  pty "),
            "{line}"
        );
    }

    #[test]
    fn writing_rotates_on_the_hour_and_keeps_both_files() {
        let dir = scratch("rotate");
        let mut sink = None;

        write_line(&mut sink, &dir, NOON, "first\n");
        write_line(&mut sink, &dir, NOON + 1000, "still the same hour\n");
        write_line(&mut sink, &dir, NOON + HOUR_MS, "next hour\n");

        let first = dir.join(file_name(NOON.div_euclid(HOUR_MS)));
        let second = dir.join(file_name((NOON + HOUR_MS).div_euclid(HOUR_MS)));
        let text = fs::read_to_string(&first).unwrap();
        assert!(text.contains("first"));
        assert!(text.contains("still the same hour"));
        assert!(!text.contains("next hour"));
        assert!(fs::read_to_string(&second).unwrap().contains("next hour"));

        let _ = fs::remove_dir_all(&dir);
    }

    /// The public path, once, with the real globals: the switch, a line, the
    /// listing the panel reads, the bundle the user sends, and the delete.
    ///
    /// It is one test rather than five because `LEVEL`, `WANTED` and `SINK`
    /// are process-wide — the switch is a property of the running panel, not
    /// of a caller — and two tests flipping them at once would be two tests
    /// describing each other's state. Nothing else in this crate records at
    /// all, so a file written here cannot be mistaken for somebody's.
    #[test]
    fn the_switch_writes_lists_bundles_and_deletes() {
        let dir = scratch("end-to-end");
        set_header(&["fleetview test".to_string()]);

        // Off: the gate is closed and the disk is not touched.
        configure(&Settings::default());
        assert!(!enabled(Level::Error));
        record(Level::Error, "test", "must not appear");

        configure(&Settings {
            enabled: true,
            level: "info".into(),
            dir: dir.display().to_string(),
        });
        assert_eq!(level(), Level::Info);
        assert_eq!(super::dir(), Some(dir.clone()));
        record(Level::Info, "test", "a line");
        record(Level::Debug, "test", "below the level");

        let listed = files();
        assert_eq!(listed.len(), 1, "one file, for this hour");
        let text = fs::read_to_string(dir.join(&listed[0].name)).unwrap();
        assert!(text.starts_with("# fleetview test\n"), "{text}");
        assert!(text.contains("logging on at level info"));
        assert!(text.contains("a line"));
        assert!(!text.contains("below the level"));
        assert!(!text.contains("must not appear"));

        let status = status();
        assert_eq!(status.level, "info");
        assert_eq!(status.retain_hours, RETAIN_HOURS);
        assert!(status.bytes > 0);

        let bundled = bundle().unwrap();
        let gathered = fs::read_to_string(&bundled).unwrap();
        assert!(gathered.contains("a line"));
        assert!(gathered.contains(&listed[0].name));

        // Off again — the directory unchanged, so this is the switch alone —
        // and the reason is in the file before the gate closes.
        configure(&Settings {
            enabled: false,
            level: "info".into(),
            dir: dir.display().to_string(),
        });
        assert_eq!(level(), Level::Off);
        assert!(fs::read_to_string(dir.join(&listed[0].name))
            .unwrap()
            .contains("logging off"));

        clear().unwrap();
        assert!(files().is_empty(), "the hourly files are gone");
        assert!(!bundled.exists(), "and so is the bundle made from them");

        // Whatever the rest of this process does, it writes nowhere.
        configure(&Settings::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_restart_inside_the_hour_appends_behind_a_rule() {
        // Two runs in one hour share a file, and reading them as one
        // conversation is how a report gets misread.
        let dir = scratch("resume");
        let mut first = None;
        write_line(&mut first, &dir, NOON, "before\n");
        drop(first);

        let mut second = None;
        write_line(&mut second, &dir, NOON + 60_000, "after\n");

        let text = fs::read_to_string(dir.join(file_name(NOON.div_euclid(HOUR_MS)))).unwrap();
        assert!(text.contains("---- resumed ----"));
        assert!(text.find("before").unwrap() < text.find("after").unwrap());

        let _ = fs::remove_dir_all(&dir);
    }
}
