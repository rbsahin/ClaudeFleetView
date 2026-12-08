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
  "header.newSession": "+ New session",
  "header.history": "History",
  "header.historyHint":
    "Past conversations on this machine. Picking one continues it in the background and opens it here.",
  "header.settings": "Settings",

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

  // Actions
  "action.attach": "Attach",
  "action.shell": "Shell",
  "action.logs": "Logs",
  "action.stop": "Stop",
  "action.respawn": "Respawn",
  "action.remove": "Remove",
  "action.show": "Show",
  "action.showHint": "Bring this session's window to the front",
  "action.showHintAttach":
    "No window of its own: opens it in the terminal below",
  "warn.stop":
    "The session stops where it is. Unsaved work in its tools is lost, and the record stays so it can be respawned.",
  "warn.remove":
    "The session and its stored output are deleted. This cannot be undone.",

  // Reports
  "report.logs": "Logs · {name}",
  "report.noOutput": "(no output yet)",
  "report.started": "Started {id}",
  "report.stopped": "Stopped",
  "report.respawned": "Respawned",
  "report.removed": "Removed",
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
  "term.detach": "Detach",
  "term.detachHint": "Kill this terminal",
  "term.hide": "Hide",
  "term.hideHint": "Close the pane; the terminal keeps running",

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
