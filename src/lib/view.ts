// Turning the raw session list into the rows the table shows: which ones pass
// the filter, and in what order.

import { rate } from "./burn";
import { t, tn } from "./i18n";
import { estimate } from "./cost";
import { windowFor, type ColumnKey, type Prefs } from "./prefs.svelte";
import {
  usageTotals,
  type GitStatus,
  type ProcMetrics,
  type Session,
  type SessionState,
} from "./types";

/** Sort order for the state column: what is waiting on a person first, then
 *  what is making progress, then what is not. Alphabetical would bury a
 *  permission prompt under the idle sessions. */
const STATE_RANK: Record<SessionState, number> = {
  permission: 0,
  needs_you: 1,
  working: 2,
  idle: 3,
  unknown: 4,
  // Nothing is running, so nothing on it is waiting: the bottom either way.
  asleep: 5,
};

/** Low to max. Unrecorded is -1, which the comparator keeps at the bottom
 *  whichever way the column is sorted. */
const EFFORT_RANK: Record<string, number> = {
  low: 0,
  medium: 1,
  high: 2,
  xhigh: 3,
  max: 4,
};

/** One mark per thing the repository is holding: loose changes, commits that
 *  have not been pushed, commits that have not been pulled. A clean tree in
 *  sync produces none, which is what the column shows as a tick. */
export function gitMarks(
  g: GitStatus
): { kind: "changed" | "ahead" | "behind"; label: string }[] {
  const marks: { kind: "changed" | "ahead" | "behind"; label: string }[] = [];
  if (g.changed > 0) marks.push({ kind: "changed", label: `●${g.changed}` });
  if (g.ahead > 0) marks.push({ kind: "ahead", label: `↑${g.ahead}` });
  if (g.behind > 0) marks.push({ kind: "behind", label: `↓${g.behind}` });
  return marks;
}

/** The whole state of the tree in words, for the cell's tooltip: the column
 *  itself only has room for counts. */
export function gitHint(g: GitStatus): string {
  const lines: string[] = [];

  if (g.changed > 0) {
    lines.push(tn("table.gitChangedOne", "table.gitChanged", g.changed));
    // Only the parts that are actually there: "0 staged" is noise in a
    // tooltip read at a glance.
    const parts = [
      g.staged > 0 && t("table.gitStaged", { n: g.staged }),
      g.unstaged > 0 && t("table.gitUnstaged", { n: g.unstaged }),
      g.untracked > 0 && t("table.gitUntracked", { n: g.untracked }),
      g.conflicts > 0 && t("table.gitConflicts", { n: g.conflicts }),
    ].filter((p): p is string => !!p);
    if (parts.length > 0) lines.push(parts.join(" · "));
  }

  if (g.upstream) {
    if (g.ahead > 0) {
      lines.push(
        t(g.ahead === 1 ? "table.gitAheadOne" : "table.gitAhead", {
          n: g.ahead,
          upstream: g.upstream,
        })
      );
    }
    if (g.behind > 0) {
      lines.push(
        t(g.behind === 1 ? "table.gitBehindOne" : "table.gitBehind", {
          n: g.behind,
          upstream: g.upstream,
        })
      );
    }
    if (g.ahead === 0 && g.behind === 0) {
      lines.push(t("table.gitInSync", { upstream: g.upstream }));
    }
  } else {
    // Without an upstream there is no count to give: the branch has never
    // been pushed anywhere, which is worth saying outright.
    lines.push(t("table.gitNoUpstream"));
  }

  if (g.changed === 0 && g.ahead === 0 && g.behind === 0) {
    lines.unshift(t("table.gitClean"));
  }
  return lines.join("\n");
}

export function projectLabel(s: Session): string {
  if (s.repo && s.branch) return `${s.repo} · ${s.branch}`;
  if (s.repo) return s.repo;
  const parts = s.cwd.split(/[\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? s.cwd;
}

/** Context full enough that every turn is now paying to carry it. */
const COMPACT_NOW = 0.85;

/** And the quieter case: a session parked on a large context. Nothing is being
 *  spent while it sits there, but the next prompt pays for all of it, so this
 *  is the moment to clear it rather than after. */
const COMPACT_IDLE = 0.6;
const COMPACT_IDLE_MS = 15 * 60 * 1000;

export type Advice = "now" | "idle" | "none";

/** Whether a session is carrying context it would be cheaper to compact.
 *  Purely a read of numbers already on the row - nothing is asked of a model
 *  to work it out. */
export function compactAdvice(s: Session, at = Date.now()): Advice {
  const fraction = contextFraction(s);
  if (fraction < 0) return "none";
  if (fraction >= COMPACT_NOW) return "now";
  const since = s.lastActivityAt ?? s.stateSince ?? s.updatedAt;
  const idle = since ? at - since : 0;
  if (fraction >= COMPACT_IDLE && idle >= COMPACT_IDLE_MS && s.state !== "working") {
    return "idle";
  }
  return "none";
}

function contextFraction(s: Session): number {
  if (!s.context || s.context.tokens <= 0) return -1;
  const limit = windowFor(s.model, s.context.windowLimit);
  return limit > 0 ? s.context.tokens / limit : -1;
}

/** Sort keys are compared as numbers where the column is a number and as
 *  locale-aware strings where it is text; a missing value sorts last in either
 *  direction, so empty rows do not take the top of the table. */
function key(
  s: Session,
  usage: ProcMetrics | undefined,
  column: ColumnKey
): number | string {
  switch (column) {
    case "state":
      return STATE_RANK[s.state];
    case "name":
      return s.name.toLocaleLowerCase();
    case "project":
      return projectLabel(s).toLocaleLowerCase();
    case "doing":
      return (s.pendingQuestion ?? s.doing ?? "").toLocaleLowerCase();
    case "context":
      return contextFraction(s);
    case "cpu":
      return usage ? usage.cpu : -1;
    case "mem":
      return usage ? usage.mem : -1;
    case "source":
      return t(`source.${s.source}`);
    // Both are "how long ago", so the older timestamp is the larger duration;
    // the sort is on the duration, not on the instant.
    case "idle":
      return -(s.lastActivityAt ?? s.stateSince ?? s.updatedAt ?? 0);
    case "uptime":
      return -(s.startedAt ?? 0);
    case "model":
      return (s.model ?? "").toLocaleLowerCase();
    case "branch":
      return (s.branch ?? "").toLocaleLowerCase();
    // Sorted by how much is unsaved, not alphabetically: the question the
    // column answers is which tree has the most waiting in it. Unpushed
    // commits weigh more than loose edits — they are finished work.
    case "git":
      return s.git ? s.git.changed + s.git.ahead * 2 : -1;
    // Effort is a scale, not a word: sorting it alphabetically would put max
    // between low and medium.
    case "effort":
      return EFFORT_RANK[(s.effort ?? "").toLowerCase()] ?? -1;
    case "cache":
      return usageTotals(s.usage)?.cacheHit ?? -1;
    case "burn":
      return rate(s.sessionId) ?? -1;
    case "spend":
      return usageTotals(s.usage)?.tokens ?? -1;
    case "cost": {
      const spend = estimate(s.usage);
      return spend ? spend.usd : -1;
    }
  }
}

export function matchesFilter(s: Session, filter: Prefs["filter"]): boolean {
  if (filter.states.length > 0 && !filter.states.includes(s.state)) return false;
  if (filter.compact && compactAdvice(s) === "none") return false;
  const q = filter.query.trim().toLocaleLowerCase();
  if (!q) return true;
  return [s.name, s.cwd, s.repo, s.branch, s.model, s.effort, s.doing, s.pendingQuestion]
    .filter((v): v is string => !!v)
    .some((v) => v.toLocaleLowerCase().includes(q));
}

/** Built once. `localeCompare` builds a collator per call, and sorting the
 *  table calls it O(n log n) times per list. Default options, so the order is
 *  exactly what it was. */
const byName = new Intl.Collator();

export function arrange(
  sessions: Session[],
  procs: Record<string, ProcMetrics>,
  prefs: Prefs
): Session[] {
  const rows = sessions.filter((s) => matchesFilter(s, prefs.filter));
  const dir = prefs.sort.dir === "desc" ? -1 : 1;
  return rows.sort((a, b) => {
    const ka = key(a, procs[String(a.pid)], prefs.sort.key);
    const kb = key(b, procs[String(b.pid)], prefs.sort.key);
    if (ka === kb) return byName.compare(a.name, b.name);
    if (typeof ka === "number" && typeof kb === "number") {
      // An absent value is -1; it stays at the bottom either way round.
      if (ka < 0 !== kb < 0) return ka < 0 ? 1 : -1;
      return (ka - kb) * dir;
    }
    return byName.compare(String(ka), String(kb)) * dir;
  });
}
