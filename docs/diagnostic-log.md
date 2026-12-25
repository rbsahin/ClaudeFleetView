# The diagnostic log

The problem this is for: FleetView misbehaves on somebody else's machine, the
report is "it stops answering", and there is nothing to read. Every other
surface the panel has — the feed, the toast, the error banner — describes the
*fleet*. None of them describes FleetView, and a panel that has stopped
answering cannot describe itself to the person looking at it either.

So: a switch that makes the panel write down what it does, in a file the user
can send.

## What it is

- **Off until asked for.** Nothing is written, and no directory is created,
  until someone turns it on in Settings → Diagnostics.
- **One file per hour**, `fleetview-YYYYMMDD-HH.log`, plain text, one record
  per line, flushed on every line.
- **Kept for 24 hours.** Older files are deleted when the hour rolls over, and
  also at startup — so a run with the switch now off still clears what the
  previous run left.
- **Somewhere the user chose**, or `%LOCALAPPDATA%\fleetview\logs` when they
  have not chosen.
- **Four levels** — errors, warnings, normal, detailed — and a **Save as one
  file** button that concatenates the kept hours into a single text file and
  reveals it in Explorer.

## Why each decision went the way it did

**Hourly files, not one rolling file.** The file has to leave the machine. An
hour of a working panel is tens of kilobytes; a rolling file sized for a day
would mean asking the user to send something they then want to trim, and
trimming is where the useful end gets cut off. An hour also gives the retention
rule something to count, which is the whole of `prune`.

**A day of retention, enforced on write and at startup.** Rotation is what
normally prunes, and rotation only happens while something is being written —
so a user who turns logging off after reproducing a fault would keep those
files for ever. `load_from_disk` prunes regardless of the switch. Only files
this module named are ever considered, because the directory may be one the
user keeps other things in.

**Every line flushed, no buffering.** The case being diagnosed is a process
that stops responding, and a buffer is exactly the thing that loses the last
few lines — the only ones that matter. At the highest level the panel writes a
few lines a second.

**UTC, and said so.** The file is read on a different machine from the one that
wrote it, often in a different time zone. A bare local timestamp invites the
reader to compare it against their own clock. The *file list in Settings* shows
each hour in the reader's locale, because there the reader and the writer are
the same person.

**The host reads the setting, not the frontend.** `prefs.json` is the
frontend's file and the Rust side normally carries it opaquely, but the
notifier already reads its own subtree out of it for the same reason this does:
the host has to work with no webview taking part. `save_prefs` applies the
change as it writes, so flipping the switch takes effect on the next event
rather than the next restart.

**A ceiling per file.** Something failing in a loop can print thousands of
identical lines a second. At 8 MB the file stops accepting records and says so
once. A log that fills the disk of a machine already in trouble is not a
diagnostic.

**No conversation content, as a rule and not a filter.** Prompts, transcript
text and terminal output are never passed to `record` — the call sites log
*lengths* where the content would be the obvious thing to log (`prompt=412`,
`bytes=18`). The user is sending this file to somebody, and the promise has to
be one they can rely on without reading it. The two places this is easiest to
get wrong are `terminal_write` and the `Doing` event, so both carry a comment.

## What is written, and why that answers the reports

| Report | What to look for |
| --- | --- |
| "it freezes when I start a session" | `cmd start_session started` with no matching `done`, or a `took NNNNms` |
| "the list stops updating" | `scan took …ms`, `heartbeat was … late`, or `watcher cannot watch …` |
| "the terminal never opens" | `pty terminal_open failed key=… : …`, or an `exited code=…` right after it |
| "the window stops answering" | `ui.stream no sessions event for …ms`, then whether host lines continue |
| "it is slow on this machine" | the five-minute `pulse` lines: CPU, memory, session and terminal counts |
| "it crashed" | `ui.window` — an exception or an unhandled rejection, with where it came from |

The split in the scope column is deliberate: `ui.*` is the webview talking,
everything else is the host. A log where the host keeps writing and `ui.*`
stops is a frozen webview; one where both stop at the same line is a blocked
process.

## Where it lives

| File | What it holds |
| --- | --- |
| `src-tauri/src/log.rs` | the whole of the host side: levels, the `logging` subtree, rotation, retention, the listing, the bundle, revealing it |
| `src-tauri/src/lib.rs` | the commands, the per-call timing, the scan and heartbeat thresholds, the pulse, the startup header |
| `src-tauri/src/api.rs` | `log_status` / `log_write` / `log_clear` / `log_bundle` / `log_reveal`, and applying the setting on save |
| `src/lib/log.ts` | the panel's half: the gate, batching, the call watcher, the quiet-stream watchdog, the window hooks |
| `src/lib/rpc.ts` | `watchCalls`, the one seam that lets a call be timed without `rpc` knowing what a log is |
| `src/lib/Settings.svelte` | the Diagnostics tab |

## What was deliberately left out

- **No remote upload.** Nothing leaves the machine unless the user attaches the
  file themselves. There is no endpoint to point this at, and adding one would
  change what the switch means.
- **No crash dump, no stack traces from Rust.** A panic in the host is not
  something this catches; `std` panics still go to stderr, which a release
  build has nowhere to put. That is a separate piece of work.
- **No per-session log.** The log is about FleetView, not about a session —
  `claude --bg logs <id>` already answers that, and the row has a button for
  it.
- **No log viewer in the panel.** The files are plain text, Explorer opens
  them, and a viewer would be a second place to maintain the formatting. The
  Settings tab lists the files and reveals them; it does not read them.
