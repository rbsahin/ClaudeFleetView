import { has, t } from "./i18n";

export type SessionState =
  | "working"
  | "idle"
  | "needs_you"
  | "permission"
  | "asleep"
  | "unknown";

export type Ownership = "attached" | "observed";

export type Source =
  | "terminal"
  | "vs_code"
  | "jet_brains"
  | "fleet_view"
  | "unknown";

export interface Context {
  tokens: number;
  input: number;
  cacheRead: number;
  cacheCreate: number;
  windowLimit: number;
}

/** What one model cost a session, in tokens. The key it is stored under is a
 *  model id, with `#fast` appended where fast-mode rates applied. */
export interface ModelUsage {
  requests: number;
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite5m: number;
  cacheWrite1h: number;
}

export interface Usage {
  byModel: Record<string, ModelUsage>;
  /** The totals start mid-transcript: a floor, not the whole session. */
  partial: boolean;
}

export interface UsageTotals extends ModelUsage {
  /** Everything the session has pushed through a model, billable or cached. */
  tokens: number;
  /** Share of the input side that came from the cache, 0-1; -1 when there is
   *  no input side yet to take a share of. */
  cacheHit: number;
}

export function usageTotals(usage: Usage | null): UsageTotals | null {
  if (!usage) return null;
  const sum: UsageTotals = {
    requests: 0,
    input: 0,
    output: 0,
    cacheRead: 0,
    cacheWrite5m: 0,
    cacheWrite1h: 0,
    tokens: 0,
    cacheHit: -1,
  };
  for (const m of Object.values(usage.byModel)) {
    sum.requests += m.requests;
    sum.input += m.input;
    sum.output += m.output;
    sum.cacheRead += m.cacheRead;
    sum.cacheWrite5m += m.cacheWrite5m;
    sum.cacheWrite1h += m.cacheWrite1h;
  }
  const prompt = sum.input + sum.cacheRead + sum.cacheWrite5m + sum.cacheWrite1h;
  sum.tokens = prompt + sum.output;
  // Written tokens count against the hit rate as well as read ones: a prefix
  // that is rewritten every turn is exactly the case worth seeing.
  if (prompt > 0) sum.cacheHit = sum.cacheRead / prompt;
  return sum.requests > 0 ? sum : null;
}

/** What a session's repository has that is not saved anywhere yet. The
 *  breakdown overlaps on purpose: a file with both a staged and an unstaged
 *  hunk is in `staged` and `unstaged`, while `changed` counts it once. */
export interface GitStatus {
  changed: number;
  staged: number;
  unstaged: number;
  untracked: number;
  conflicts: number;
  /** Commits the upstream does not have, and commits this branch does not.
   *  Both 0 when there is no upstream — `upstream` tells the two apart. */
  ahead: number;
  behind: number;
  /** `origin/main`, or null for a branch with no upstream and for a detached
   *  head: nothing is waiting to be pushed when there is nowhere to push. */
  upstream: string | null;
}

export interface Session {
  sessionId: string;
  pid: number;
  procStart: string | null;

  name: string;
  cwd: string;
  repo: string | null;
  branch: string | null;
  /** Uncommitted and unpushed counts; null outside a repository, or when git
   *  could not be read. */
  git: GitStatus | null;
  version: string | null;

  state: SessionState;
  rawStatus: string | null;
  stateSince: number | null;
  ownership: Ownership;
  source: Source;
  /** The registry's own `kind`: only a background session can be driven. */
  kind: string | null;
  /** The short id `claude attach|logs|stop|rm` take; null if not a job. */
  jobId: string | null;
  /** Bridged to Remote Control: drivable from claude.ai as well as here. */
  remote: boolean;

  context: Context | null;
  model: string | null;
  /** Reasoning effort as the transcript records it; null when it does not. */
  effort: string | null;
  /** Cumulative spend, per model; null until a response has been counted. */
  usage: Usage | null;
  doing: string | null;
  lastUserMessage: string | null;
  pendingQuestion: string | null;
  /** The brief the session left for its own next run, under the auto-continue
   *  protocol; null when it did not write one. */
  handoff: string | null;
  /** It reported the whole job finished. */
  handoffDone: boolean;

  startedAt: number | null;
  updatedAt: number | null;
  lastActivityAt: number | null;
}

/** `176542` reads as `177k`; small counts stay exact. */
export function formatTokens(n: number): string {
  if (n < 1000) return String(n);
  return `${Math.round(n / 1000)}k`;
}

/** `xhigh` reads as `Extra high`; a value no build of ours wrote is shown as
 *  it came rather than hidden. */
export function formatEffort(effort: string | null): string | null {
  if (!effort) return null;
  const key = `effort.${effort.toLowerCase()}`;
  return has(key) ? t(key) : effort;
}

/** Glyph as well as colour, so the source reads without relying on hue. */
export const SOURCE_GLYPH: Record<Source, string> = {
  terminal: "▸",
  vs_code: "‹›",
  jet_brains: "◆",
  fleet_view: "▣",
  unknown: "·",
};

/** `now` is a parameter so a caller that already has a ticking clock can pass
 *  it and have the string re-render with it; everywhere else reads it here. */
export function relativeTime(ms: number | null, now = Date.now()): string {
  if (!ms) return "—";
  const secs = Math.max(0, Math.round((now - ms) / 1000));
  if (secs < 10) return "now";
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h ${mins % 60}m`;
  return `${Math.floor(hours / 24)}d`;
}

export interface HostMetrics {
  cpu: number;
  memUsed: number;
  memTotal: number;
  memPct: number;
  cores: number;
  cpuHistory: number[];
  memHistory: number[];
  sampledAt: number | null;
}

export interface ProcMetrics {
  /** Share of the whole machine, 0–100, for the session's whole process tree. */
  cpu: number;
  mem: number;
  procs: number;
}

/** One rate-limit window's usage, as a share of the account's allowance. */
export interface QuotaLimit {
  /** 0-100. */
  pct: number;
  /** Unix ms, or null when the source carries no reset time. */
  resetsAt: number | null;
}

/** `live` is the status line's dump of the CLI's own `rate_limits`; `cache`
 *  is `~/.claude.json`, which can be days old. */
export type QuotaSource = "live" | "cache" | "none";

export interface Quota {
  fiveHour: QuotaLimit | null;
  sevenDay: QuotaLimit | null;
  /** Unix ms the figures were written by their source, not read by us. */
  fetchedAt: number | null;
  source: QuotaSource;
}

/** One account's usage, under the name it is listed by. A single-account
 *  machine gets exactly one of these, with an empty label. */
export interface AccountQuota {
  id: string;
  label: string;
  quota: Quota;
}

export interface MetricsPayload {
  host: HostMetrics;
  /** One entry per account the preferences name, in their order. */
  quotas: AccountQuota[];
  /** Keyed by the session's pid, as a string. */
  sessions: Record<string, ProcMetrics>;
}

/** `1.8 GB`, `742 MB` — two significant figures is all a monitor needs. */
export function formatBytes(n: number): string {
  if (n <= 0) return "—";
  const gb = n / 1024 ** 3;
  if (gb >= 1) return `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`;
  return `${Math.round(n / 1024 ** 2)} MB`;
}

/** Below a tenth of a percent the number is noise, so it reads as a dash. */
export function formatPct(n: number | undefined): string {
  if (n === undefined) return "—";
  if (n < 0.1) return "0";
  return n < 10 ? n.toFixed(1) : String(Math.round(n));
}
