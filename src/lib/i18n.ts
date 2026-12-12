// Every string the panel shows, in one place.
//
// The UI is English only: the strings live here so they can be read and
// changed in one pass rather than hunted through the markup. Keys are grouped
// by where they appear.

const en = {
  // Header
  "app.name": "ClaudeFleetView",
  "header.waiting": "{n} waiting on you",
  "header.working": "{n} working",
  "header.total": "{n} total",
  "header.compact": "{n} to compact",
  "header.queued": "{n} queued",
  "header.queuedHint":
    "Jobs in the queue that are waiting or running. The queue panel is where they are added and ordered.",
  "header.newSession": "+ New session",
  "header.history": "History",
  "header.historyHint":
    "Past conversations on this machine. Picking one continues it in the background and opens it here.",
  "header.settings": "Settings",
  "header.save": "Save session set",
  "header.saveHint":
    "Save the background sessions running now. Closing FleetView then stops them, and the next run brings the same set back where it left off. One shot: restoring clears the save.",
  "header.saveArmedHint":
    "{n} session(s) saved. Closing FleetView stops them and the next run brings them back. Click to stand the save down.",
  "header.saveBtn": "Save set",
  "header.saveBtnArmed": "Set saved",

  // Saved session set
  "save.done": "Session set saved",
  "save.doneBody":
    "{n} background session(s) will be stopped when FleetView closes and brought back, where they left off, the next time it starts.",
  "save.none": "Nothing to save",
  "save.noneBody":
    "There are no background sessions running. Only sessions FleetView can respawn are saved; an interactive one belongs to the terminal that started it.",
  "save.off": "Save stood down",
  "save.offBody":
    "Sessions will be left running when FleetView closes, as usual.",
  "save.restored": "Session set restored",
  "save.restoredBody": "Brought back {n} of {total} saved session(s).",

  // History
  "history.title": "Session history",
  "history.hint":
    "Conversations that have already run. Picking one continues it in the background, in the directory it ran in, and opens it here.",
  "history.search": "Filter by prompt, path or branch",
  "history.loading": "Reading transcripts…",
  "history.none": "No past sessions found.",
  "history.noMatch": "Nothing matches that filter.",
  "history.noPrompt": "(no prompt)",
  "history.running": "running",
  "history.resuming": "resuming…",
  "history.close": "Close",

  // Filters
  "filter.placeholder": "Filter by name, project, branch or model",
  "filter.clear": "Clear",
  "filter.compact": "To compact",
  "filter.compactHint":
    "Only sessions carrying context it would be cheaper to compact or clear",

  // Columns
  "col.state": "State",
  "col.name": "Name",
  "col.project": "Project",
  "col.doing": "Doing",
  "col.context": "Context",
  "col.cpu": "CPU",
  "col.mem": "RAM",
  "col.source": "Source",
  "col.idle": "Idle",
  "col.uptime": "Uptime",
  "col.model": "Model",
  "col.branch": "Branch",
  "col.git": "Git",
  "col.effort": "Effort",
  "col.cache": "Cache",
  "col.burn": "Burn",
  "col.spend": "Tokens",
  "col.cost": "Cost",
  "col.actions": "Actions",
  "col.resize": "Drag to resize · double-click to reset",

  // Effort levels
  "effort.low": "Low",
  "effort.medium": "Medium",
  "effort.high": "High",
  "effort.xhigh": "Extra high",
  "effort.max": "Max",

  // States
  "state.working": "Working",
  "state.idle": "Idle",
  "state.needs_you": "Needs you",
  "state.permission": "Permission",
  "state.asleep": "Asleep",
  "state.unknown": "Unknown",

  // Sources
  "source.terminal": "Terminal",
  "source.vs_code": "VS Code",
  "source.jet_brains": "JetBrains",
  "source.fleet_view": "ClaudeFleetView",
  "source.unknown": "Unknown",

  // Table body
  "table.registryError": "Could not read the session registry: {error}",
  "table.emptyTitle": "No Claude Code session is running.",
  "table.emptyHint": "Sessions appear here as soon as they start. Watching {path}.",
  "table.noMatchTitle": "No session matches the filter.",
  "table.noMatchHintOne": "1 running session is hidden.",
  "table.noMatchHint": "{n} running sessions are hidden.",
  "table.noSample": "No sample yet",
  "table.compactNow":
    "Context is {pct}% full — every turn now pays to carry it. /compact or start a fresh session.",
  "table.compactIdle":
    "Idle {idle} with context {pct}% full — the next prompt pays for all of it. /clear before resuming.",
  "table.cacheHint":
    "{read} of {prompt} prompt tokens came from the cache, over {requests} requests. A low share means the prefix is being rewritten.",
  "table.cacheNone": "Nothing counted yet",
  "table.burnHint": "{rate} tokens/min — window full in about {eta}",
  "table.burnNoEta": "{rate} tokens/min",
  "table.burnWaiting": "Not enough samples yet",
  "table.spendHint": "{tokens} tokens over {requests} requests: {models}",
  "table.costHint":
    "Estimate at published Claude API rates: {models}. Partner platforms bill differently.",
  "table.costPartial": "Earlier turns were not counted, so this is a floor.",
  "table.costUnpriced": "No published rate on file for {models}.",
  "table.treeOne": "1 process in this session's tree",
  "table.tree": "{n} processes in this session's tree",
  "table.gitClean": "Clean: nothing uncommitted, nothing to push",
  "table.gitChangedOne": "1 uncommitted change",
  "table.gitChanged": "{n} uncommitted changes",
  "table.gitStaged": "{n} staged",
  "table.gitUnstaged": "{n} unstaged",
  "table.gitUntracked": "{n} untracked",
  "table.gitConflicts": "{n} conflicted",
  "table.gitAheadOne": "1 commit waiting to be pushed to {upstream}",
  "table.gitAhead": "{n} commits waiting to be pushed to {upstream}",
  "table.gitBehindOne": "1 commit on {upstream} that is not here yet",
  "table.gitBehind": "{n} commits on {upstream} that are not here yet",
  "table.gitInSync": "Level with {upstream}",
  "table.gitNoUpstream": "No upstream: this branch has never been pushed",
  "table.gitNone": "Not in a git repository, or git could not be read",
  "table.readOnly": "read-only",
  "table.remote": "RC",
  "table.auto": "↻{n}",
  "table.autoInfinite": "↻∞",
  "table.autoHint":
    "Auto-continue: {n} rounds left. Click to stop it.",
  "table.autoHintInfinite":
    "Auto-continue with no round limit. Click to stop it.",
  "table.remoteHint": "Remote Control: also drivable from claude.ai",
  "table.readOnlyHint": "Started outside ClaudeFleetView — observed only",
  "table.nameHintAttach": "Click to attach · pid {pid} · {version}",
  "table.nameHintShow": "Click to bring its window to the front · pid {pid} · {version}",
  "table.nameHintTranscript": "Asleep · click to read its conversation",

  // Actions
  "action.attach": "Attach",
  "action.shell": "Shell",
  "action.logs": "Logs",
  "action.transcript": "Transcript",
  "action.sleep": "Sleep",
  "action.wake": "Wake",
  "action.stop": "Stop",
  "action.respawn": "Respawn",
  "action.remove": "Remove",
  "action.show": "Show",
  "action.showHint": "Bring this session's window to the front",
  "action.showHintAttach":
    "No window of its own: opens it in the terminal below",
  "action.transcriptHint":
    "Read the conversation itself, from the session's own transcript. Works while it is asleep.",
  "action.sleepHint":
    "Stop the process but keep the session here. Its memory is given back and it lets go of the daemon; Wake continues the conversation where it left off.",
  "action.wakeHint":
    "Start this session again and continue the conversation where it left off.",
  "warn.stop":
    "The session stops where it is. Unsaved work in its tools is lost, and the record stays so it can be respawned.",
  "warn.remove":
    "The session and its stored output are deleted. This cannot be undone.",
  "warn.removeAsleep":
    "The row goes; the conversation stays in History and can be continued from there.",

  // Reports
  "report.logs": "Logs · {name}",
  "report.transcript": "Transcript · {name}",
  "report.noTranscript":
    "No transcript recorded for this session yet.",
  "report.noOutput": "(no output yet)",
  "report.started": "Started {id}",
  "report.stopped": "Stopped",
  "report.respawned": "Respawned",
  "report.removed": "Removed",
  "report.slept": "Asleep",
  "report.sleptBody":
    "{name} has stopped and is still listed. Wake it to continue the conversation.",
  "report.discarded": "Dropped from the list",
  "report.discardedBody":
    "{name} was not woken. The conversation is still in History.",
  "report.failed": "{action} failed",
  "report.unavailable": "{action} unavailable",
  "report.noJobId":
    "This session has no background job id, so the CLI cannot address it.",
  "report.dismiss": "Dismiss",
  "confirm.title": "{action} “{name}”?",
  "confirm.cancel": "Cancel",

  // Footer
  "footer.manage": "Writes enabled · stop and remove are confirmed",

  // Terminal
  "term.shell": "Shell",
  "term.attach": "Attached",
  "term.starting": "starting",
  "term.live": "live",
  "term.exited": "exited",
  "term.failed": "failed",
  "term.exitCode": "exit code {code}",
  "term.detached": "— session detached —",
  "term.resize": "Drag to resize — arrow keys also work",
  "term.copy": "Copy",
  "term.copied": "Copied",
  "term.copyHint":
    "Copy the selection, or the whole screen when nothing is selected — Shift+drag selects while a session has the mouse",
  "term.detach": "Detach",
  "term.detachHint": "Kill this terminal",
  "term.hide": "Hide",
  "term.hideHint": "Close the pane; the terminal keeps running",
  "term.max": "Full screen",
  "term.maxHint": "Fill the window with the terminal",
  "term.restore": "Restore",
  "term.restoreHint": "Back to the panel's own height",

  // New session
  "new.title": "Start a background session",
  "new.hint":
    "Runs claude --bg in the directory below. It keeps running after ClaudeFleetView closes.",
  "new.cwd": "Working directory",
  "new.browse": "Browse…",
  "new.browseHint": "Pick a folder",
  "new.save": "Save this directory",
  "new.unsave": "Remove from saved directories",
  "new.prompt": "First prompt",
  "new.optional": "optional",
  "new.promptPlaceholder": "What should it do?",
  "new.model": "Model",
  "new.effort": "Effort",
  "new.default": "Default",
  "new.name": "Session name",
  "new.namePlaceholder": "named from what it does, unless set",
  "new.auto": "Auto-continue",
  "new.autoHint":
    "The session is started with a protocol: finish a phase, write the state to a file, leave a handoff block, and stop. ClaudeFleetView then sends /clear and that handoff back, so the next phase starts in a fresh context. It stops when the session reports the job done, when the rounds run out, or whenever it asks a question or needs a permission.",
  "new.autoNeedsTask":
    "Auto-continue needs a first prompt: the protocol is attached to it.",

  "new.autoRounds": "Rounds",
  "new.autoUnlimited": "No limit",
  "new.autoUnlimitedHint":
    "Keeps going until you stop it from the row. Nothing tells ClaudeFleetView the work is finished, so an unattended session can keep paying for rounds it no longer needs.",
  "new.remote": "Remote Control",
  "new.remoteHint":
    "Hands the session to Remote Control as it starts, so it can be driven from claude.ai as well as from here.",
  "new.remoteName": "Remote Control name",
  "new.remoteNamePlaceholder": "defaults to the directory name",
  "new.start": "Start",
  "new.starting": "Starting…",
  "new.cancel": "Cancel",

  // Settings
  "set.title": "Settings",
  "set.close": "Close",
  "set.tab.general": "General",
  "set.tab.fleet": "Fleet",
  "set.tab.sessions": "Sessions",
  "set.tab.table": "Table",
  "set.tab.dirs": "Directories",
  "set.general": "General",
  "set.theme": "Theme",
  "set.theme.system": "System",
  "set.theme.light": "Light",
  "set.theme.dark": "Dark",
  "set.density": "Density",
  "set.density.compact": "Compact",
  "set.density.normal": "Normal",
  "set.density.relaxed": "Relaxed",
  "set.density.fit": "Fit",
  "set.density.fitHint":
    "Each row is as tall as its Doing text needs — short lines stay on one line, long ones wrap instead of being cut off.",
  "set.newSession": "New session defaults",
  "set.fleet": "Fleet",
  "set.onClose": "On close",
  "set.autoSleepTitle": "Auto-sleep",
  "set.autoSave": "Sleep and save the fleet on close",
  "set.autoSaveHint":
    "When FleetView closes, every background session is put to sleep and the set is written down; the next start brings them all back where they left off. On by default. Switch it off to get the manual save button back in the header.",
  "set.autoSleep": "Auto-sleep idle sessions",
  "set.autoSleepDelay": "Idle minutes first",
  "set.autoSleepNow": "0 = as soon as it finishes",
  "set.autoSleepHint":
    "A session of ours that has gone idle is put to sleep: its memory and daemon connection are given back and the conversation is kept. One that is working, or waiting for an answer, is left alone. Wake it to carry on. The delay is how long it must have been quiet first — 0 sleeps it the moment the work is done.",
  "set.notifyTitle": "Notifications",
  "set.notify": "Show Windows notifications",
  "set.notifyHint":
    "A desktop toast when a session needs you. Off by default. Only this machine is told — nothing is sent anywhere, and nothing can be answered from the toast itself.",
  "set.notifyNeedsYou": "Waiting on you",
  "set.notifyPermission": "Permission needed",
  "set.notifyFinished": "Finished",
  "set.notifyFinishedHint":
    "A session of ours reporting the job done, or going idle. Sessions started elsewhere go idle between every question their own user asks, so they are left alone.",
  "set.notifyDied": "Died",
  "set.notifyDiedHint":
    "A session of ours that is gone without having been put to sleep.",
  "set.notifyContext": "Context 85% full",
  "set.notifyContextHint":
    "A long session crosses this on its way to doing nothing wrong, so it starts off. 95% is announced too once this is on.",
  "set.notifySound": "Sound",
  "set.notifyHidden": "Only when the window is not in front",
  "set.notifyHiddenHint":
    "Nothing is sent while you are looking at the panel: the row is already on screen. Switch this off to be told either way.",
  "set.notifyCooldown": "Seconds between toasts",
  "set.notifyCooldownHint":
    "Per session, whatever happened: a session that finishes and goes idle produces two events and the same news. The same event again is held back for ten minutes even after this has passed.",
  "set.notifyDevHint":
    "In a development build Windows may show these under the wrong application name, or not at all. An installed build is the one to judge it by.",

  // The drawer the feed and the diff share
  "drawer.feed": "Feed",
  "drawer.feedHint":
    "What has happened, newest first: sessions starting, stopping, asking for something and going quiet.",
  "drawer.diff": "Diff",
  "drawer.diffHint": "What the selected session's repository has changed, file by file.",
  "drawer.queue": "Queue",
  "drawer.queueHint":
    "Work lined up to run: a directory and a prompt each, started in order as sessions finish.",
  "drawer.close": "Close",
  "drawer.width": "Drag to resize",

  // Feed
  "feed.open": "Feed",
  "feed.openHint":
    "What has happened, newest first: sessions starting, stopping, asking for something and going quiet. Kept on this machine only.",
  "diff.open": "Diff",
  "diff.openHint":
    "What the selected session's repository has changed \u2014 the file list behind the Git column, and any file's diff.",
  "feed.empty": "Nothing recorded yet.",
  "feed.emptyHint":
    "Events are recorded from the moment FleetView starts. The sessions running when it opened are not announced — there would be nothing to say about them yet.",
  "feed.noMatch": "Nothing matches that filter.",
  "feed.all": "All",
  "feed.allHint": "Show every kind of event",
  "feed.onlyOne": "Only {name}",
  "feed.allSessions": "Every session",
  "feed.clear": "Clear",
  "feed.clearHint":
    "Forget every recorded event, here and on disk. The sessions themselves are untouched.",
  "feed.cleared": "Feed cleared",
  "feed.folded": "+{n} more",
  "feed.gone": "(session is gone)",

  // Diff panel
  "diff.unstaged": "Working tree",
  "diff.unstagedHint": "Changes not staged yet, and files git is not tracking",
  "diff.staged": "Staged",
  "diff.stagedHint": "What a commit would record right now",
  "diff.noSession": "No session selected.",
  "diff.noSessionHint": "Pick a row in the table; the diff follows the selection.",
  "diff.clean": "Nothing to show for {name}.",
  "diff.cleanTree": "The working tree matches the index, and there are no untracked files.",
  "diff.cleanStaged": "Nothing is staged.",
  "diff.binary": "binary",
  "diff.binaryBody": "A binary file: git reports that it changed, not how.",
  "diff.emptyBody": "git reported no changes for this file.",
  "diff.context": "{n} lines",
  "diff.contextHint": "How many unchanged lines to show around each change",
  "diff.wrap": "Wrap",
  "diff.wrapHint": "Wrap long lines instead of scrolling sideways",
  "diff.tooManyFiles": "More files have changed than are shown here.",
  "diff.tooLong": "This diff is longer than the panel will show; the rest is cut off.",

  // Feed rows — one line per kind, as the drawer reads it out
  "feed.started": "started",
  "feed.stateChanged": "{from} → {to}",
  "feed.doing": "{what}",
  "feed.finished": "reported the job done",
  "feed.vanished": "is gone",
  "feed.slept": "put to sleep",
  "feed.woke": "woken",
  "feed.contextCrossed": "context {pct}% full",
  "feed.gitChanged": "working tree changed",
  "feed.unknown": "something else happened",

  // And the same nine as filter chips, where a row's wording would read as a
  // sentence fragment with the placeholders cut out of it
  "feed.k.started": "Started",
  "feed.k.stateChanged": "State",
  "feed.k.doing": "Steps",
  "feed.k.finished": "Finished",
  "feed.k.vanished": "Gone",
  "feed.k.slept": "Slept",
  "feed.k.woke": "Woke",
  "feed.k.contextCrossed": "Context",
  "feed.k.gitChanged": "Git",

  // Queue
  "queue.open": "Queue",
  "queue.openHint":
    "Work lined up to run: a directory and a prompt each. A job is started when a slot is free and, if it waits for another, when that one has finished.",
  "queue.add": "+ Add job",
  "queue.close": "Close",
  "queue.addJob": "Add to queue",
  "queue.saveEdit": "Save",
  "queue.cwd": "Working directory",
  "queue.prompt": "Prompt",
  "queue.promptPlaceholder": "What this job should do, in one prompt",
  "queue.dependsOn": "Runs after",
  "queue.dependsNone": "Nothing — as soon as a slot is free",
  "queue.needsCwd": "A working directory is required.",
  "queue.needsPrompt": "A job needs a prompt: it is what the session is started with.",
  "queue.limit": "{n} at a time",
  "queue.limitHint":
    "How many jobs run at once, from Settings. Two jobs never run in the same directory, whatever this says.",
  "queue.empty": "Nothing queued.",
  "queue.emptyHint":
    "A job is a directory and a prompt. It starts a background session of its own when a slot is free, and the next job waits until this one has gone quiet.",
  "queue.waiting": "waiting",
  "queue.after": "after “{what}”",
  "queue.afterMissing": "waiting for a job that is not here",
  "queue.afterStuck": "waiting for a job that will not finish",
  "queue.opening": "starting…",
  "queue.sessionGone": "session is gone",
  "queue.done": "done {when}",
  "queue.failed": "failed {when}",
  "queue.cancelled": "cancelled {when}",
  "queue.status.pending": "Waiting its turn",
  "queue.status.running": "Running",
  "queue.status.done": "Finished",
  "queue.status.failed": "Its session went away before it said it had finished",
  "queue.status.cancelled": "Stopped by you",
  "queue.up": "Move earlier",
  "queue.down": "Move later",
  "queue.edit": "Edit",
  "queue.remove": "Remove from the list",
  "queue.cancelHint":
    "Stop this job. A waiting job never runs; a running one is left to whatever it is doing — the queue stops watching it, and stopping the session is the row's own Stop button.",

  "set.queueTitle": "Queue",
  "set.concurrency": "Jobs at a time",
  "set.concurrencyHint":
    "How many queued jobs may run at once. Each one is a background session with a model behind it, so this is a bill as well as a load; two jobs never run in the same directory whatever this says.",
  "set.queueHint":
    "A job is finished when its session reports it, or when the session has been idle, with nothing pending, for eight seconds. Anything waiting on a person — a question, a permission prompt, a sleeping session — holds the whole queue until it is dealt with. Those timings are not settings: starting a job over an unfinished one is the one failure here worth guarding.",

  "set.drawerTitle": "Drawer",
  "set.drawerOpen": "Show the drawer",
  "set.drawerHint":
    "The panel on the right edge, shared by the feed and the diff. The header's two buttons open it on one or the other; drag its left edge to resize it.",
  "set.diffContext": "Context lines in a diff",
  "set.diffWrap": "Wrap long lines in a diff",
  "set.diffHint":
    "The diff follows the table's selection and reads the repository the session is in, taking no lock the session's own tooling would want. The file list is re-read while the panel is open; one file is read when you click it, and cut off past 2000 lines or 200 KB.",
  "set.feedKeep":
    "Up to 2000 events are kept in memory and in feed.jsonl next to the other state files, rotated at 5 MB or seven days. A session's steps are capped at six a minute, so a busy one cannot push the rest of the fleet out of the record.",

  "set.terminal": "Terminal",
  "set.termAutoHide": "Hide the panel when you click elsewhere",
  "set.termAutoHideHint":
    "The terminal panel closes as soon as you click outside it. The session keeps running — the panel comes back where it was. Turn this off to keep it open while you work in the table.",
  "set.newSessionRemote": "Remote Control",
  "set.newSessionHint":
    "What the start dialog opens with. Routine jobs started on a smaller model, or at low effort, cost a fraction of ones started at the defaults.",
  "set.actions": "Row buttons",
  "set.actionsHint":
    "Which controls each row carries. One switched off is not drawn, and the column narrows by what it took.",
  "set.columns": "Columns",
  "set.columnsHint":
    "State and Name always stay. Drag a row to reorder it. Drag the edge of a header to resize a column; double-click it to put the width back.",
  "set.drag": "Drag to reorder",
  "set.widthsReset": "Reset column widths",
  "set.widthsCustom": "{n} column widths changed",
  "set.widthsDefault": "Every column is at its default width.",
  "set.moveLeft": "Move left",
  "set.moveRight": "Move right",
  "set.windows": "Context window",
  "set.windowsHint":
    "No session records the window it started with, so ClaudeFleetView infers the smallest tier the transcript fits. Pin one to measure against it instead.",
  "set.anyModel": "All models",
  "set.storedIn": "Stored in {path}",
  "set.inferred": "Inferred",
  "set.dirs": "Saved directories",
  "set.dirsHint":
    "Offered when a session is started, in this order. The fleet's own directories are suggested anyway; these stay after the last session in them ends.",
  "set.dirsEmpty": "Nothing saved yet.",
  "set.dirsAdd": "Add",
  "set.dirsPlaceholder": "C:\\Projects\\example",
  "set.dirsRemove": "Remove",
  "set.accounts": "Accounts",
  "set.accountsHint":
    "Each Claude account keeps its own configuration directory, and the header shows a pair of gauges for each one listed here. With nothing listed, the one account the CLI itself uses is shown — which is what every earlier version showed.",
  "set.accountsEmpty":
    "One account: whichever directory the CLI uses itself.",
  "set.accountsDefaultDir": "the CLI's own directory",
  "set.accountsName": "Name",
  "set.accountsNamePlaceholder": "work",
  "set.accountsDirPlaceholder": "C:\\Users\\you\\.claude-work",
  "set.accountsAdd": "Add account",
  "set.accountsRemove": "Remove account",
  "set.accountsFull": "That is as many accounts as the header will read.",
  "set.accountsSessions":
    "Only the allowance is read per account. The session list is still the one account's — a second account's sessions are not shown yet.",
  "set.moveUp": "Move up",
  "set.moveDown": "Move down",
} as const;

export type Key = keyof typeof en;

/** `{name}` placeholders are filled from `vars`; an unknown one is left as it
 *  is rather than printed as "undefined". */
function fill(template: string, vars?: Record<string, string | number>): string {
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (whole, name) =>
    name in vars ? String(vars[name]) : whole
  );
}

export function t(key: Key, vars?: Record<string, string | number>): string {
  return fill(en[key], vars);
}

/** Whether a key built at runtime is one the dictionary has. A value that
 *  arrives from a transcript is not ours to trust as a key. */
export function has(key: string): key is Key {
  return key in en;
}

/** Plural where the two forms differ by more than a number: English needs
 *  "is"/"are", so the choice lives in the dictionary rather than in the
 *  markup. */
export function tn(one: Key, many: Key, n: number): string {
  return t(n === 1 ? one : many, { n });
}
