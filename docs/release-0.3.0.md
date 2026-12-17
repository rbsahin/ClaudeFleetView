# 0.3.0

Six items from `docs/plan-0.2.md`, built on the branch that plan names and
verified by hand against a running build before release. The plan was written
for 0.2; 0.2.0 shipped before any of it, so this is the release that carries
it.

**Notifications.** A Windows toast when a session asks for permission, waits
on you, finishes, stops unexpectedly, or crosses 85 % of its context. Off
until you turn them on, in Settings → Fleet, and local only: nothing is sent
anywhere. Clicking a toast brings FleetView forward and selects the session
that raised it. Which events toast, whether they only arrive while FleetView
is in the background, and the quiet window per session are all settings.

**Agents feed.** The drawer's first tab: what the fleet did, newest first,
with the kinds of event filterable and a line per session. Only changes are
recorded — a session rewriting the same step produces one line — and a busy
session's steps are folded past twelve a minute so it cannot push the rest of
the fleet out of the list. Kept in memory and in `feed.jsonl` beside the other
state files, rotated at 5 MB or seven days.

**Diff viewer.** The drawer's second tab: what the selected session has
changed in the repository it is working in, staged or in the working tree,
file list first and one file's text when you click it. Read with no lock the
session's own tooling would want; the file list is re-read while the panel is
open, a file's text is read once, when you ask for it.

**One gauge per account.** A machine can hold more than one Claude account.
List them in Settings → Fleet — a name and a configuration directory each, up
to eight — and the header carries a pair of gauges for every one. With nothing
listed, the one account the CLI itself uses is shown, exactly as before. The
session list is still the one account's; per-account session discovery is not
in this release.

**Queue.** The drawer's third tab: a worklist of jobs, each a working
directory and one prompt, started as a background session of its own when a
slot is free. A job can be made to wait for one other job — *Runs after* —
which is the whole dependency model: four phases of one piece of work are four
jobs in a chain, laid out once and left to run. Two at a time by default.

The decision the queue exists for is when a job is finished, and it is the
host's, under test: a job is over when its session reports it, or when the
session has been idle, with nothing pending, for eight seconds *and* has shown
activity of its own since the job was handed out. Anything waiting on a
person — a permission prompt, a question, a sleeping session — holds the whole
line, not just its own job, and two jobs never run in the same directory
whatever the concurrency says. Starting the next phase over a half-written
tree is the one failure here worth guarding against, and it is worse than
stalling.

**Underneath.** One transition detector (`watch.rs`) now sits between the scan
and everything that reacts to it — notifications, the feed, the queue — so
those three agree about what changed and when, and a flickering state has to
hold for a scan before it counts.

**Installer.** Running the installer over an existing installation now offers
to update in place, and opens on it. It used to offer "uninstall before
installing" first, so the ordinary path through it threw a working
installation away — settings and session history included — to write the same
files back. Cancel now asks before it quits, and a first install that is
cancelled part way removes what it had written, its Add-or-remove-programs
entry included; before, a cancelled install was indistinguishable from one that
went through. Installing an older version over a newer one is refused in the
silent, passive and `/UPDATE` modes, where there is no page to say so on.

This needed Tauri's installer template copied into the repository, under
`src-tauri/nsis`, which says what was changed and how to diff it against
upstream after a CLI upgrade.

## Fixed before release

Three defects the hand-verification turned up, each fixed on the branch:

- A queued job was marked **failed** one tick after it started, while the
  session it had opened was alive and working: the runner attaches the session
  id the moment the session is created, and the scan that lists it has not run
  yet. A missing session now counts as gone only after the same minute a job
  without an id gets.
- A job whose session ended its turn by **asking a question in prose** was
  called finished eight seconds later, and the next job was let go. No tool is
  involved in such a question, so nothing in the record said otherwise. The
  host now reads a trailing question mark the way the panel's auto-continue
  loop always has, and the queue counts it among the things that hold the
  line.
- Two settings strings described an older build: the drawer's "two buttons",
  and a state-file path that moved out of the home directory a release ago.

## Known limits

- The session list, and everything that reads it, is one account's.
- Two panels on one host (the window and a browser) would each run the queue.
- A session whose question holds the queue still reads *Idle* in the table;
  the queue knows better than the badge does.
- The packages are not signed. Windows SmartScreen will warn; see the README.
