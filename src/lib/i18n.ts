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
  "table.armHint":
    "Start auto-continue on this session. It is told the handoff protocol first, as a message you will see in its transcript.",
  "table.arm": "↻+",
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
  "action.waking": "Waking…",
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
  "action.wakingHint":
    "The CLI is resuming the conversation. A long one takes a while; the row turns live when it is up.",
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
  "confirm.again": "Don’t ask me again",
  "confirm.againHint":
    "Run this action on the first click from now on. Settings › Fleet puts every confirmation back.",

  // Footer
  "footer.manage": "Writes enabled · stop and remove are confirmed",

  // Terminal
  // The session view
  "sess.title": "Session",
  "sess.you": "You",
  "sess.claude": "Claude",
  "sess.thought": "Thought",
  "sess.running": "running",
  "sess.failed": "failed",
  "sess.working": "Working",
  "sess.loading": "Reading the transcript",
  "sess.empty": "Nothing recorded yet. Say something below.",
  "sess.earlier": "— earlier turns not shown —",
  "sess.placeholder": "Say something to this session…",
  "sess.waking": "Opening the session…",
  "sess.sending": "sending",
  "sess.notSeen": "not seen by the session",
  "sess.notSeenHint":
    "It went down the pipe, but the session has not written it down. It may still be busy with the turn before it — or it was typed into a prompt that was not listening yet. Send it again, or open the terminal and look.",
  "sess.retry": "Send again",
  "sess.dismiss": "Dismiss",
  "sess.attachments": "Attached to the next message",
  "sess.removeFile": "Remove {name}",
  "sess.fileFailed": "could not be read",
  "sess.link.starting": "connecting",
  "sess.link.failed": "no connection",
  "sess.link.exited": "detached",
  "sess.link.noreach": "read only",
  "sess.noreach": "This session can only be read from here",
  "sess.noreachHint":
    "It was started outside FleetView, so there is no job to attach to and nothing to type into: the only keyboard it has is the terminal it was started in. Everything it writes still shows up here.",
  "sess.send": "Send",
  "sess.asks": "Waiting to run",
  "sess.pickMany": "more than one can be picked",
  "sess.confirm": "Send the picks",
  "sess.moreQuestions":
    "{n} more question(s) follow this one. They are asked in turn, so the next appears once this is answered.",
  "slash.source.builtin": "built in",
  "slash.source.project": "project",
  "slash.source.user": "yours",
  "slash.source.skill": "skill",
  "slash.source.plugin": "plugin",
  "sess.allow": "Allow",
  "sess.deny": "Deny",
  "term.session": "Conversation",
  "term.sessionHint":
    "Go back to the drawn conversation for this session. The same session either way — this panel is the character grid it paints, that one is its transcript, read and drawn here.",
  "sess.terminal": "Terminal",
  "sess.terminalHint":
    "The raw terminal for this session — the TUI as it draws itself.",
  "sess.view": "Open a session as",
  "sess.view.session": "A conversation",
  "sess.view.terminal": "A terminal",
  "sess.viewHint":
    "The conversation view draws the session from its transcript: prompts, answers and tool calls as cards, with one box to type in. The terminal is `claude attach` itself — everything the TUI draws, including the parts nothing else can show.",

  "term.shell": "Shell",
  "term.attach": "Attached",
  "term.starting": "starting",
  "term.live": "live",
  "term.exited": "exited",
  "term.failed": "failed",
  "term.exitCode": "exit code {code}",
  "term.detached": "— session detached —",
  "term.resize": "Drag to resize — arrow keys also work",
  "term.copied": "Copied",
  // Right-click menu
  "term.menu.copy": "Copy",
  "term.menu.copyHint": "Copy what is selected",
  "term.menu.copyNothing":
    "Nothing is selected. Drag over the screen to pick out a line, then copy it.",
  "term.menu.paste": "Paste",
  "term.menu.selectAll": "Select all",
  "term.menu.clear": "Clear screen",
  "term.menu.attach": "Attach file…",
  "term.menu.mouse": "Mouse selects text",
  "term.mouseSelectHint":
    "The mouse belongs to the panel: drag to select, double-click a word, triple-click a line, right-click to copy. Mouse reporting is off, so the session is not being clicked on.",
  "term.mouseSessionHint":
    "The mouse belongs to the session: clicks and drags are reported to it. Nothing in the screen can be selected while this is on.",
  "term.detach": "Detach",
  "term.detachHint":
    "End the attach client. The session keeps running and can be attached to again.",
  "term.detachTitle": "Detach from “{name}”?",
  "term.detachBody":
    "This closes the attach client. The session itself keeps running, and Attach opens it again.",
  // The same button over a plain shell, where there is no session behind it:
  // what it ends is the shell and whatever is running in it.
  "term.kill": "Kill",
  "term.killHint": "End this shell and whatever is running in it",
  "term.killTitle": "Kill the shell in “{name}”?",
  "term.killBody":
    "The shell and anything running in it are ended. Unsaved work in a program running here is lost.",
  "term.closeFailed": "could not be closed: {error}",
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
  "new.tabSingle": "Single",
  "new.tabBulk": "Bulk",
  "new.bulkHint":
    "Open several sessions in one directory at once. No first prompt and no auto-continue: they start idle, named by the counter, and wait for you.",
  "new.bulkCount": "Sessions",
  "new.bulkName": "Name pattern",
  "new.bulkNamePlaceholder": "SessionName-#",
  "new.bulkNameHint":
    "A run of # is the counter, as wide as the run: name-# numbers them 1, 2, 3; name-### numbers them 001, 002, 003.",
  "new.bulkPreview": "First: {first} · last: {last}",
  "new.bulkStart": "Start {n}",
  "new.bulkStarting": "Starting {i} of {n}…",
  "new.bulkFailed": "{n} of {total} did not start:",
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
  "set.tab.diag": "Diagnostics",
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
  "set.confirmTitle": "Confirmations",
  "set.confirmAll": "Every confirmation is asked",
  "set.confirmSome": "{n} confirmation(s) silenced",
  "set.confirmRestore": "Ask me again",
  "set.confirmHint":
    "Destructive actions — stop, remove, clearing the queue, detaching or killing a terminal — ask first. A dialog dismissed with “Don’t ask me again” stops asking and runs on the first click; this puts them all back.",
  "set.notifyTitle": "Notifications",
  "set.notify": "Windows notifications",
  "set.notifyHint":
    "A desktop toast when a session needs an answer, finishes, or stops unexpectedly. Local only: nothing is sent anywhere, and the toast has no Allow/Deny buttons — clicking it brings FleetView forward and selects the session so you can answer it there.",
  "set.notifyNeedsYou": "Waiting on you",
  "set.notifyFinished": "Work finished",
  "set.notifyDied": "Session stopped",
  "set.notifyContext85": "Past 85% context",
  "set.notifySound": "Play a sound",
  "set.notifyOnlyWhenHidden": "Only when FleetView is in the background",
  "set.notifyOnlyWhenHiddenHint":
    "With this on, nothing is shown while the FleetView window has focus — you are already looking at the table.",
  "set.notifyCooldown": "Quiet seconds per session",
  "set.notifyCooldownHint":
    "The shortest gap between two toasts about the same session, so a session changing state several times in a row is one interruption. 0 shows every one.",
  "set.notifyDev":
    "In a development build a toast may not appear, or may appear under another application's name. The installed build is the one to judge it by.",

  // Diagnostics: the log the user switches on when something is wrong, and
  // sends. See `log.rs` for what is written and `log.ts` for what the panel
  // adds to it.
  "set.logTitle": "Diagnostic log",
  "set.log": "Write a diagnostic log",
  "set.logHint":
    "Off by default. With it on, FleetView writes down what it does — sessions starting and stopping, commands and how long they took, errors, and anything that went quiet — in one plain-text file per hour. Turn it on, reproduce the problem, then send the log: it is what makes a fault on your machine readable on ours.",
  "set.logPrivacy":
    "Prompts, conversations and terminal output are never written down. Paths, session names, timings and error messages are. Read the file before sending it if you would rather be sure — it is plain text.",
  "set.logLevel": "Detail",
  "set.logLevel.error": "Errors",
  "set.logLevel.warn": "Warnings",
  "set.logLevel.info": "Normal",
  "set.logLevel.debug": "Detailed",
  "set.logLevelHint":
    "Normal is the one to leave on. Detailed adds every call between the window and the host, which is what to switch to when the panel itself stops answering — it is also by far the largest.",
  "set.logDir": "Folder",
  "set.logDirHint":
    "Where the hourly files go. Left empty it is FleetView's own folder, which is where the button below leads.",
  "set.logDirDefault": "Default",
  "set.logDirBrowse": "Browse…",
  "set.logRetention":
    "One file per hour, kept for {n} hours — anything older is deleted, so this can be left on.",
  "set.logFiles": "{n} file(s), {size}",
  "set.logNone": "Nothing written yet.",
  "set.logUnwritable":
    "That folder cannot be written to, so nothing is being logged. Pick another one, or go back to the default.",
  "set.logOpen": "Open folder",
  "set.logBundle": "Save as one file",
  "set.logBundleHint":
    "Writes every kept hour into a single text file and opens the folder with it selected: the one file to attach to a message.",
  "set.logBundleDone": "Written: {path}",
  "set.logClear": "Delete the logs",
  "set.logClearWarn": "Delete every log file in this folder?",
  "set.logRefresh": "Refresh",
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

  "diff.open": "Diff",
  "diff.openHint":
    "What the selected session's repository has changed — the file list behind the Git column, and any file's diff.",

  // Diff panel
  "diff.unstaged": "Working tree",
  "diff.unstagedHint": "Changes not staged yet, and files git is not tracking",
  "diff.staged": "Staged",
  "diff.stagedHint": "What a commit would record right now",
  "diff.noSession": "Nowhere to look.",
  "diff.noSessionHint":
    "Pick a row in the table, or point the panel at a directory below.",
  "diff.follow": "Selected row — {name}",
  "diff.followNone": "Selected row (none selected)",
  "diff.whereHint":
    "Which working tree to read. The selected row by default; pick a directory to stay on it while the selection moves.",
  "diff.whereSessions": "Session directories",
  "diff.whereDirs": "Other directories",
  "diff.browse": "Browse…",
  "diff.browseHint": "Point the panel at any directory on disk",
  "diff.unpin": "Clear",
  "diff.unpinHint": "Follow the selected row again",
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

  // Queue
  "queue.open": "Queue",
  "queue.openHint":
    "Work lined up to run: a directory and a prompt each. A job is started when a slot is free and, if it waits for another, when that one has finished.",
  "queue.add": "+ Add job",
  "queue.clear": "Clear all",
  "queue.clearHint":
    "Remove every job from the list. Anything still waiting or running is cancelled first; a running session itself keeps going, and stopping it is the row's own Stop button.",
  "queue.clearTitle": "Clear the queue?",
  "queue.clearBody":
    "Every job is removed from the list, waiting and finished alike. Jobs still running are cancelled, but their sessions carry on — stop those from the table. This cannot be undone.",
  "queue.clearConfirm": "Clear all",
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
    "The panel on the right edge, shared by the feed, the diff and the queue. The header's three buttons open it on one of them; drag its left edge to resize it.",
  "set.feedKeep":
    "Up to 2000 events are kept in memory and in feed.jsonl next to the other state files, rotated at 5 MB or seven days. A session's steps are folded past twelve a minute, so a busy one cannot push the rest of the fleet out of the list.",
  "set.diffContext": "Context lines in a diff",
  "set.diffWrap": "Wrap long lines in a diff",
  "set.diffHint":
    "The diff follows the table's selection and reads the repository the session is in, taking no lock the session's own tooling would want. The file list is re-read while the panel is open; one file is read when you click it, and cut off past 2000 lines or 200 KB.",
  "set.terminal": "Terminal",
  "set.termAutoHide": "Hide the panel when you click elsewhere",
  "set.termMouse": "In the screen, the mouse",
  "set.termMouse.select": "Selects text",
  "set.termMouse.session": "Drives the session",
  "set.termMouseHint":
    "An attached session asks for every click, which is what stops a drag from ever selecting anything. Leaving the mouse with the panel switches that reporting off — copying works the way it does in any other terminal, and the session is driven from the keyboard, which is how a TUI is driven anyway.",
  "set.termAttach": "Attached files enter the prompt as",
  "set.termAttach.path": "A quoted path",
  "set.termAttach.mention": "@path",
  "set.termAttach.off": "Off",
  "set.termLook": "How the attached screen looks",
  "set.termLookHint":
    "Applied to the terminal that is already open — nothing is cleared and the scrollback stays where it is.",
  "set.termFont": "Text size",
  "set.termFontHint":
    "Point size of the attached screen, apart from the rest of the panel. 9 to 20.",
  "set.termSpacing": "Row spacing",
  "set.termSpacing.tight": "Tight",
  "set.termSpacing.normal": "Normal",
  "set.termSpacing.airy": "Airy",
  "set.termSpacingHint":
    "Tight is the default and the honest one: Claude Code draws its boxes out of characters, and anything looser opens a hairline in every border it draws.",
  "set.termCursor": "Caret",
  "set.termCursor.bar": "Bar",
  "set.termCursor.block": "Block",
  "set.termCursor.underline": "Underline",
  "set.termBlink": "Blink the caret",
  "set.termBlinkHint":
    "Off is the calmer screen; on is the one you can find in a wall of output.",
  "set.termAttachHint":
    "What the Attach button and a file dropped on the panel write into the input line. “@path” is Claude Code's own file mention, which asks it to read the file; a quoted path is what a shell takes. Off takes the button and the drop target away.",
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

  // Arming a running session
  "arm.title": "Auto-continue {name}",
  "arm.body":
    "FleetView will clear this session and hand it its own handoff whenever it finishes a phase. The protocol that asks for those handoffs is sent to the session now, as an ordinary message — whatever it is working on is kept.",
  "arm.confirm": "Start",

  // Feed
  "feed.title": "Activity",
  "feed.hint":
    "What the fleet did, newest first. Only what changed: a session rewriting the same step produces one line.",
  "feed.empty": "Nothing yet. Lines appear as sessions change state.",
  "feed.noMatch": "Nothing matches that filter.",
  "feed.clear": "Clear",
  "feed.clearHint":
    "Forget every recorded event, here and on disk. The sessions themselves are untouched.",
  "feed.dropped": "{n} older line(s) dropped — the panel keeps the last 2000.",
  "feed.open": "Activity",
  "feed.openHint":
    "What the fleet did, newest first. Lines last until FleetView is closed.",
  "feed.allSessions": "All sessions",
  "feed.started": "Appeared",
  "feed.stateChanged": "{from} → {to}",
  "feed.finished": "Said the job is done",
  "feed.vanished": "Gone",
  "feed.slept": "Put to sleep",
  "feed.woke": "Woken",
  "feed.contextCrossed": "Past {percent}% of its context window",
  "feed.gitChanged": "Working tree changed",
  "feed.folded": "+{n} more steps",
  "feed.kind.started": "Appeared",
  "feed.kind.stateChanged": "State changes",
  "feed.kind.doing": "Steps",
  "feed.kind.finished": "Finished",
  "feed.kind.vanished": "Gone",
  "feed.kind.slept": "Slept",
  "feed.kind.woke": "Woken",
  "feed.kind.contextCrossed": "Context",
  "feed.kind.gitChanged": "Git",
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
