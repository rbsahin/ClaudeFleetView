<script lang="ts">
  import Sparkline from "./Sparkline.svelte";
  import {
    formatBytes,
    formatPct,
    type AccountQuota,
    type HostMetrics,
    type Quota,
    type QuotaLimit,
  } from "./types";

  let {
    host,
    quotas = [],
  }: { host: HostMetrics | null; quotas?: AccountQuota[] } = $props();

  const cpuTitle = $derived(
    host
      ? `${formatPct(host.cpu)}% of ${host.cores} logical cores · last 60 s`
      : "Waiting for the first sample"
  );
  const memTitle = $derived(
    host
      ? `${formatBytes(host.memUsed)} of ${formatBytes(host.memTotal)} in use · last 60 s`
      : "Waiting for the first sample"
  );

  /** Anything older than this reads as a figure nobody has refreshed. */
  const STALE_AFTER = 10 * 60_000;

  /** The accounts to draw. An empty list — a host that has not ticked yet —
   *  still draws one pair of gauges, showing dashes, so the header does not
   *  change width on the first sample. */
  const rows = $derived(
    quotas.length
      ? quotas
      : [
          {
            id: "default",
            label: "",
            quota: null as Quota | null,
          },
        ]
  );

  /** Names are shown only once there is more than one account to tell apart:
   *  a single account needs no label, and that is what every build before
   *  accounts existed showed. */
  const named = $derived(rows.length > 1);

  /** `2h 10m`, `14m` — a countdown does not need seconds. */
  function until(at: number | null): string | null {
    if (at === null) return null;
    const ms = at - Date.now();
    if (!Number.isFinite(ms) || ms <= 0) return null;
    const mins = Math.round(ms / 60_000);
    if (mins < 60) return `${mins}m`;
    const hours = Math.floor(mins / 60);
    if (hours < 24) return `${hours}h ${mins % 60}m`;
    return `${Math.floor(hours / 24)}d ${hours % 24}h`;
  }

  /** A figure from the CLI's own cache, or one nobody has rewritten in a
   *  while, describes a window that may have turned over since — shown faded
   *  rather than as fact. */
  function isStale(quota: Quota | null): boolean {
    return (
      quota === null ||
      quota.source !== "live" ||
      quota.fetchedAt === null ||
      Date.now() - quota.fetchedAt > STALE_AFTER
    );
  }

  /** What the account is called in the header: its label, else its id — the
   *  id is what the user can see and remove in Settings, so it is never a
   *  nameless row. */
  function name(account: { id: string; label: string }): string {
    return account.label || account.id;
  }

  /** `live` / `cache` beside the name, so a figure the CLI cached days ago is
   *  not read as this account's current standing. Only drawn when accounts are
   *  named: a single account says the same thing through the gauges' fading
   *  and their tooltips. */
  function mark(quota: Quota | null): string {
    if (!quota || quota.source === "none") return "—";
    return quota.source === "live" ? "live" : "cache";
  }

  function accountTitle(
    account: { id: string; label: string },
    quota: Quota | null
  ): string {
    const lines = [account.label ? account.label : `Account ${account.id}`];
    if (!quota || quota.source === "none") {
      lines.push("No usage figures for this account");
      lines.push("Its status line writes them while one of its sessions runs");
      return lines.join("\n");
    }
    lines.push(
      quota.source === "live"
        ? "figures from the status line's own dump"
        : "figures from the CLI's cache, which can be days old"
    );
    if (quota.fetchedAt) lines.push(new Date(quota.fetchedAt).toLocaleString());
    return lines.join("\n");
  }

  function title(
    quota: Quota | null,
    limit: QuotaLimit | null,
    window: string
  ): string {
    if (!limit) {
      return (
        `No ${window} usage figure yet\n` +
        "The status line writes it while a session runs"
      );
    }
    const left = until(limit.resetsAt);
    const lines = [
      `${limit.pct.toFixed(0)}% of the ${window} allowance used · ` +
        `${(100 - limit.pct).toFixed(0)}% left`,
      left ? `resets in ${left}` : "reset time unknown",
    ];
    if (quota?.fetchedAt) {
      const how = quota.source === "live" ? "measured" : "cached by the CLI";
      lines.push(`${how} ${new Date(quota.fetchedAt).toLocaleString()}`);
    }
    if (isStale(quota)) lines.push("stale — nothing has refreshed this lately");
    return lines.join("\n");
  }

  // The same three bands as the context meter: the number is the value, the
  // bar only says how close the allowance is to spent.
  function band(pct: number): string {
    return pct >= 90 ? "high" : pct >= 70 ? "mid" : "low";
  }
</script>

<div class="host" class:multi={named}>
  <div class="gauge" title={cpuTitle}>
    <span class="label">CPU</span>
    <span class="value mono">{host ? `${formatPct(host.cpu)}%` : "—"}</span>
    <Sparkline
      values={host?.cpuHistory ?? []}
      label="Host CPU, last 60 seconds"
    />
  </div>
  <div class="gauge" title={memTitle}>
    <span class="label">RAM</span>
    <span class="value mono">{host ? `${formatPct(host.memPct)}%` : "—"}</span>
    <Sparkline
      values={host?.memHistory ?? []}
      label="Host memory, last 60 seconds"
    />
  </div>

  {#each rows as account (account.id)}
    <span class="sep" aria-hidden="true"></span>

    {#if named}
      <span class="account" title={accountTitle(account, account.quota)}>
        <span class="who">{name(account)}</span>
        <span class="mark" data-source={account.quota?.source ?? "none"}
          >{mark(account.quota)}</span
        >
      </span>
    {/if}

    {#each [{ key: "5H", limit: account.quota?.fiveHour ?? null, window: "5-hour" }, { key: "7D", limit: account.quota?.sevenDay ?? null, window: "7-day" }] as gauge (gauge.key)}
      <div
        class="gauge"
        class:stale={isStale(account.quota)}
        title={title(account.quota, gauge.limit, gauge.window)}
      >
        <span class="label">{gauge.key}</span>
        <span class="value mono"
          >{gauge.limit ? `${formatPct(gauge.limit.pct)}%` : "—"}</span
        >
        <span
          class="track"
          role="meter"
          aria-label="{name(account) ||
            'Account'} {gauge.window} allowance used"
          aria-valuenow={gauge.limit ? Math.round(gauge.limit.pct) : 0}
          aria-valuemin="0"
          aria-valuemax="100"
          ><span
            class="fill"
            data-band={band(gauge.limit?.pct ?? 0)}
            style="width: {gauge.limit?.pct ?? 0}%"
          ></span></span
        >
      </div>
    {/each}
  {/each}
</div>

<style>
  .host {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .gauge {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .sep {
    width: 1px;
    height: 16px;
    background: var(--border);
  }
  .label {
    font-size: 10px;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  .value {
    min-width: 38px;
    text-align: right;
    font-size: 12px;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .mono {
    font-family: var(--font-mono);
  }
  .track {
    width: 72px;
    height: 4px;
    border-radius: 2px;
    background: var(--border);
    overflow: hidden;
    flex: none;
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: 2px;
    transition: width 0.3s ease;
  }
  .fill[data-band="low"] { background: var(--state-idle); }
  .fill[data-band="mid"] { background: var(--state-needs-you); }
  .fill[data-band="high"] { background: var(--state-permission); }

  .stale {
    opacity: 0.5;
  }

  /* The account's name, drawn only when there is more than one: a chip rather
     than a column, because the header is one row at any window width. */
  .account {
    display: flex;
    align-items: baseline;
    gap: 4px;
    max-width: 120px;
  }
  .who {
    font-size: 11px;
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mark {
    font-size: 9px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-faint);
    flex: none;
  }
  /* Two gauges per account: past one account the bars give up width so the
     header stays a single row. */
  .multi .track {
    width: 44px;
  }
  .multi {
    gap: 10px;
  }

  /* Live is the figure to trust; the other two are the ones to discount, so
     only they are dimmed further. */
  .mark[data-source="live"] {
    color: var(--state-idle);
  }
</style>
