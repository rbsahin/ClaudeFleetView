# ClaudeFleetView

Single-pane control for every running Claude Code session.

[![CI](https://github.com/rbsahin/ClaudeFleetView/actions/workflows/ci.yml/badge.svg)](https://github.com/rbsahin/ClaudeFleetView/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/rbsahin/ClaudeFleetView?display_name=tag&sort=semver)](https://github.com/rbsahin/ClaudeFleetView/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D4)](#install)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[![Download the Windows installer](https://img.shields.io/badge/Download-Windows%20installer-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/rbsahin/ClaudeFleetView/releases/latest/download/ClaudeFleetView-Setup.exe)

Reads `~/.claude/sessions/<pid>.json`, the live session registry Claude Code
maintains, and lists every session whose process is still alive. No model is
called, so keeping the window open costs nothing.

> **Platform:** Windows only for now. Liveness checks read a Windows FILETIME,
> raising a session's window is a user32 call, and the whole thing has only been
> run against the Windows build of the CLI. The code is structured so a port is
> a matter of filling in the `#[cfg]` branches rather than rewriting anything —
> see [Porting](#porting).
>
> **Unofficial:** nothing FleetView reads is a documented API. It parses files
> Claude Code happens to write, so a CLI update can change what a column says.
> Every field is read permissively for exactly that reason.

## Install

**Windows 10 or 11, x64.** [**Download `ClaudeFleetView-Setup.exe`**][setup]
and run it — that link always points at the newest release, and downloads the
installer straight away.

The [releases page][latest] is the other way to the same thing, and the one
that keeps the version-stamped file names and every earlier release.

There is nothing to configure afterwards. FleetView finds your sessions by
reading the files Claude Code already writes, so it works the moment it opens,
whether the sessions were started from a terminal, an IDE, or FleetView itself.
Two notes on what it expects:

- **WebView2**, the renderer Tauri uses, ships with Windows 11 and with any
  current Windows 10. The installer offers to fetch it if it is missing.
- **The `claude` CLI on `PATH`** is what the per-row buttons drive — start,
  attach, logs, stop. The list itself does not need it.

### Updating

Run the new installer over the old one. It notices the installation already
there and offers to **update in place**, which is what it opens on: the program
files are replaced and your settings, preferences and session history stay
where they are. The second option removes the current version first, settings
included, for when you want to start clean.

Cancel asks before it quits, and quitting really does mean nothing is
installed — a first install that is cancelled part way takes its own files and
its Add-or-remove-programs entry back out with it. An update that is cancelled
leaves the version you already had alone, which is why it does not tidy up the
same way: that installation is still the working one.

For deployment tooling, the installer takes `/UPDATE` to update in place with
no questions, `/P` to run passively, and `/S` to run silently. Installing an
older version over a newer one is refused in all three of those modes — do
that from the installer's own pages, where it can tell you what it is about to
do.

**If what you have is the `.msi`.** Releases through 0.3.1 also carried an MSI
package. They no longer do: run `ClaudeFleetView-Setup.exe` instead. It finds
the MSI installation, offers to remove it first, and creates its shortcuts
afterwards, which an update over an installation of its own would leave alone.

The MSI was dropped because Windows Installer gives every build a new product
code, which makes an upgrade an uninstall and a reinstall: the Start menu
shortcut and the icon cached beside it under `C:\Windows\Installer` go with
the old product code, and a taskbar pin made from that shortcut is left
pointing at an icon that no longer exists — the pin loses its picture, then
itself. The NSIS installer's shortcut points straight at the executable and
takes its icon from inside it, so a pin made from it survives an update.

### The first run shows a SmartScreen warning

Windows will say *"Windows protected your PC"*. Choose **More info**, then
**Run anyway**.

This is not a sign of anything wrong with the download: it is what Windows
shows for any installer whose publisher it cannot name, and these packages are
not yet code-signed. A certificate costs real money per year and is tied to a
verified identity, so it is a deliberate step rather than an oversight — see
[Code signing](#code-signing) for the routes and what each one fixes. Every
release is built in the open by [`release.yml`][release-workflow] on a GitHub
runner from the tagged commit, so you can check for yourself what went into the
file you downloaded.

### Or build it yourself

```sh
git clone https://github.com/rbsahin/ClaudeFleetView.git
cd ClaudeFleetView
npm install
npm run tauri build
```

The installer lands in `src-tauri/target/release/bundle/`. See
[Requirements](#requirements) for the toolchain this needs.

[setup]: https://github.com/rbsahin/ClaudeFleetView/releases/latest/download/ClaudeFleetView-Setup.exe
[latest]: https://github.com/rbsahin/ClaudeFleetView/releases/latest
[release-workflow]: .github/workflows/release.yml

## What it shows

A row is in one of four states: **working** when its process tree is doing
something, **idle** when it is not, **asleep** when it was stopped on purpose
and kept in the list, and **needs you** when nothing will move until a person
answers — a question put through `AskUserQuestion`, a question simply written
at the end of a message, or a tool call held up by an approval prompt. The
three used to be two states; the split asked a reader to tell apart two things
they act on identically, and asked the panel to be sure which one it was
looking at when nothing on disk says. An approval prompt is a guess, not a
report: Claude Code writes nothing when one opens, so the row infers it from a
tool call with no result on a tree spending no CPU, quiet for 45 seconds, and
never for a tool that waits without spending any (a fetch, a search, an MCP
call) because that one looks identical and is not waiting on you.

Columns: state, session name, project and branch, what the session is doing
right now, context size, source (terminal / VS Code / JetBrains), idle time,
uptime. Off unless switched on in Settings: model, branch, git, effort, cache
hit rate, context burn rate, cumulative tokens and estimated cost. Every column is
resizable by dragging its header edge (double-click, or Home on the keyboard,
puts the width back); widths are stored per column.

The Git column answers what each session's repository is still holding:
`●7` is seven paths with uncommitted changes, `↑2` is two commits that
have not been pushed, `↓1` two that have not been pulled, and a tick is a
clean tree level with its upstream. Hovering breaks the counts down into
staged, unstaged, untracked and conflicted, and names the upstream — or says
there is none, which is not the same as having nothing to push. The counts come
from one `git status --porcelain=v2 --branch` per repository rather than per
session, run with `--no-optional-locks` so a scan can never take the index lock
a session's own git wants; a repository that answers slowly is asked
proportionally less often, and a directory git cannot read leaves the column
empty rather than the row broken.

None of the cost figures involve a model either. Token counts are accumulated
from the transcripts the sessions already write — forward only, from the bytes
added since the last pass, cached in `usage.json` so a restart
does not re-read every file — and priced from a table of published Claude API
rates. A model with no rate on file is reported as unpriced rather than
guessed at, and a total that had to start mid-file is marked as a floor with a
trailing `+`.

Sessions carrying context it would be cheaper to compact are flagged beside
the context meter, counted in the header, and filterable: over 85% of the
window, or over 60% while idle for a quarter of an hour. New sessions can be
given a default model and effort in Settings, which is the one place that
choice can be made once instead of on every start.

The activity summary is templated from the last unanswered `tool_use` in the
transcript — `Bash: npm test`, `Edit: src/api/auth.ts` — never generated by a
model. An unanswered `AskUserQuestion` overrides the registry status and marks
the session as waiting on you.

The context window size is recorded nowhere, so it is inferred: the smallest
tier (200k, then 1M) that the used context still fits in. Settings can pin a
window per model, or for every model at once, when the inference is wrong.

Liveness is verified against both the pid and the recorded `procStart`
(a Windows FILETIME), so a recycled pid cannot resurrect a dead session.

## What a row offers

Per row: Attach (the session's own terminal), Shell (a plain shell in its
directory), Logs, Respawn, Stop, Remove — and a `+ New session` button that
runs `claude --bg` with a cwd, prompt, model and effort. Its Bulk tab opens
several idle sessions in one directory at once instead: a count, and a name
pattern whose run of `#` is the counter, as wide as the run — `name-#` numbers
them 1, 2, 3 and `name-###` numbers them 001, 002, 003, so twenty of them still
sort in order. No prompt and no auto-continue there; they start idle and wait
for you. Clicking the session
name does whichever of the two makes sense: Attach for a session FleetView can
drive, Show for one running in somebody else's terminal. Stop and Remove are
confirmed first. A session FleetView did not start shows only Shell and a
`read-only` chip: ownership comes from `owned.json`, written
atomically and capped at 200 records.

A pty is keyed by session id and outlives the panel that opened it: closing the
pane hides the terminal, Detach kills it. Removing a session kills its pty
explicitly, because `claude attach` does not exit when the session it was
attached to dies — it falls back to an agent view, which would otherwise linger
unreachable.

### Auto-continue

A session can be armed to carry itself across phases. It is started with a
protocol (`src/lib/protocol.ts`) that asks it to write the state of the work
to a file, leave a one-line handoff between `<<<FLEETVIEW-CONTINUE` markers,
and stop. When it then sits idle for eight seconds, FleetView types `/clear`
and that handoff back into it through the same pty the terminal pane uses —
so the next phase starts in a fresh context with a brief written for a
session that remembers nothing. A session that stops without leaving one gets
the fallback prompt from the dialog instead, once.

It stops when the session emits `<<<FLEETVIEW-DONE>>>`, when the rounds run
out (the dialog also offers no limit), or whenever the session asks a
question or needs a permission. The row shows `↻n` beside its state while
armed; clicking that calls it off.

This types into a live session and spends tokens unattended. The guards — a
cooldown, a round count that only counts down, a hard stop on any question,
one fallback at most — are there because every one of them was needed.

### Notifications

Off until you turn them on, in Settings → Fleet. With them on, a Windows toast
says that a session is waiting on you, has finished, or has stopped
unexpectedly — and, if you ask for it, that one has gone past 85%
of its context. Each event has its own switch, there is a quiet window per
session (60 seconds by default) so a session changing state several times in a
row is one interruption, and by default nothing is shown while the FleetView
window has focus: you are already looking at the table.

The limits are worth knowing before you rely on it:

- **This machine only.** Nothing is sent anywhere — no push, no phone, no
  account. The toast is composed and shown by the FleetView process.
- **No Allow/Deny on the toast.** Clicking it brings FleetView forward and
  selects the session; answering the prompt is done in the session itself.
  Typing into a pty from a toast is not in this version.
- **Judge it on an installed build.** In a `tauri dev` run a toast may not
  appear at all, or may appear under another application's name: Windows ties
  toasts to an installed application identity, which a build run out of
  `target/debug` does not have.

### Activity

The **Activity** button in the header opens the drawer on the right — shared
with the diff below, one tab each — on what the fleet did, newest first. Not
the current state — the table is that — but the answer to "what happened
while I was away". One line per change the watcher saw: a session appearing,
changing state, going past 85% of its context, saying the job is done, going
to sleep, stopping, or its working tree moving. Clicking a line selects that
session in the table. The chips along the top filter by kind, the dropdown
narrows to one session, and the drawer's left edge drags to whatever width you
want (the arrow keys do the same once it has focus).

Two things it deliberately does:

- **A working session's steps are folded.** Claude Code rewrites its status
  several times a second, so a session's consecutive steps collapse into the
  one line it already has, and past twelve lines a minute the rest fold in as
  "+N more steps". Without that, one busy session is the whole drawer.
- **It survives the window closing.** Every event is appended to
  `feed.jsonl` in the state directory, and the last 2000 — or the last seven
  days, whichever is smaller — are read back the next time FleetView starts.
  **Clear** empties both the drawer and that file.

The drawer holds the last 2000 lines; older ones are dropped and it says how
many. The opening scan of a run sees every session for the first time and so
reports all of them as having appeared: that first batch is not listed, since
it is a hello rather than news.

### Diff

What the selected row's repository has changed (**Diff** in the header, the
drawer's other tab). The Git column says how much; this says what. The panel
follows the table's selection — the row is how you say which repository you
mean.

Two sides, as git sees them: **Working tree** is what is not staged yet,
including files git is not tracking at all, and **Staged** is what a commit
would record right now. The file list gives each path its status mark, its
added and removed counts, and the pair of totals in the header. Click a file
for its unified diff; click it again to close it. The context stepper and
**Wrap** are in the diff's own header, next to what they change.

Limits worth knowing:

- **No locks.** Every read passes `--no-optional-locks`, so a session's own
  commands can never fail because the panel was looking.
- **Nothing is written.** The panel reads; staging, committing and discarding
  stay in your hands.
- **Cut off past 2000 lines or 200 KB** per file, and past 1000 changed files
  per repository. Both say so where they stop rather than ending quietly.
- **Binary files** are listed as changed and marked `binary`: git reports that
  much and no more.
- **The file list is re-read** every few seconds while the panel is open, with
  the same per-repository cache the Git column uses, so a slow tree is asked
  less often. A single file's diff is read when you click it and not polled —
  a body that reflowed under the reader would be unreadable.
- **No syntax highlighting**, by choice. The panel's job is showing what
  changed.

### Queue

Work lined up to run (**Queue** in the header, the drawer's third tab). A job
is a working directory and one prompt; the queue starts it as a background
session of its own when a slot is free, and the next job waits until this one
has gone quiet. A job can be made to wait for one other job — **Runs after** —
which is the whole dependency model: four phases of one piece of work are four
jobs in a chain, laid out once and left to run.

The decision the queue exists for is *when a job is finished*, and it is the
host's, in `queue.rs`, under test. A job is over when its session says so — the
auto-continue protocol's own report — or when the session has been idle, with
nothing pending, for eight seconds and has shown activity of its own since the
job started. Nothing else counts, and nothing about that is a setting: starting
the next phase on top of a half-written tree is the one failure here worth
guarding against, and it is worse than stalling.

Limits worth knowing:

- **Anything waiting on a person stops the queue.** A permission prompt, a
  question — asked through a tool or simply written at the end of a message —
  a sleeping session: one of them anywhere in the line holds every job back,
  not just its own, because what you are about to be asked may well be "is
  this right?".
- **A failed, cancelled or missing predecessor leaves its dependents waiting
  for ever**, with the row saying so, rather than running them anyway. A queue
  that stops is a queue somebody reads.
- **Two jobs never run in the same directory**, whatever **Jobs at a time**
  says. Two sessions editing one tree is the same accident by another route.
- **Jobs at a time** is in Settings → Fleet, between 1 and 8, two by default.
  Each job is a session with a model behind it: this is a bill as well as a
  load.
- **A job is one prompt.** The auto-continue protocol is not attached to it —
  nothing would type a handoff back — so a session that pauses waiting for one
  reads as finished. Phases belong in the queue as separate jobs.
- **Cancelling stops the queue watching a job**, not the session: a running
  one is left to whatever it is doing, and the row's own Stop button is what
  stops a session.
- **One panel at a time.** The host hands the job out; a second panel open on
  the same host — a browser beside the window — would be told to start it too,
  and would.
- **The last 200 finished jobs** are kept for reading and then trimmed.
  Nothing unfinished is ever trimmed, however long the list gets.

### Remote Control

A new session can be started under Remote Control (`claude --bg
--remote-control <name>`), so it is drivable from claude.ai as well as from
here; the name defaults to the directory's. Any session the registry shows a
`bridgeSessionId` for is marked `RC` beside its source, however it was
started.

## What the CLI actually hands back

None of this is documented, so it is written down here as observed on
`claude 2.1.268`:

- `claude --bg` prints `backgrounded · fc405963` — an eight-hex **job id**, not
  a uuid. `attach`, `logs`, `stop`, `respawn` and `rm` all take that id, and it
  is the first group of the session uuid.
- `respawn <id>` prints `respawned <id>` and keeps the id; it does not mint a
  new one. The ownership record is re-stamped anyway, in case a later build
  does.
- The registry record carries `kind: "bg"` and `jobId`; `claude agents --json`
  calls the same session `kind: "background"`. Both spellings are accepted, and
  the job id is the real test.
- The two views disagree about state: `agents --json` reports `state:
  "blocked"` for a background session sitting on a prompt while the registry
  record still says `status: "idle"`. The table reads the registry, so such a
  session currently shows as idle. `blocked` is mapped to "needs you" for when
  the registry starts writing it.
- `claude logs` replays the raw terminal stream, escapes and all, so the report
  strip runs it through `stripAnsi` rather than showing mojibake.

## Account limits

The header can show how much of the 5-hour and 7-day allowance is spent. Like
everything else here, neither figure is measured or asked for — both are read
off files that already exist, freshest first:

1. `fleetview-quota.json` in the account's configuration directory, if a
   status line writes one. This is the live source: the CLI hands the status
   line a `rate_limits` block on every render, so the figures are as current
   as the session is.
2. `.claude.json`'s own `cachedUsageUtilization`, otherwise — inside the
   configuration directory, or beside it, which is where a default install
   keeps it. The CLI only refreshes that when it next calls the API, which can
   be days apart, so the panel marks these figures as cached rather than
   presenting them as current.

With neither file present the meters are simply absent. A file that is there
but cannot be read on a given tick — half-written, or locked by whatever is
replacing it — keeps the figures it last gave rather than falling to a dash;
their timestamp is unchanged, so the header fades them as it would any other
figure nobody has refreshed.

### More than one account

A machine can hold several Claude accounts, each with its own configuration
directory. Settings → Interface → Accounts lists them, and the header draws one
compact row per account: its name, the two percentages, and a `live`/`cache`
mark saying which of the two sources the figures came from.

- With nothing listed — which is every `prefs.json` written before this
  existed — the one account the CLI itself would use is read, exactly as
  earlier versions read it: `CLAUDE_CONFIG_DIR` if it is set, else
  `~/.claude`. Adding the first account seeds an entry for that directory too,
  so the gauges already on the header do not disappear.
- Names are only shown once there is more than one account to tell apart.
- At most eight accounts are read: each one costs a few file stats on the
  sampler's two-second timer.
- An account whose directory cannot be read shows a dash and costs the others
  nothing.

The limit worth knowing: **only the allowance is per account.** The session
list still comes from the one `~/.claude/sessions` directory, so a second
account's sessions do not appear in the table — that needs a per-account scan
and an account column, and it is deliberately left to a later version.

Nothing writes the first file for you — FleetView never writes into
`~/.claude`. A status line can, in a few lines, if the input it is handed
carries the block:

```js
// ~/.claude/statusline.mjs — registered as a `statusLine` command in settings
import { writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

let raw = "";
process.stdin.on("data", (c) => (raw += c)).on("end", () => {
  const input = JSON.parse(raw);
  if (input.rate_limits) {
    writeFileSync(
      join(homedir(), ".claude", "fleetview-quota.json"),
      JSON.stringify({ rateLimits: input.rate_limits, writtenAt: Date.now() }),
    );
  }
  process.stdout.write(/* whatever your status line already prints */ "");
});
```

The file is read permissively, as a dump of a shape nobody promised: the
percentage is taken from `used_percentage`, `utilization_precise` or
`utilization`, whichever is there, and a window missing from the block is
reported as missing rather than as zero.

For a second account, write it into that account's own configuration
directory — `process.env.CLAUDE_CONFIG_DIR ?? join(homedir(), ".claude")` is
the same answer FleetView resolves — otherwise both accounts read one file and
show one set of figures twice.

## Where it keeps its own state

Five files, all under `%LOCALAPPDATA%\fleetview`:

| File | What it holds |
| --- | --- |
| `prefs.json` | Settings, column widths, filters. Owned by the frontend — the Rust side only checks that it is valid JSON. |
| `owned.json` | The ids of sessions this panel started, so "mine" survives a restart. Capped at 200 records. |
| `usage.json` | Token totals per session, and how far into each transcript they were counted. |
| `feed.jsonl` | The activity feed, one JSON event per line, appended. Trimmed back to the newest 2000 events once it passes 5 MB; anything older than seven days is dropped when it is read. |
| `queue.json` | The queue's jobs, in the order they run. Written through a temporary file, so a crash mid-write leaves the previous worklist rather than a truncated one. |

Nothing here is required: a missing or unreadable file reads as defaults, since
every one of them is a cache or a convenience. Builds up to 0.1 kept them as
dotfiles in the home directory (`~/.fleetview.json` and friends); those are
moved across the first time the new build asks for one, so the token totals in
particular are not lost.

## Requirements

- [Node.js](https://nodejs.org) 20 or newer, for the frontend.
- A [Rust toolchain](https://rustup.rs) and the platform build tools Tauri 2
  needs — on Windows, the MSVC C++ build tools and the WebView2 runtime. See
  [Tauri's prerequisites](https://tauri.app/start/prerequisites/).
- The `claude` CLI on `PATH`. FleetView resolves it to an absolute path once,
  so a `claude.exe` dropped into a project directory cannot be what runs.

## Run

```sh
npm install
npm run tauri dev
```

## Develop

```sh
npm test                 # the frontend's pure logic
npm run check            # svelte-check
cd src-tauri && cargo test && cargo clippy --all-targets && cargo fmt --check
```

`.github/workflows/ci.yml` runs the same commands on a Windows runner, with
`cargo clippy -D warnings`.

## Code signing policy

**Status: the released packages are not signed.** An application to
[SignPath Foundation](https://signpath.org), which provides free code signing
for open-source projects, is pending. Until it is approved and this section
says otherwise, every download shows the SmartScreen prompt described under
[Install](#install).

**Who may release and sign.** This project has one maintainer, who holds every
role: author of the code, reviewer of any contribution that does not come from
them, and the approver of each signing request. Approval is given by hand, per
release, after the tagged build has passed CI — no automated or unattended
signing.

**What gets signed.** Only artifacts produced by
[`release.yml`](.github/workflows/release.yml) on a GitHub-hosted Windows
runner, built from a tagged commit of this repository: the NSIS installer and
the application binary inside it. Nothing built on a developer machine is ever
published as a release asset.

**Privacy.** FleetView makes no network requests of its own. It does not
collect, transmit or store telemetry, analytics, crash reports or any personal
data, and it has no update check that phones home. Everything it displays is
read from files that already exist on the machine: the session registry and
transcripts the Claude Code CLI writes under `~/.claude`, and FleetView's own
state under `%LOCALAPPDATA%\fleetview` (see
[Where it keeps its own state](#where-it-keeps-its-own-state)). The installer
may fetch Microsoft's WebView2 bootstrapper if that runtime is missing, which
is a download from Microsoft, not from this project.

**Reporting a problem.** If you believe a signed package misrepresents this
project, open an issue on this repository.

## Releasing

Bump the version in `package.json` **and** `src-tauri/tauri.conf.json` — the
second is what the installer is named after — then push a tag:

```sh
git commit -am "Release 0.1.1"
git tag v0.2.0
git push --follow-tags
```

[`release.yml`](.github/workflows/release.yml) then runs the test suites, builds
the NSIS installer on a Windows runner, and attaches it to a **draft**
release. Nothing is public until you read the notes over and press publish.

### Code signing

Unsigned packages install and run, but every download shows the SmartScreen
prompt above, and browsers add a warning of their own. What signing costs, and
what it can be bought with, both changed recently, so it is worth stating the
ground rules before the options:

- Since June 2023 the CA/Browser Forum requires the private key of a code
  signing certificate to live in certified hardware. A new certificate is
  therefore **not** handed over as a `.pfx` file: it arrives either on a USB
  token or in the issuer's cloud HSM, and signing goes through the issuer's own
  tool. Guides that tell you to download a `.pfx` predate that rule.
- **Azure Artifact Signing** (the service formerly called Trusted Signing) is
  the cheapest route at about $10 a month, but it is geographically limited:
  individual identity validation covers only the USA and Canada, and the
  organization route a short list of countries. Check your own before planning
  around it.
- A **self-signed certificate** is not an option at all. It signs the file, but
  no machine except the one that made it trusts the signer, so the warning
  stays — and a signature from an untrusted root reads worse to a careful user
  than no signature. It is useful only for exercising the signing path.

Four routes that do work, cheapest first:

| Route | Roughly | Fits | Signing happens |
| --- | --- | --- | --- |
| **SignPath Foundation** | **free** | An actively maintained project under an OSI licence with no proprietary parts, released by CI from public source — and willing to be published under *SignPath Foundation* as the named publisher. | SignPath's service, called from the release workflow; every signature needs a human approval. |
| **Certum Open Source Code Signing** | from €49/year | An individual, on a public non-commercial open-source project — which is what this is. Identity is verified against your ID document. | In their cloud (SimplySign). Easiest from a local build; CI use is awkward. |
| **SSL.com IV + eSigner** | ~$129/year certificate + ~$180/year eSigner | An individual, commercial use included. | FIPS 140-2 Level 3 cloud HSM with a documented GitHub Actions path, so releases stay fully automated. |
| **Azure Artifact Signing** | ~$10/month | Anyone inside the supported regions. | Azure's HSM, called from the workflow. |

SignPath Foundation is the one worth trying first, and this project is close to
its conditions already. What it asks for:

- An OSI-approved licence, no commercial dual-licensing, no proprietary
  components. (MIT, and none.)
- Releases built by CI from the public repository rather than uploaded from a
  laptop. (`release.yml`, on a GitHub runner, from the tagged commit.)
- Two-factor authentication on every GitHub account that can touch the code, and
  a named approver who signs off each signing request by hand.
- Real, maintained releases — not a repository published once to qualify.

The trade is the publisher name: the certificate belongs to the Foundation, so
Windows will show *SignPath Foundation* rather than your own name. For a
single-developer open-source tool that is usually the right trade; a commercial
product is what the paid routes are for. Apply at
[signpath.org](https://signpath.org) with the repository URL, the releases page
and a short description.

The workflow reads whichever of these it finds in repository secrets, and
nothing about a certificate is ever committed:

| Secrets | Used for |
| --- | --- |
| `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TENANT_ID` | Azure Artifact Signing. |
| `WINDOWS_PFX_BASE64` (`base64 -w0 cert.pfx`), `WINDOWS_PFX_PASSWORD` | A certificate file — an older certificate issued before the hardware rule, or a self-signed one for testing the path. |

With neither set the workflow builds anyway: it warns in the log and the draft
release notes say the packages are unsigned.

#### Signing a release locally

A cloud-HSM certificate that is driven by a desktop tool (Certum's SimplySign,
for instance) is simplest to use on your own machine. Install the issuer's tool,
let it present the certificate to Windows, put its thumbprint in a config file
that stays out of the repository, and build with it:

```sh
# src-tauri/tauri.signing.conf.json — git-ignored
# { "bundle": { "windows": { "certificateThumbprint": "<thumbprint>",
#   "digestAlgorithm": "sha256", "timestampUrl": "http://time.certum.pl" } } }

npm run tauri build -- --config tauri.signing.conf.json
```

Then attach the signed installer to the draft release the workflow prepared:

```sh
gh release upload v0.2.0 \
  "src-tauri/target/release/bundle/nsis/ClaudeFleetView_0.2.0_x64-setup.exe" \
  --clobber
```

## Layout

| Path | What it holds |
| --- | --- |
| `src-tauri/src/model.rs` | the `Session` shape shared with the UI, and status mapping |
| `src-tauri/src/registry.rs` | discovery, liveness checks, git repo/branch lookup |
| `src-tauri/src/git.rs` | per-repository uncommitted and unpushed counts, cached between scans |
| `src-tauri/src/diff.rs` | what changed in a repository: the file list and one file's unified diff |
| `src-tauri/src/transcript.rs` | tail-reads transcripts for activity, context size, usage, pending questions |
| `src-tauri/src/metrics.rs` | host and per-session-tree CPU and memory sampling |
| `src-tauri/src/watch.rs` | what changed since the last scan, as events, with the flicker guard |
| `src-tauri/src/notify.rs` | which events earn a Windows toast, the cooldown, and the toast itself |
| `src-tauri/src/feed.rs` | the activity feed's ring and its append-only `feed.jsonl`, with the rotation |
| `src-tauri/src/agent.rs` | `claude --bg/logs/stop/respawn/rm/agents`, and the owned-session record |
| `src-tauri/src/quota.rs` | the 5-hour and 7-day allowance per account, read off the status line's dump or the CLI's cache |
| `src-tauri/src/history.rs` | past conversations, read off the heads of the transcripts on disk |
| `src-tauri/src/prefs.rs` | the preference file, moved as an opaque but valid JSON string |
| `src-tauri/src/queue.rs` | the worklist, the one decision about when a job is finished, and the runner that acts on it |
| `src-tauri/src/pty.rs` | the hosted ptys, keyed by session id; `pty-output` / `pty-exit` |
| `src-tauri/src/foreground.rs` | raising the window that hosts a session (user32) |
| `src-tauri/src/paths.rs` | the state directory, and the move off the old dotfiles |
| `src-tauri/src/api.rs` | every operation as a plain function, and the command dispatcher |
| `src-tauri/src/lib.rs` | the Tauri commands, the registry watcher, the sampler thread |
| `src/lib/types.ts` | the same session shape on the TypeScript side |
| `src/lib/rpc.ts` | `call` / `subscribe` over Tauri IPC or a WebSocket |
| `src/lib/prefs.svelte.ts` | the preference shape, its defaults, and reconciliation |
| `src/lib/cost.ts` | the published-rate table and what a session has spent |
| `src/lib/view.ts` | filtering, sorting, and the compaction advice |
| `src/lib/autocontinue.ts` | the auto-continue loop and its guards |
| `src/lib/feed.ts` | the event shape, the line each one reads as, and the drawer's filter |
| `src/lib/feed.svelte.ts` | the panel's own ring: the live stream, the stored tail, the fold |
| `src/lib/FeedPanel.svelte` | the feed panel: the filter chips and the rows |
| `src/lib/Drawer.svelte` | the drawer itself, resizable from its leading edge, and its three tabs |
| `src/lib/diff.ts` | the diff's types and the line-by-line reading of a unified diff |
| `src/lib/Diff.svelte` | the diff panel: the file list and the file |
| `src/lib/jobs.svelte.ts` | the queue as the panel holds it: the worklist, and performing what the host asks for |
| `src/lib/Queue.svelte` | the queue panel: the job form, the order, and the controls |
| `src/lib/i18n.ts` | every string the panel shows |
| `src/lib/theme.css` | every colour and metric as a token |
| `src/lib/Terminal.svelte` | xterm.js, fitted to the pane and themed from the tokens |
| `src/App.svelte` | the session table |

## Design notes

Every field that comes from a file Claude Code writes is parsed permissively:
a missing or renamed one degrades a column rather than breaking the list, and
an unrecognised status string is displayed verbatim instead of being flattened
into "Unknown".

The table layout is fixed-width, and the floor it holds at is derived from the
columns on show plus the measured action column. Below that floor the table
scrolls sideways instead of squeezing the Doing column into an ellipsis.

There is no read-only mode in the window. It guarded against nothing — Stop and
Remove already confirm, and the rest do not touch a session — while costing a
decision on every launch. Read-only is kept where it would mean something: for
a remote client, enforced in `api::dispatch` rather than by hiding buttons.

One comparison, three consumers. Notifications, the feed and the queue all
need to know what changed since the last scan, so `watch.rs` answers that once
and they read its events. The registry's status files wobble — a working
session reads as idle for a scan and back again — and the table absorbs that
where a toast or a feed line could not, so a new state has to hold for two
consecutive scans before it counts as a transition. The cost is that an event
can lag the table by one scan. Sleeping and waking are exempt: nothing
substring-matches them, so they are taken at the first scan.

The toast text lives on the host, in `notify.rs`, rather than in `i18n.ts`
with every other string. A toast exists to reach someone whose window is in
the background, and a minimised webview may be throttled or suspended — so the
decision and the sending both have to work with the frontend taking no part.
For the same reason the host reads the `notify` subtree of `prefs.json`
itself, cached against the file's modification time, even though `prefs.rs`
otherwise carries that file as an opaque string.

The feed is kept twice on purpose: the host appends every event to
`feed.jsonl` and keeps a ring of the newest 2000, and the panel keeps a ring
of its own. The host's copy is what makes the drawer answer a question about
this morning after the window was closed, and it has to be written whether or
not a webview is listening — the same argument as the toast above. The panel's
copy is what the drawer renders, and it is the half that folds a chatty
session's steps: the fold is about a stream arriving faster than it can be
read, so the file keeps every line and the drawer collapses them. The stored
tail is read once at startup and goes in behind whatever has already arrived
live, matched on session, timestamp and kind so a batch in flight is not
listed twice.

The diff is read rather than watched, and the two levels are cached
differently on purpose. The file list is asked for on a slow poll while the
panel is open and cached per repository behind the same growing TTL as the
Git column, so a large tree is asked less often than a small one. A single
file's text is not cached and not polled: it is read when its name is clicked,
and a body that reflowed under the reader would be unreadable. Both reads pass
`--no-optional-locks`, like the status counts — a panel looking at a
repository must never be the reason a session's own git fails.

Untracked files come from `git status`, not from the diff: git's diff does not
look at them, and a file an agent has just written is the one most worth
reading. Its text is produced by the one form of `git diff` that reads a path
git is not tracking, against nothing — so a new file reads as all additions
rather than as "no changes".

Updates are event-driven — a debounced filesystem watch on the registry
directory — with a 5-second rescan as a safety net. Resource sampling runs on
its own even cadence, because CPU is a rate.

## Not finished yet

- **Remote access.** `src/lib/rpc.ts` speaks a WebSocket transport and
  `api::dispatch` serves commands by name with a read-only and a no-shell
  guard, but nothing listens on a socket: there is no server. Both halves are
  tested and unused, and `dispatch` carries a note saying so.
- **Polling `agents --json`** to close the state gap described above.

## Contributing

Issues and pull requests are welcome. Two things are load-bearing in review:

- **Nothing calls a model.** Every number and every summary in the table is
  read or templated from a file. Keep it that way — the window costing nothing
  to leave open is the point.
- **Read permissively.** A field that disappears from a file Claude Code writes
  must cost a column, never the list.

Run the four commands under [Develop](#develop) before opening a pull request.

## Porting

Everything platform-specific is behind a `#[cfg]` and has a non-Windows arm
already:

- `foreground::bring_to_front` — returns an error off Windows; needs the
  platform's own "raise this window" call.
- `agent::candidates` — the executable extensions `which` looks for.
- `api::shell` — `COMSPEC` on Windows, `SHELL` elsewhere.
- `api::normalize_dir` — case-insensitive path comparison on Windows only.
- `registry::is_alive` — compares against a Windows FILETIME in `procStart`.
  Whatever a non-Windows build of the CLI writes there would need reading in
  its own units; a record with no parsable value falls back to trusting the
  live pid, so the list still works.

## License

MIT — see [LICENSE](LICENSE).
