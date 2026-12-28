<script lang="ts">
  import { call, subscribe } from "./lib/rpc";
  import StateBadge from "./lib/StateBadge.svelte";
  import ContextMeter from "./lib/ContextMeter.svelte";
  import HostBar from "./lib/HostBar.svelte";
  import Settings from "./lib/Settings.svelte";
  import SessionPane from "./lib/Session.svelte";
  import Terminal from "./lib/Terminal.svelte";
  import NewSession from "./lib/NewSession.svelte";
  import History from "./lib/History.svelte";
  import Diff from "./lib/Diff.svelte";
  import Drawer from "./lib/Drawer.svelte";
  import Queue from "./lib/Queue.svelte";
  import ArmSession from "./lib/ArmSession.svelte";
  import Confirm from "./lib/Confirm.svelte";
  import FeedPanel from "./lib/FeedPanel.svelte";
  import type { WatchEvent } from "./lib/feed";
  import { ingest, loadFeed } from "./lib/feed.svelte";
  import { t, tn } from "./lib/i18n";
  import {
    describe,
    install as installLog,
    logError,
    logInfo,
    noteEvent,
  } from "./lib/log";
  import {
    actionHint,
    actionLabel,
    actionWarning,
    CONTROL_WIDTH,
    DESTRUCTIVE,
    type RowControl,
    allowed,
    discardSleeping,
    isAsleep,
    isBackground,
    sleepSession,
    wakeSession,
    removeSession,
    respawnSession,
    sessionLogs,
    sessionTranscript,
    stopSession,
    terminalClose,
    terminalKeys,
    type Action,
    type SpawnResult,
  } from "./lib/manage";
  import {
    COLUMN_DEF,
    confirmSkipped,
    isPinned,
    loadPrefs,
    persist,
    prefs,
    resetActWidth,
    resetColWidth,
    setActWidth,
    setColWidth,
    setDrawerOpen,
    setDrawerTab,
    widthFloor,
    widthOf,
    windowFor,
    type ColumnKey,
    type ConfirmKey,
    type DrawerTab,
    type SessionView,
  } from "./lib/prefs.svelte";
  import { arrange, compactAdvice, gitHint, gitMarks, projectLabel } from "./lib/view";
  import {
    armRestore,
    disarmRestore,
    pending as toRestore,
    resume,
    takeRestore,
  } from "./lib/restore";
  import {
    arm,
    armed,
    armRunning,
    disarm,
    keyOf,
    tick,
  } from "./lib/autocontinue";
  import { pending as queued, queue, startQueue } from "./lib/jobs.svelte";
  import { noteWake, tick as autoSleepTick } from "./lib/autosleep";
  import { estimate, formatUsd, type Estimate } from "./lib/cost";
  import { etaMs, formatEta, formatRate, rate, sample } from "./lib/burn";
  import {
    formatBytes,
    formatEffort,
    formatPct,
    formatTokens,
    relativeTime,
    usageTotals,
    SOURCE_GLYPH,
    type HostMetrics,
    type AccountQuota,
    type MetricsPayload,
    type ProcMetrics,
    type Session,
    type SessionState,
  } from "./lib/types";

  let sessions = $state<Session[]>([]);
  let host = $state<HostMetrics | null>(null);
  let quotas = $state<AccountQuota[]>([]);
  // Keyed by pid, as the sampler sends it: resource samples arrive on their
  // own 2 s timer, independent of the session list, and are merged per row.
  let procs = $state<Record<string, ProcMetrics>>({});
  let selected = $state<string | null>(null);
  /** The selected row itself, for the panels that work on one session. Null
   *  when nothing is selected, and also when the selected session has since
   *  ended: a stale row would send the diff panel at a directory nobody is
   *  working in. */
  const selectedSession = $derived(
    sessions.find((s) => s.sessionId === selected) ?? null
  );
  let error = $state<string | null>(null);
  let claudeHome = $state<string | null>(null);
  let settingsOpen = $state(false);
  // The saved session set: armed by the Save button — or kept armed for us by
  // `prefs.autoSave` — and consumed on the next start. `savedCount` is only
  // what the button's tooltip says.
  let saveArmed = $state(false);
  let savedCount = $state(0);
  /** Whether the stored snapshot has been read and consumed. Auto-save must
   *  not arm before that: arming writes a snapshot of the fleet as it is
   *  right now, which at startup is empty — it would overwrite the set the
   *  last close saved and lose it. */
  let restored = $state(false);

  // Manage mode. The terminal key is a session id; `shell` swaps `claude
  // attach` for a plain prompt in the same directory.
  let terminalFor = $state<string | null>(null);
  /** Which view this panel is in, where the person has said so.
   *
   *  The preference decides what a session opens in; the header button in
   *  either view overrides it for the panel that is open, and the override is
   *  dropped when the panel is. It has to be able to say "conversation" as
   *  well as "terminal": a preference set to the terminal would otherwise
   *  take the way back the moment it was clicked. */
  let viewOverride = $state<SessionView | null>(null);
  let terminalShell = $state(false);
  let newSessionOpen = $state(false);
  let historyOpen = $state(false);
  let pending = $state<{ action: Action; session: Session } | null>(null);
  /** The row whose auto-continue is being set up after the fact. */
  let arming = $state<Session | null>(null);
  /** Last command's output — `logs` writes here, so does a failed action. */
  let report = $state<{ title: string; text: string; bad: boolean } | null>(
    null,
  );

  const recentDirs = $derived([...new Set(sessions.map((s) => s.cwd))].sort());

  // Relative times tick on their own: the session list only changes when the
  // registry or a transcript does.
  let now = $state(Date.now());

  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const unlisteners: (() => void)[] = [];
    // Before anything is asked of the host: the hooks have to be in place to
    // catch an exception thrown during startup, which is the failure a report
    // most often turns on. Nothing is written until the stored preferences
    // turn the log on a moment later, which is what the line below it is for.
    const stopLog = installLog();

    (async () => {
      try {
        // Preferences first: the table's columns and order come from them, and
        // a flash of the default layout would be visible.
        await loadPrefs();
        logInfo("app", "panel started");
        claudeHome = await call<string | null>("claude_home_path");
        sessions = await call<Session[]>("list_sessions");
        applyMetrics(await call<MetricsPayload>("host_metrics"));
        // Before the subscriptions: the restore spawns sessions, and the list
        // they land in is the one the watcher publishes next.
        await restoreSaved();
        unlisteners.push(
          await subscribe<Session[]>("sessions", (payload) => {
            // Noted before it is applied: the watchdog in `log.ts` watches for
            // this arriving at all, which is the symptom nothing else in the
            // panel can see — a window that looks fine and a table that is
            // from five minutes ago.
            noteEvent("sessions");
            sessions = payload;
          }),
          await subscribe<MetricsPayload>("metrics", (payload) => {
            noteEvent("metrics");
            applyMetrics(payload);
          }),
          // A clicked toast. The host has already brought the window forward;
          // all that is left is to say which row it was about. The session may
          // have moved on or gone by the time the toast is clicked, so this
          // only selects — it opens nothing.
          await subscribe<string>("notify-click", (sessionId) => {
            if (sessionId) selected = sessionId;
          }),
          // What changed, as the host's detector sees it. The drawer is the
          // only reader; a batch that arrives while it is closed is still
          // remembered.
          await subscribe<WatchEvent[]>("watch", ingest),
          // The queue is subscribed here rather than inside its panel: the
          // host hands out the jobs to start whether or not anybody has the
          // drawer open, and a queue that only ran while being watched would
          // be no queue at all.
          await startQueue()
        );
        // After the subscription, not before: anything that arrives while this
        // is in flight is live news, and the host's stored tail is folded in
        // behind it rather than over it.
        void loadFeed();
      } catch (e) {
        // The failure the user sees as an empty panel, so it is written down
        // as well as shown.
        logError("app", `startup failed: ${describe(e)}`);
        error = String(e);
      }
    })();

    return () => {
      unlisteners.forEach((off) => off());
      stopLog();
    };
  });

  // The theme and density tokens hang off the root element, so a change reaches
  // every component without any of them knowing about preferences.
  $effect(() => {
    const root = document.documentElement;
    if (prefs.theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", prefs.theme);
    root.setAttribute("data-density", prefs.density);
  });

  /** Whether the drawer is open on a given panel — what the header button
   *  shows as pressed. */
  function drawerOn(tab: DrawerTab): boolean {
    return prefs.drawer.open && prefs.drawer.tab === tab;
  }

  function toggleDrawer(tab: DrawerTab) {
    if (drawerOn(tab)) setDrawerOpen(false);
    else setDrawerTab(tab);
  }

  function applyMetrics(payload: MetricsPayload) {
    // Before the sampler's first tick the host carries no timestamp; showing
    // its zeroes would read as an idle machine rather than as no data.
    host = payload.host.sampledAt === null ? null : payload.host;
    // An older host, or one whose preferences name no account, still sends a
    // list — of one. A missing field is an empty list, which draws dashes
    // rather than throwing away the row.
    quotas = Array.isArray(payload.quotas) ? payload.quotas : [];
    procs = payload.sessions;
  }

  function usage(s: Session): ProcMetrics | undefined {
    return procs[String(s.pid)];
  }

  /** Show leads to wherever the session actually is. A background session has
   *  no window of its own, so there is nothing to raise and the attached
   *  terminal is the thing that was meant — the same place the name leads to.
   *  A session whose window has since gone falls back the same way. */
  async function raise(s: Session) {
    error = null;
    if (isBackground(s)) {
      run("attach", s);
      return;
    }
    try {
      await call("bring_to_front", { pid: s.pid });
    } catch (e) {
      error = String(e);
    }
  }

  /** What clicking the session name does: attach to a session FleetView can
   *  drive, and otherwise raise the window the session already lives in, which
   *  is the only useful thing left. */
  function openRow(s: Session) {
    // A sleeping session has no window to raise and no process to attach to,
    // but its conversation is on disk — so the name opens that instead.
    // Waking it stays a button: a click on the name should not start a
    // process by surprise.
    if (isAsleep(s)) {
      run("transcript", s);
      return;
    }
    if (isBackground(s)) run("attach", s);
    else raise(s);
  }

  /** The session a wake is in flight for.
   *
   *  Resuming a long conversation is not quick, and nothing on the row said
   *  so: the button stayed live, and a second click started a second
   *  `claude --bg --resume` against a session the first had not yet dropped
   *  from the sleeping store — two processes for one conversation. The row
   *  says what it is doing instead, and says it once. */
  let waking = $state<string | null>(null);

  /** A destructive action asks first; the rest run straight away. A dialog
   *  the user has told to stop asking is one of "the rest": the action is
   *  theirs to take, and they have said how they want to take it. */
  function request(action: Action, session: Session) {
    // Clicking Wake again while it is waking is not a second wake.
    if (action === "wake" && waking !== null) return;
    if (DESTRUCTIVE.includes(action) && !confirmSkipped(action as ConfirmKey)) {
      pending = { action, session };
    } else {
      run(action, session);
    }
  }

  async function run(action: Action, session: Session) {
    pending = null;
    report = null;

    // The two terminal actions need no CLI call, so they come first: a shell
    // works for an observed session, which has no job id at all.
    if (action === "attach" || action === "shell") {
      terminalShell = action === "shell";
      // A row the user picked is attached to by what the row says, whatever a
      // spawn earlier in this run said about some other session.
      fresh = null;
      viewOverride = null;
      terminalFor = keyOf(session);
      return;
    }

    // Sleeping and waking are keyed by session id: the short job id dies
    // with the process, and a sleeping row has none to offer.
    try {
      if (action === "sleep") {
        // The terminal was attached to the process that is stopping. The host
        // kills the pty as well, so the panel lets go of it here.
        if (terminalFor === keyOf(session)) terminalFor = null;
        await sleepSession(session.sessionId);
        report = {
          title: t("report.slept"),
          text: t("report.sleptBody", { name: session.name }),
          bad: false,
        };
        return;
      }
      if (action === "transcript") {
        report = {
          title: t("report.transcript", { name: session.name }),
          text:
            (await sessionTranscript(session.sessionId, session.cwd)) ||
            t("report.noTranscript"),
          bad: false,
        };
        return;
      }
      if (action === "wake") {
        if (waking !== null) return;
        waking = session.sessionId;
        // Before the call, not after: auto-sleep must not put the session
        // back down while the spawn is still running. A woken session resumes
        // with the old conversation's activity behind it, which reads as
        // quiet enough to sleep the instant the row comes back.
        noteWake(session.sessionId);
        try {
          // No report on success: the CLI echoes the conversation it is
          // resuming, which arrived as a transcript screen nobody asked for.
          // The row turning live is the answer. A failure still throws, and is
          // reported by the catch below.
          await wakeSession(session.sessionId);
        } finally {
          waking = null;
        }
        return;
      }
      if (action === "remove" && isAsleep(session)) {
        await discardSleeping(session.sessionId);
        report = {
          title: t("report.discarded"),
          text: t("report.discardedBody", { name: session.name }),
          bad: false,
        };
        return;
      }
    } catch (e) {
      report = {
        title: t("report.failed", { action: actionLabel(action) }),
        text: String(e),
        bad: true,
      };
      return;
    }

    // Every other CLI subcommand addresses a session by its short job id.
    const id = session.jobId;
    if (!id) {
      report = {
        title: t("report.unavailable", { action: actionLabel(action) }),
        text: t("report.noJobId"),
        bad: true,
      };
      return;
    }
    try {
      switch (action) {
        case "logs":
          report = {
            title: t("report.logs", { name: session.name }),
            text: (await sessionLogs(id)) || t("report.noOutput"),
            bad: false,
          };
          return;
        case "stop":
          report = { title: t("report.stopped"), text: await stopSession(id), bad: false };
          return;
        case "respawn":
          report = {
            title: t("report.respawned"),
            text: await respawnSession(id),
            bad: false,
          };
          return;
        case "remove":
          // The pty outlives the session it was attached to, so removing the
          // session has to kill it as well, or it lingers unreachable.
          if (terminalFor === keyOf(session)) terminalFor = null;
          await terminalClose(keyOf(session)).catch(() => {});
          report = {
            title: t("report.removed"),
            text: await removeSession(id),
            bad: false,
          };
          return;
      }
    } catch (e) {
      report = {
        title: t("report.failed", { action: actionLabel(action) }),
        text: String(e),
        bad: true,
      };
    }
  }

  /** The id `--bg` prints is a job id; the row it belongs to shows up on the
   *  next scan, which is when the terminal can be keyed by its session id. */
  let awaitingJob = $state<string | null>(null);
  /** What the start dialog asked for, held until the row it belongs to shows
   *  up: auto-continue is keyed by session id, and `claude --bg` prints a job
   *  id. */
  let awaitingAuto = $state<{
    prompt: string;
    rounds: number | null;
  } | null>(null);

  /** What a session that has just been started says about itself, until a
   *  scan has seen it.
   *
   *  `claude --bg` prints the job id and returns while the session is still
   *  getting up; measured on Windows, its registry record lands about two
   *  thirds of a second later. Waiting for the row before attaching meant
   *  waiting for that, and it is dead time: the id the terminal attaches to
   *  and the directory it runs in are both already in hand. */
  let fresh = $state<{ key: string; jobId: string; cwd: string } | null>(null);

  function onStarted(
    result: SpawnResult,
    auto: { prompt: string; rounds: number | null } | null,
    cwd: string
  ) {
    newSessionOpen = false;
    historyOpen = false;
    awaitingJob = result.id;
    awaitingAuto = auto;
    // The key a fresh row will hash to is its job id, which is what the CLI
    // just printed: the panel opened here is the same panel the row arrives
    // to, so nothing is remounted when it does.
    fresh = { key: result.id, jobId: result.id, cwd };
    terminalShell = false;
    terminalFor = result.id;
  }

  /** A history row whose conversation is already in the fleet: nothing to
   *  resume, so the panel just brings it on screen. */
  function onHistoryAttach(sessionId: string) {
    const row = sessions.find((s) => s.sessionId === sessionId);
    if (!row) return;
    historyOpen = false;
    selected = row.sessionId;
    terminalShell = false;
    terminalFor = keyOf(row);
  }

  $effect(() => {
    if (!awaitingJob) return;
    const row = sessions.find((s) => s.jobId === awaitingJob);
    if (!row) return;
    awaitingJob = null;
    if (awaitingAuto) {
      arm(keyOf(row), awaitingAuto.prompt, awaitingAuto.rounds);
      awaitingAuto = null;
    }
    selected = row.sessionId;
    // Already attached, from `onStarted`. Re-stated for the one case that does
    // not go through it: a row whose key is not the job id the spawn printed.
    terminalShell = false;
    terminalFor = keyOf(row);
  });

  /** Brings back the session set saved before the last close.
   *
   *  One-shot: the host clears the snapshot as it hands it over, so a restore
   *  that half fails is not repeated on the next start — what came back is in
   *  the fleet, and what did not is still in its transcript for History. */
  async function restoreSaved(): Promise<void> {
    try {
      const snapshot = await takeRestore();
      if (!snapshot.armed) return;
      const todo = toRestore(snapshot.sessions, sessions);
      if (todo.length === 0) return;
      const brought = await resume(todo);
      sessions = await call<Session[]>("list_sessions");
      report = {
        title: t("save.restored"),
        text: t("save.restoredBody", { n: brought, total: todo.length }),
        bad: brought < todo.length,
      };
    } catch (e) {
      error = String(e);
    } finally {
      restored = true;
    }
  }

  /** Keeps the host's snapshot in step with `prefs.autoSave`.
   *
   *  Arming it is all the setting does: the host already re-snapshots the live
   *  fleet on the way out and stops what it wrote down, so a session started
   *  after this ran still comes back. Nothing is reported — this was not asked
   *  for now, and the next start bringing the fleet back is the feedback.
   *
   *  An empty fleet is armed too, unlike the button: the point is that closing
   *  the panel at any later moment is safe, not that this moment had work in
   *  it. */
  async function syncAutoSave(on: boolean): Promise<void> {
    try {
      if (on) {
        const snapshot = await armRestore();
        savedCount = snapshot.sessions.length;
        saveArmed = true;
      } else if (saveArmed) {
        // Only a save this run armed is stood down. One left by the previous
        // run is the user's, and `restoreSaved` has already consumed it.
        await disarmRestore();
        saveArmed = false;
        savedCount = 0;
      }
    } catch (e) {
      error = String(e);
    }
  }

  // The switch is a preference, so it is honoured on every start as well as
  // when it is flipped: a run that stored it on and then exited without
  // arming would quietly lose the fleet. Gated on the restore having run —
  // see `restored`.
  $effect(() => {
    if (!restored) return;
    void syncAutoSave(prefs.autoSave);
  });

  /** Saves the background sessions running now, or stands a save down.
   *
   *  The host writes the snapshot immediately rather than on the way out, so
   *  a power cut keeps it; a clean exit refreshes it first and then stops the
   *  sessions, which is the half that keeps them from running while FleetView
   *  is closed. */
  async function toggleSave(): Promise<void> {
    try {
      if (saveArmed) {
        await disarmRestore();
        saveArmed = false;
        savedCount = 0;
        report = { title: t("save.off"), text: t("save.offBody"), bad: false };
        return;
      }
      const snapshot = await armRestore();
      savedCount = snapshot.sessions.length;
      if (savedCount === 0) {
        // Nothing to bring back, so nothing is armed either: an empty save
        // would stop nothing and restore nothing.
        await disarmRestore();
        report = { title: t("save.none"), text: t("save.noneBody"), bad: false };
        return;
      }
      saveArmed = true;
      report = {
        title: t("save.done"),
        text: t("save.doneBody", { n: savedCount }),
        bad: false,
      };
    } catch (e) {
      error = String(e);
    }
  }

  // A pty outlives the webview, so a reload re-adopts whatever is still open —
  // but only a terminal whose session is still in the list. One left over from
  // a session that has since gone is killed rather than shown.
  let adopted = false;
  $effect(() => {
    if (adopted || sessions.length === 0) return;
    adopted = true;
    const live = new Set(sessions.map(keyOf));
    terminalKeys()
      .then((keys) => {
        for (const key of keys) {
          if (!live.has(key)) {
            terminalClose(key).catch(() => {});
          } else if (!terminalFor) {
            terminalFor = key;
          }
        }
      })
      .catch(() => {});
  });

  const terminalSession = $derived(
    sessions.find((s) => keyOf(s) === terminalFor) ?? null,
  );

  /** What the panel attaches to, and where.
   *
   *  The spawn's own answer wins over the row for as long as the panel is open
   *  on the session it started, rather than only until the row turns up. Both
   *  say the same thing — it is the same session — but the terminal is rebuilt
   *  if either of these changes, and a directory that comes back from the
   *  registry spelled even slightly differently would blank a screen the TUI
   *  has already painted and will not paint again.
   *
   *  With neither, the panel opens a shell, which is what it has always done
   *  for a session the CLI will not attach to. */
  const attaching = $derived(fresh && fresh.key === terminalFor ? fresh : null);
  const terminalTarget = $derived(
    attaching?.jobId ?? terminalSession?.jobId ?? null,
  );
  const terminalCwd = $derived(attaching?.cwd ?? terminalSession?.cwd ?? null);

  const visibleColumns = $derived(
    prefs.columns.filter((c) => c.visible).map((c) => COLUMN_DEF[c.key])
  );

  /** The trailing column is not a data column, so it is not in COLUMNS: it
   *  holds whichever row buttons are switched on, and nothing for the ones
   *  that are not — so its width is counted, not fixed. */
  /** What the widest row actually needs. A driveable row carries the action
   *  buttons; an observed one carries Shell, the "read-only" note and Show —
   *  counting both and taking the larger is what keeps the column from being
   *  sized for a row that does not exist. */
  const actFits = $derived.by(() => {
    const on = (c: RowControl) => (prefs.actions[c] ? CONTROL_WIDTH[c] : 0);
    const show = on("show");
    const driveable =
      on("attach") + on("shell") + on("logs") + on("transcript") +
      on("sleep") + on("respawn") + on("stop") + on("remove") + show;
    const observed = on("shell") + on("transcript") + READ_ONLY_NOTE + show;
    // A sleeping row carries the fewest of the three, so it never widens the
    // column; it is counted anyway, for the case where the others are off.
    const asleep = on("wake") + on("transcript") + on("shell") + on("remove");
    return GUTTER + Math.max(driveable, observed, asleep);
  });

  /** The cell's own left and right padding. */
  const GUTTER = 20;
  /** The "read-only" note beside an observed row's controls. */
  const READ_ONLY_NOTE = 56;

  // What the buttons actually measure, once they are on screen. The estimate
  // above only has to hold for the first paint; after that the column is as
  // wide as its contents and not a pixel wider.
  let driveableActs = $state<HTMLElement | null>(null);
  let observedActs = $state<HTMLElement | null>(null);
  let measuredAct = $state(0);

  $effect(() => {
    // Re-measured when the controls change, and when a row of a kind that was
    // not on screen before appears.
    void prefs.actions;
    void rows.length;
    void prefs.density;
    const widest = Math.max(
      driveableActs?.scrollWidth ?? 0,
      observedActs?.scrollWidth ?? 0
    );
    if (widest > 0) measuredAct = Math.ceil(widest) + GUTTER;
  });

  /** The grip wins where it has been used; otherwise the column is only as
   *  wide as the buttons on it. */
  const ACT_WIDTH = $derived(prefs.actWidth ?? (measuredAct || actFits));
  /** Below this the slack column stops saying anything useful — a tool line is
   *  elided to "Bas…" — so the table scrolls instead of shrinking it further. */
  const SLACK_MIN = 220;

  /** The floor the fixed layout holds at, derived rather than hardcoded: the
   *  columns on show change it, and a constant that ignored the action column
   *  squeezed Doing to nothing on a 1300px window. */
  const tableMin = $derived(
    visibleColumns.reduce((sum, c) => sum + (widthOf(c.key) ?? 0), ACT_WIDTH) +
      (visibleColumns.some((c) => widthOf(c.key) === null) ? SLACK_MIN : 0)
  );

  /** The column the grip is currently dragging, so the header can show it. */
  let resizing = $state<string | null>(null);

  /** Dragging a header edge sets that column's width and keeps it: the drag
   *  starts from where the column is actually drawn, so the slack column can
   *  be grabbed as well as a fixed one. The pointer is captured, so a drag
   *  that leaves the header still tracks. */
  /** The action column is not a data column, so it is addressed by a name of
   *  its own rather than by a `ColumnKey`. */
  type Resizable = ColumnKey | "actions";

  function applyWidth(key: Resizable, px: number) {
    if (key === "actions") setActWidth(px);
    else setColWidth(key, px);
  }

  function resetWidth(key: Resizable) {
    if (key === "actions") resetActWidth();
    else resetColWidth(key);
  }

  function startResize(e: PointerEvent, key: Resizable) {
    e.preventDefault();
    e.stopPropagation();
    const grip = e.currentTarget as HTMLElement;
    const cell = grip.closest("th");
    const measured = cell?.getBoundingClientRect().width ?? 0;
    const from = key === "actions" ? ACT_WIDTH : widthFloor(key, measured);
    const originX = e.clientX;

    resizing = key;
    grip.setPointerCapture(e.pointerId);

    const move = (ev: PointerEvent) => applyWidth(key, from + (ev.clientX - originX));
    const stop = () => {
      resizing = null;
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", stop);
      grip.removeEventListener("pointercancel", stop);
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", stop);
    grip.addEventListener("pointercancel", stop);
  }

  /** The grip without a pointer: arrows nudge, Home puts the width back. */
  function gripKey(e: KeyboardEvent, key: Resizable) {
    const step = e.shiftKey ? 32 : 8;
    const cell = (e.currentTarget as HTMLElement).closest("th");
    const measured = cell?.getBoundingClientRect().width ?? 0;
    const from = key === "actions" ? ACT_WIDTH : widthFloor(key, measured);
    if (e.key === "ArrowLeft") applyWidth(key, from - step);
    else if (e.key === "ArrowRight") applyWidth(key, from + step);
    else if (e.key === "Home") resetWidth(key);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  const rows = $derived(arrange(sessions, procs, prefs));

  // Every list that arrives is a sample for the burn rate, and the moment to
  // carry an armed session on: the list is both the clock and the evidence
  // that a session has gone quiet. It lives in an effect, not in the derived
  // rows — both of these write (a trail, the armed entries), and writing from
  // inside a derived is what froze the table at its first, empty paint.
  $effect(() => {
    sample(sessions);
    tick(sessions);
    // Auto-sleep rides the same list. The callback lets go of the pty the
    // host is about to kill, exactly as the Sleep button does.
    autoSleepTick(sessions, (s) => {
      if (terminalFor === keyOf(s)) terminalFor = null;
    });
  });

  const models = $derived(
    [
      ...new Set(sessions.map((s) => s.model).filter((m): m is string => !!m)),
    ].sort()
  );

  const toCompact = $derived(
    sessions.filter((s) => compactAdvice(s, now) !== "none").length
  );

  const attention = $derived(
    sessions.filter((s) => s.state === "needs_you").length
  );
  const working = $derived(sessions.filter((s) => s.state === "working").length);
  /** Jobs waiting or running, for the header's chip. */
  const queuedJobs = $derived(queued(queue.jobs));

  /** Clicking a header sorts by it; clicking the active one reverses it. */
  function sortBy(key: ColumnKey) {
    if (prefs.sort.key === key) {
      prefs.sort.dir = prefs.sort.dir === "asc" ? "desc" : "asc";
    } else {
      prefs.sort = { key, dir: "asc" };
    }
    persist();
  }

  const FILTERS: SessionState[] = [
    "needs_you",
    "working",
    "idle",
    "asleep",
  ];

  function toggleFilter(state: SessionState) {
    const at = prefs.filter.states.indexOf(state);
    if (at >= 0) prefs.filter.states.splice(at, 1);
    else prefs.filter.states.push(state);
    persist();
  }

  const filtered = $derived(
    prefs.filter.states.length > 0 ||
      prefs.filter.compact ||
      prefs.filter.query.trim().length > 0
  );

  function uptime(s: Session): string {
    void now;
    return relativeTime(s.startedAt);
  }

  function idleFor(s: Session): string {
    void now;
    return relativeTime(s.lastActivityAt ?? s.stateSince ?? s.updatedAt);
  }

  /** Why the row is flagged, in the words the user would act on. */
  function compactHint(s: Session): string {
    const limit = windowFor(s.model, s.context?.windowLimit ?? 0);
    const pct = limit > 0 ? Math.round(((s.context?.tokens ?? 0) / limit) * 100) : 0;
    return compactAdvice(s, now) === "now"
      ? t("table.compactNow", { pct })
      : t("table.compactIdle", { pct, idle: idleFor(s) });
  }

  /** The cost cell is an estimate, and says what it is an estimate of. */
  function costHint(s: Session, spend: Estimate): string {
    const parts = [
      t("table.costHint", {
        models: Object.keys(s.usage?.byModel ?? {}).join(", "),
      }),
    ];
    if (spend.partial) parts.push(t("table.costPartial"));
    if (spend.unpriced.length > 0) {
      parts.push(t("table.costUnpriced", { models: spend.unpriced.join(", ") }));
    }
    return parts.join(" ");
  }

  function treeLabel(s: Session): string {
    const u = usage(s);
    if (!u) return t("table.noSample");
    return tn("table.treeOne", "table.tree", u.procs);
  }
</script>

{#snippet cell(key: ColumnKey, s: Session)}
  {#if key === "state"}
    <StateBadge state={s.state} raw={s.rawStatus} />
    {#if armed(keyOf(s))}
      {@const left = armed(keyOf(s))?.left ?? null}
      <button
        class="auto"
        title={left === null
          ? t("table.autoHintInfinite")
          : t("table.autoHint", { n: left })}
        onclick={(e) => {
          e.stopPropagation();
          disarm(keyOf(s));
        }}>{left === null ? t("table.autoInfinite") : t("table.auto", { n: left })}</button
      >
    {:else if !isAsleep(s) && s.jobId}
      <!-- The other half of the marker: a session can be put under
           supervision long after it was started, which is when the job
           usually turns out to be the long kind. -->
      <button
        class="auto add"
        title={t("table.armHint")}
        onclick={(e) => {
          e.stopPropagation();
          arming = s;
        }}>{t("table.arm")}</button
      >
    {/if}
  {:else if key === "name"}
    <button
      class="name"
      title={`${s.name} — ${
        isAsleep(s)
          ? t("table.nameHintTranscript")
          : t(isBackground(s) ? "table.nameHintAttach" : "table.nameHintShow", {
              pid: s.pid,
              version: s.version ?? "?",
            })
      }`}
      onclick={(e) => {
        e.stopPropagation();
        openRow(s);
      }}>{s.name}</button
    >
  {:else if key === "project"}
    <span class="dim" title={s.cwd}>{projectLabel(s)}</span>
  {:else if key === "doing"}
    {#if s.pendingQuestion}
      <span class="question" title={s.pendingQuestion}>{s.pendingQuestion}</span>
    {:else if s.doing}
      <span class="doing" title={s.doing}>{s.doing}</span>
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {:else if key === "context"}
    <span class="stack">
      <ContextMeter
        context={s.context}
        limit={windowFor(s.model, s.context?.windowLimit ?? 0)}
        pinned={isPinned(s.model)}
      />
      {#if compactAdvice(s, now) !== "none"}
        <span class="warn-mark" title={compactHint(s)}>!</span>
      {/if}
    </span>
  {:else if key === "cpu"}
    <span class="mono" title={treeLabel(s)}>
      {usage(s) ? `${formatPct(usage(s)!.cpu)}%` : "—"}
    </span>
  {:else if key === "mem"}
    <span class="mono">{usage(s) ? formatBytes(usage(s)!.mem) : "—"}</span>
  {:else if key === "source"}
    <span class="dim" title={t(`source.${s.source}`)}>
      <span class="glyph">{SOURCE_GLYPH[s.source]}</span>
      {t(`source.${s.source}`)}
    </span>
    {#if s.remote}
      <span class="rc" title={t("table.remoteHint")}>{t("table.remote")}</span>
    {/if}
  {:else if key === "idle"}
    <span class="mono">{idleFor(s)}</span>
  {:else if key === "uptime"}
    <span class="mono">{uptime(s)}</span>
  {:else if key === "model"}
    {#if s.model}
      <span class="mono dim" title={s.model}>{s.model}</span>
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {:else if key === "branch"}
    {#if s.branch}
      <span class="mono dim" title={s.branch}>{s.branch}</span>
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {:else if key === "git"}
    {#if s.git}
      {@const marks = gitMarks(s.git)}
      <span class="git" title={gitHint(s.git)}>
        {#if marks.length === 0}
          <span class="git-clean">✓</span>
        {:else}
          {#each marks as mark (mark.kind)}
            <span class="mono git-mark {mark.kind}">{mark.label}</span>
          {/each}
        {/if}
      </span>
    {:else}
      <span class="faint" title={t("table.gitNone")}>&mdash;</span>
    {/if}
  {:else if key === "effort"}
    {#if s.effort}
      <span class="effort" title={s.effort}>{formatEffort(s.effort)}</span>
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {:else if key === "cache"}
    {@const totals = usageTotals(s.usage)}
    {#if totals && totals.cacheHit >= 0}
      <span
        class="mono"
        class:poor={totals.cacheHit < 0.5}
        title={t("table.cacheHint", {
          read: formatTokens(totals.cacheRead),
          prompt: formatTokens(
            totals.input + totals.cacheRead + totals.cacheWrite5m + totals.cacheWrite1h
          ),
          requests: totals.requests,
        })}>{Math.round(totals.cacheHit * 100)}%</span
      >
    {:else}
      <span class="faint" title={t("table.cacheNone")}>&mdash;</span>
    {/if}
  {:else if key === "burn"}
    {@const perMinute = rate(s.sessionId)}
    {#if perMinute === null}
      <span class="faint" title={t("table.burnWaiting")}>&mdash;</span>
    {:else}
      {@const eta = etaMs(s)}
      <span
        class="mono"
        title={eta === null
          ? t("table.burnNoEta", { rate: Math.round(perMinute) })
          : t("table.burnHint", {
              rate: Math.round(perMinute),
              eta: formatEta(eta),
            })}>{formatRate(perMinute)}</span
      >
    {/if}
  {:else if key === "spend"}
    {@const totals = usageTotals(s.usage)}
    {#if totals}
      <span
        class="mono"
        title={t("table.spendHint", {
          tokens: totals.tokens.toLocaleString(),
          requests: totals.requests,
          models: Object.keys(s.usage?.byModel ?? {}).join(", "),
        })}>{formatTokens(totals.tokens)}</span
      >
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {:else if key === "cost"}
    {@const spend = estimate(s.usage)}
    {#if spend && (spend.usd > 0 || spend.unpriced.length === 0)}
      <span class="mono" title={costHint(s, spend)}
        >{formatUsd(spend.usd)}{spend.partial || spend.unpriced.length > 0
          ? "+"
          : ""}</span
      >
    {:else}
      <span class="faint">&mdash;</span>
    {/if}
  {/if}
{/snippet}

<!-- The drawer is fixed to the right edge; the shell is given room with a
     margin rather than by squeezing the table's own layout. -->
<div
  class="shell"
  style={prefs.drawer.open ? `margin-right:${prefs.drawer.width}px` : ""}
>
  <header>
    <!-- No wordmark: the window's own title bar already says FleetView, and
         the row is worth more as the host's gauges. -->
    <HostBar {host} {quotas} />
    <div class="summary">
      {#if attention > 0}
        <span class="chip attention">{t("header.waiting", { n: attention })}</span>
      {/if}
      <span class="chip">{t("header.working", { n: working })}</span>
      {#if toCompact > 0}
        <span class="chip warn" title={t("filter.compactHint")}
          >{t("header.compact", { n: toCompact })}</span
        >
      {/if}
      {#if queuedJobs > 0}
        <span class="chip" title={t("header.queuedHint")}
          >{t("header.queued", { n: queuedJobs })}</span
        >
      {/if}
      <span class="chip muted">{t("header.total", { n: sessions.length })}</span>
    </div>
    <button class="new" onclick={() => (newSessionOpen = true)}>
      {t("header.newSession")}
    </button>
    <button
      class="new quiet"
      class:on={historyOpen}
      title={t("header.historyHint")}
      onclick={() => (historyOpen = true)}
    >
      {t("header.history")}
    </button>
    <!-- Two buttons for one drawer: each opens it on its own panel, and
         pressing the one already showing closes it again. -->
    <button
      class="new quiet"
      class:on={drawerOn("feed")}
      title={t("feed.openHint")}
      aria-pressed={drawerOn("feed")}
      onclick={() => toggleDrawer("feed")}
    >
      {t("feed.open")}
    </button>
    <button
      class="new quiet"
      class:on={drawerOn("diff")}
      title={t("diff.openHint")}
      aria-pressed={drawerOn("diff")}
      onclick={() => toggleDrawer("diff")}
    >
      {t("diff.open")}
    </button>
    <button
      class="new quiet"
      class:on={drawerOn("queue")}
      title={t("queue.openHint")}
      aria-pressed={drawerOn("queue")}
      onclick={() => toggleDrawer("queue")}
    >
      {t("queue.open")}
    </button>
    <!-- Only when the save is the user's job. With auto-save on there is
         nothing to press: the fleet is armed the whole time. -->
    {#if !prefs.autoSave}
      <button
        class="new quiet"
        class:on={saveArmed}
        title={saveArmed
          ? t("header.saveArmedHint", { n: savedCount })
          : t("header.saveHint")}
        aria-label={t("header.save")}
        aria-pressed={saveArmed}
        onclick={toggleSave}
      >
        {saveArmed ? t("header.saveBtnArmed") : t("header.saveBtn")}
      </button>
    {/if}
    <button
      class="gear"
      class:on={settingsOpen}
      title={t("header.settings")}
      aria-label={t("header.settings")}
      onclick={() => (settingsOpen = !settingsOpen)}>⚙</button
    >
  </header>

  <div class="filters">
    {#each FILTERS as state}
      <button
        class="chip toggle"
        class:on={prefs.filter.states.includes(state)}
        onclick={() => toggleFilter(state)}>{t(`state.${state}`)}</button
      >
    {/each}
    <button
      class="chip toggle"
      class:on={prefs.filter.compact}
      title={t("filter.compactHint")}
      onclick={() => {
        prefs.filter.compact = !prefs.filter.compact;
        persist();
      }}>{t("filter.compact")}</button
    >
    <input
      class="search"
      type="search"
      placeholder={t("filter.placeholder")}
      bind:value={prefs.filter.query}
      oninput={persist}
    />
    {#if filtered}
      <button
        class="clear"
        onclick={() => {
          prefs.filter = { states: [], query: "", compact: false };
          persist();
        }}>{t("filter.clear")}</button
      >
    {/if}
  </div>

  {#if error}
    <div class="notice error">{t("table.registryError", { error })}</div>
  {/if}

  {#if sessions.length === 0 && !error}
    <div class="empty">
      <p>{t("table.emptyTitle")}</p>
      <p class="hint">
        {t("table.emptyHint", {
          path: `${claudeHome ?? "~/.claude"}\\sessions`,
        })}
      </p>
    </div>
  {:else if rows.length === 0}
    <div class="empty">
      <p>{t("table.noMatchTitle")}</p>
      <p class="hint">
        {tn("table.noMatchHintOne", "table.noMatchHint", sessions.length)}
      </p>
    </div>
  {:else}
    <div class="table-wrap">
      <table style={`min-width: ${tableMin}px`}>
        <colgroup>
          {#each visibleColumns as col (col.key)}
            <col style={widthOf(col.key) ? `width: ${widthOf(col.key)}px` : ""} />
          {/each}
          <col style={`width: ${ACT_WIDTH}px`} />
        </colgroup>
        <thead>
          <tr>
            {#each visibleColumns as col (col.key)}
              <th
                class:right={col.align === "right"}
                class:sorted={prefs.sort.key === col.key}
                class:resizing={resizing === col.key}
                aria-sort={prefs.sort.key === col.key
                  ? prefs.sort.dir === "asc"
                    ? "ascending"
                    : "descending"
                  : "none"}
              >
                <button onclick={() => sortBy(col.key)}>
                  {t(`col.${col.key}`)}<span class="arrow"
                    >{prefs.sort.key === col.key
                      ? prefs.sort.dir === "asc"
                        ? "▲"
                        : "▼"
                      : ""}</span
                  >
                </button>
                <button
                  class="grip"
                  aria-label={`${t(`col.${col.key}`)} — ${t("col.resize")}`}
                  title={t("col.resize")}
                  onpointerdown={(e) => startResize(e, col.key)}
                  ondblclick={() => resetWidth(col.key)}
                  onkeydown={(e) => gripKey(e, col.key)}
                ></button>
              </th>
            {/each}
            <th class="right" class:resizing={resizing === "actions"}>
              <span class="sr">{t("col.actions")}</span>
              <button
                class="grip"
                aria-label={`${t("col.actions")} — ${t("col.resize")}`}
                title={t("col.resize")}
                onpointerdown={(e) => startResize(e, "actions")}
                ondblclick={() => resetWidth("actions")}
                onkeydown={(e) => gripKey(e, "actions")}
              ></button>
            </th>
          </tr>
        </thead>
        <tbody>
          {#each rows as s (s.sessionId)}
            <tr
              class:selected={selected === s.sessionId}
              onclick={() =>
                (selected = selected === s.sessionId ? null : s.sessionId)}
            >
              {#each visibleColumns as col (col.key)}
                <td class:right={col.align === "right"} class={`col-${col.key}`}>
                  {@render cell(col.key, s)}
                </td>
              {/each}
              <td class="right col-act">
                <span
                  class="acts"
                  bind:this={
                    () => (isBackground(s) ? driveableActs : observedActs),
                    (el) => {
                      if (isBackground(s)) driveableActs = el;
                      else observedActs = el;
                    }
                  }
                >
                {#each allowed(s).filter((a) => prefs.actions[a]) as action (action)}
                    <button
                      class="act"
                      class:danger={DESTRUCTIVE.includes(action)}
                      class:busy={action === "wake" && waking === s.sessionId}
                      disabled={action === "wake" && waking !== null}
                      title={action === "wake" && waking === s.sessionId
                        ? t("action.wakingHint")
                        : actionWarning(action, s) || actionHint(action)}
                      onclick={(e) => {
                        e.stopPropagation();
                        request(action, s);
                      }}
                      >{action === "wake" && waking === s.sessionId
                        ? t("action.waking")
                        : actionLabel(action)}</button
                    >
                {/each}
                {#if !isBackground(s) && !isAsleep(s)}
                  <span class="ro" title={t("table.readOnlyHint")}
                    >{t("table.readOnly")}</span
                  >
                {/if}
                {#if prefs.actions.show && !isAsleep(s)}
                <button
                  class="raise"
                  title={isBackground(s)
                    ? t("action.showHintAttach")
                    : t("action.showHint")}
                  onclick={(e) => {
                    e.stopPropagation();
                    raise(s);
                  }}>{t("action.show")}</button
                >
                {/if}
                </span>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}

  {#if report}
    <div class="notice report" class:error={report.bad}>
      <div class="report-head">
        <strong>{report.title}</strong>
        <button onclick={() => (report = null)} aria-label={t("report.dismiss")}
          >×</button
        >
      </div>
      <pre>{report.text}</pre>
    </div>
  {/if}

  {#if terminalFor}
    {#if terminalShell || (viewOverride ?? prefs.sessionView) === "terminal"}
      <Terminal
        sessionKey={terminalFor}
        target={terminalTarget}
        cwd={terminalCwd}
        shell={terminalShell}
        onsession={terminalShell
          ? undefined
          : () => (viewOverride = "session")}
        onclose={() => {
          terminalFor = null;
          viewOverride = null;
          fresh = null;
        }}
      />
    {:else}
      <SessionPane
        sessionKey={terminalFor}
        sessionId={terminalSession?.sessionId ?? null}
        target={terminalTarget}
        cwd={terminalCwd}
        state={terminalSession?.state ?? null}
        doing={terminalSession?.doing ?? null}
        model={terminalSession?.model ?? null}
        onterminal={() => (viewOverride = "terminal")}
        onclose={() => {
          terminalFor = null;
          viewOverride = null;
          fresh = null;
        }}
      />
    {/if}
  {/if}

  <footer>
    <span>
      {t("footer.manage")}
    </span>
    <span class="spacer"></span>
    <span class="muted">v{__APP_VERSION__}</span>
  </footer>
</div>

{#if prefs.drawer.open}
  <Drawer onclose={() => setDrawerOpen(false)}>
    {#if prefs.drawer.tab === "diff"}
      <Diff session={selectedSession} {sessions} {recentDirs} />
    {:else if prefs.drawer.tab === "queue"}
      <Queue
        {sessions}
        {selected}
        {recentDirs}
        onselect={(id) => (selected = id)}
      />
    {:else}
      <FeedPanel {sessions} {now} onpick={(id) => (selected = id)} />
    {/if}
  </Drawer>
{/if}

{#if settingsOpen}
  <Settings {models} onclose={() => (settingsOpen = false)} />
{/if}

{#if historyOpen}
  <History
    liveIds={sessions.map((s) => s.sessionId)}
    onstarted={onStarted}
    onattach={onHistoryAttach}
    onclose={() => (historyOpen = false)}
  />
{/if}

{#if newSessionOpen}
  <NewSession
    {recentDirs}
    onstarted={onStarted}
    onclose={() => (newSessionOpen = false)}
  />
{/if}

{#if arming}
  <ArmSession
    name={arming.name}
    onarm={(rounds) => {
      const row = arming;
      arming = null;
      if (row) void armRunning(row, "", rounds);
    }}
    oncancel={() => (arming = null)}
  />
{/if}

{#if pending}
  <Confirm
    title={t("confirm.title", {
      action: actionLabel(pending.action),
      name: pending.session.name,
    })}
    body={actionWarning(pending.action, pending.session)}
    confirmLabel={actionLabel(pending.action)}
    remember={pending.action as ConfirmKey}
    onconfirm={() => pending && run(pending.action, pending.session)}
    oncancel={() => (pending = null)}
  />
{/if}

<style>
  /* Everything the panel shows besides the table and the drawer is a dialog
     over the top of both. The drawer is fixed to the right edge, so the shell
     keeps its own full-height column and is given room by a margin. */
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  header {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-raised);
    flex: none;
  }
  .summary {
    display: flex;
    gap: 6px;
    /* The gauges lead the row; everything that acts on the fleet is pushed to
       the trailing edge, where it was. */
    margin-left: auto;
  }
  .gear {
    font: inherit;
    font-size: 20px;
    line-height: 1;
    width: 32px;
    height: 32px;
    border: 1px solid transparent;
    border-radius: var(--radius);
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    flex: none;
  }
  .gear:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  .gear.on {
    border-color: var(--accent);
    color: var(--accent);
  }

  .chip {
    font-size: 11px;
    padding: 3px 8px;
    border-radius: 99px;
    border: 1px solid var(--border-strong);
    color: var(--text-dim);
    white-space: nowrap;
  }
  .chip.attention {
    color: var(--state-needs-you);
    border-color: var(--state-needs-you);
    font-weight: 600;
  }
  .chip.muted {
    color: var(--text-faint);
  }

  .filters {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 7px 14px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .chip.toggle {
    font-family: inherit;
    background: transparent;
    cursor: pointer;
  }
  .chip.toggle:hover {
    color: var(--text);
  }
  .chip.toggle.on {
    border-color: var(--accent);
    color: var(--accent);
    font-weight: 500;
  }
  .search {
    font: inherit;
    font-size: 12px;
    margin-left: auto;
    width: 260px;
    padding: 3px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 99px;
    background: var(--bg-raised);
    color: var(--text);
  }
  .search::placeholder {
    color: var(--text-faint);
  }
  .search:focus-visible {
    outline: none;
    border-color: var(--accent);
  }
  .clear {
    font: inherit;
    font-size: 11px;
    padding: 3px 6px;
    border: none;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .clear:hover {
    color: var(--text);
  }

  .notice {
    padding: 8px 14px;
    font-size: 12px;
    border-bottom: 1px solid var(--border);
  }
  .notice.error {
    color: var(--danger);
  }

  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    color: var(--text-dim);
  }
  .empty p {
    margin: 0;
  }
  .hint {
    font-size: 12px;
    color: var(--text-faint);
  }
  .table-wrap {
    flex: 1;
    overflow: auto;
  }
  table {
    /* Not 100%: at 125% display scaling the table rounds up to a pixel wider
       than its container, and the webview answers that with a horizontal
       scrollbar that never goes away. One pixel of slack costs nothing and
       still lets min-width below trigger a real scroll when it is needed. */
    width: calc(100% - 1px);
    /* The fixed widths only hold down to the floor the markup sets inline
       (from the visible columns and the mode); below it the table scrolls
       rather than squeezing every column into illegibility. */
    /* Separate, not collapsed: under fractional display scaling a collapsed
       border rounds the table a sub-pixel wider than its container, which the
       webview answers with a permanent horizontal scrollbar. Row rules live on
       the cells instead. */
    border-collapse: separate;
    border-spacing: 0;
    table-layout: fixed;
  }
  thead th {
    position: sticky;
    top: 0;
    background: var(--bg);
    text-align: left;
    padding: 0;
    border-bottom: 1px solid var(--border);
    white-space: nowrap;
  }
  thead th {
    position: relative;
  }
  /* The grip sits on the column's trailing edge and overhangs it slightly, so
     the target is wide enough to hit without the header looking padded. */
  .grip {
    position: absolute;
    padding: 0;
    border: 0;
    background: transparent;
    appearance: none;
    top: 0;
    right: -3px;
    width: 7px;
    height: 100%;
    cursor: col-resize;
    /* Above the neighbouring header's sort button, or the edge between two
       columns would sort instead of resize. */
    z-index: 1;
    touch-action: none;
  }
  .grip::after {
    content: "";
    position: absolute;
    top: 4px;
    bottom: 4px;
    left: 3px;
    width: 1px;
    background: var(--border-strong);
    opacity: 0;
  }
  thead th:hover .grip::after,
  .grip:focus-visible::after,
  thead th.resizing .grip::after {
    opacity: 1;
    background: var(--accent);
  }
  .grip:focus-visible {
    outline: none;
  }
  thead th button {
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-faint);
    width: 100%;
    padding: 6px 10px;
    border: none;
    background: transparent;
    text-align: inherit;
    cursor: pointer;
  }
  thead th.right,
  td.right {
    text-align: right;
  }
  thead th.sorted button {
    color: var(--text-dim);
  }
  thead th button:hover {
    color: var(--text);
  }
  .arrow {
    display: inline-block;
    width: 10px;
    margin-left: 4px;
    font-size: 8px;
    vertical-align: middle;
  }
  tbody tr {
    height: var(--row-height);
    cursor: default;
  }
  tbody td {
    border-bottom: 1px solid var(--border);
  }
  tbody tr:hover {
    background: var(--bg-hover);
  }
  tbody tr.selected {
    background: var(--bg-hover);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  td {
    padding: 0 10px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .col-name {
    font-weight: 500;
  }
  /* The name is the row's primary action, so it is a button — but it has to
     read as the name, not as a control: no chrome until the pointer is on it. */
  button.name {
    font: inherit;
    font-weight: inherit;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    cursor: pointer;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: left;
  }
  button.name:hover,
  button.name:focus-visible {
    color: var(--accent);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .col-act {
    overflow: visible;
  }
  /* One box around a row's controls, so their width can be measured rather
     than estimated; it lays them out exactly as the cell did. */
  .acts {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    white-space: nowrap;
  }

  /* Fit density: the Doing cell wraps and the row grows to hold it. The
     fixed row height becomes a floor (table rows treat height that way), so
     a short line costs nothing and a long one is not cut off. */
  :global(html[data-density="fit"]) td.col-doing,
  :global(html[data-density="fit"]) td.col-doing .doing,
  :global(html[data-density="fit"]) td.col-doing .question {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  :global(html[data-density="fit"]) td.col-doing .doing {
    display: block;
    line-height: 1.45;
    /* A runaway answer scrolls inside its own cell rather than owning the
       window; everything shorter than this is simply shown. */
    max-height: 240px;
    overflow: auto;
  }
  :global(html[data-density="fit"]) tbody td {
    vertical-align: top;
    padding-top: 8px;
    padding-bottom: 8px;
  }

  /* A selected row shows its Doing cell in full: the column is one line wide
     because forty rows of prose is not a table, but the row you asked about
     is not forty rows. The tooltip still carries the text for a row that is
     merely hovered. */
  tbody tr.selected td {
    vertical-align: top;
    padding-top: 7px;
  }
  tbody tr.selected td.col-doing,
  tbody tr.selected td.col-doing .doing,
  tbody tr.selected td.col-doing .question {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  tbody tr.selected td.col-doing .doing {
    display: block;
    /* Enough for a paragraph; beyond that the row would own the window. */
    max-height: 180px;
    overflow: auto;
    line-height: 1.45;
    padding: 2px 0 4px;
  }

  .raise {
    font: inherit;
    font-size: 11px;
    padding: 2px 8px;
    border-radius: 99px;
    border: 1px solid var(--border-strong);
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    /* Visible enough to be discoverable, quiet enough not to compete with the
       state column for the eye. */
    opacity: 0.45;
  }
  tbody tr:hover .raise,
  tbody tr.selected .raise,
  .raise:focus-visible {
    opacity: 1;
  }
  .raise:hover {
    color: var(--text);
    border-color: var(--accent);
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .dim {
    color: var(--text-dim);
  }
  .doing {
    font-family: var(--font-mono);
    font-size: 12px;
    color: var(--text-dim);
  }
  .question {
    color: var(--state-needs-you);
    font-weight: 500;
  }
  .faint {
    color: var(--text-faint);
  }
  .glyph {
    display: inline-block;
    width: 14px;
    color: var(--text-faint);
  }
  .mono {
    font-family: var(--font-mono);
    font-size: 12px;
  }
  /* The context cell carries a meter and, when it matters, a marker beside
     it; neither may push the other out of the row. */
  .stack {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
  }
  .warn-mark {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 99px;
    font-size: 10px;
    font-weight: 700;
    line-height: 14px;
    text-align: center;
    color: var(--bg);
    background: var(--state-needs-you);
    cursor: help;
  }
  .chip.warn {
    color: var(--state-needs-you);
    border-color: var(--state-needs-you);
  }
  /* A cache share this low is the finding, not a neutral number. */
  .mono.poor {
    color: var(--state-needs-you);
  }
  /* An armed session says so beside its state, and the marker is the way to
     stop it: a loop you cannot see is a loop you cannot call off. */
  .auto {
    margin-left: 6px;
    padding: 1px 5px;
    border-radius: 99px;
    border: 1px solid var(--accent);
    background: transparent;
    font: inherit;
    font-size: 10px;
    line-height: 1.4;
    color: var(--accent);
    cursor: pointer;
  }
  .auto:hover {
    background: var(--bg-hover);
  }
  /* The same marker, offered rather than reporting. Faint rather than
     hidden — a control nobody can find is a control nobody has — and it
     comes up to full on the row the pointer is over. */
  .auto.add {
    border-color: var(--border-strong);
    color: var(--text-dim);
    opacity: 0.4;
  }
  tr:hover .auto.add,
  .auto.add:focus-visible {
    opacity: 1;
  }

  /* Quiet, but in the accent: a session reachable from outside this window
     is worth noticing on the row it belongs to. */
  .rc {
    margin-left: 6px;
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid var(--accent);
    font-size: 9px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--accent);
  }
  /* Counts, not a sentence: the marks sit on one line and keep their own
     colours — unpushed work reads as the warmer of the two. */
  .git {
    display: inline-flex;
    gap: 6px;
    align-items: baseline;
    white-space: nowrap;
  }

  .git-mark {
    font-size: 12px;
  }

  .git-mark.changed {
    color: var(--state-needs-you);
  }

  .git-mark.ahead {
    color: var(--danger);
  }

  .git-mark.behind {
    color: var(--text-dim);
  }

  .git-clean {
    color: var(--state-working);
  }

  .effort {
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 99px;
    border: 1px solid var(--border-strong);
    color: var(--text-dim);
    white-space: nowrap;
  }

  .new {
    font: inherit;
    font-size: 11px;
    padding: 4px 10px;
    border: 1px solid var(--accent);
    border-radius: 6px;
    background: var(--bg);
    color: var(--accent);
    cursor: pointer;
  }

  .new:hover {
    background: var(--bg-hover);
  }

  /* History is the second way in, not a second primary action: same shape as
     the start button, in the quiet register the filters use. */
  .new.quiet {
    border-color: var(--border-strong);
    color: var(--text-dim);
  }

  .new.quiet:hover,
  .new.quiet.on {
    color: var(--text);
  }

  .act {
    font: inherit;
    font-size: 10px;
    padding: 2px 6px;
    margin-left: 4px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
  }

  .act:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  /* A wake in flight: the row says so, and says nothing else will start. */
  .act:disabled {
    cursor: default;
    opacity: 0.55;
  }

  .act:disabled:hover {
    background: var(--bg);
    color: var(--text-dim);
  }

  .act.busy {
    opacity: 1;
    border-color: color-mix(in srgb, var(--state-working) 50%, var(--border));
    color: var(--state-working);
  }

  .act.danger {
    border-color: color-mix(in srgb, var(--danger) 50%, var(--border));
    color: var(--danger);
  }

  .ro {
    font-size: 10px;
    color: var(--text-faint);
    margin-right: 4px;
  }

  .report {
    display: block;
  }

  .report-head {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
  }

  .report-head button {
    margin-left: auto;
    font: inherit;
    border: 0;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
    font-size: 14px;
    line-height: 1;
  }

  .report pre {
    margin: 6px 0 0;
    max-height: 160px;
    overflow: auto;
    font-family: var(--font-mono);
    font-size: 11px;
    white-space: pre-wrap;
    color: var(--text-dim);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px;
    border-top: 1px solid var(--border);
    background: var(--bg-raised);
    font-size: 11px;
    color: var(--text-faint);
    flex: none;
  }
  .spacer {
    flex: 1;
  }
  .muted {
    color: var(--text-faint);
  }
</style>
