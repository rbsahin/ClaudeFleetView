<script lang="ts">
  import { t } from "./i18n";
  import { type SpawnResult } from "./manage";
  import { relativeTime } from "./types";
  import {
    historyLabel,
    matches,
    resumeSession,
    sessionHistory,
    type HistoryEntry,
  } from "./history";

  interface Props {
    /** Session ids already in the fleet: those rows attach rather than
     *  resume — the conversation is running, it just is not on screen. */
    liveIds: string[];
    /** Same shape the start dialog reports with, so the panel attaches to a
     *  resumed session exactly as it does to a fresh one. */
    onstarted: (
      result: SpawnResult,
      auto: { prompt: string; rounds: number | null } | null,
      cwd: string
    ) => void;
    onattach: (sessionId: string) => void;
    onclose: () => void;
  }

  let { liveIds, onstarted, onattach, onclose }: Props = $props();

  let entries = $state<HistoryEntry[]>([]);
  let loading = $state(true);
  let query = $state("");
  /** The row being resumed, by session id: the CLI takes a moment to answer
   *  and a second click would start a second copy. */
  let busy = $state<string | null>(null);
  let error = $state<string | null>(null);

  const live = $derived(new Set(liveIds));
  const shown = $derived(entries.filter((e) => matches(e, query)));

  $effect(() => {
    sessionHistory()
      .then((list) => (entries = list))
      .catch((e) => (error = String(e)))
      .finally(() => (loading = false));
  });

  async function pick(entry: HistoryEntry) {
    // Already running: there is nothing to resume, only to open.
    if (live.has(entry.sessionId)) {
      onattach(entry.sessionId);
      return;
    }
    if (busy) return;
    busy = entry.sessionId;
    error = null;
    try {
      onstarted(await resumeSession(entry), null, entry.cwd);
    } catch (e) {
      error = String(e);
    } finally {
      busy = null;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation" onclick={onclose}>
  <div
    class="dialog"
    role="dialog"
    tabindex="-1"
    aria-modal="true"
    aria-label={t("history.title")}
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      if (e.key === "Escape") onclose();
      e.stopPropagation();
    }}
  >
    <h2>{t("history.title")}</h2>
    <p class="hint">{t("history.hint")}</p>

    <input
      class="search"
      bind:value={query}
      spellcheck="false"
      placeholder={t("history.search")}
    />

    {#if error}<p class="error">{error}</p>{/if}

    <div class="list">
      {#if loading}
        <p class="empty">{t("history.loading")}</p>
      {:else if shown.length === 0}
        <p class="empty">
          {entries.length === 0 ? t("history.none") : t("history.noMatch")}
        </p>
      {:else}
        {#each shown as entry (entry.sessionId)}
          <button
            class="row"
            class:busy={busy === entry.sessionId}
            disabled={!!busy && busy !== entry.sessionId}
            title={entry.cwd}
            onclick={() => pick(entry)}
          >
            <span class="what">
              {entry.summary ?? t("history.noPrompt")}
            </span>
            <span class="meta">
              <span class="where">{historyLabel(entry)}</span>
              <span class="when">{relativeTime(entry.updatedAt)}</span>
              {#if live.has(entry.sessionId)}
                <span class="tag live">{t("history.running")}</span>
              {:else if busy === entry.sessionId}
                <span class="tag">{t("history.resuming")}</span>
              {/if}
            </span>
          </button>
        {/each}
      {/if}
    </div>

    <div class="row-actions">
      <button onclick={onclose}>{t("history.close")}</button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 0.4);
    display: grid;
    place-items: center;
    z-index: 40;
  }

  .dialog {
    display: flex;
    flex-direction: column;
    width: min(620px, calc(100vw - 32px));
    max-height: min(640px, calc(100vh - 64px));
    padding: 18px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: var(--text);
    box-shadow: 0 18px 48px rgb(0 0 0 / 0.3);
  }

  h2 {
    margin: 0 0 4px;
    font-size: 14px;
  }

  .hint {
    margin: 0 0 12px;
    font-size: 11px;
    color: var(--text-dim);
  }

  .search {
    width: 100%;
    font: inherit;
    font-size: 12px;
    font-family: var(--font-mono);
    padding: 6px 8px;
    margin-bottom: 10px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
  }

  /* The list is the dialog: it takes whatever height is left and scrolls. */
  .list {
    flex: 1;
    min-height: 120px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
  }

  .empty {
    margin: 0;
    padding: 18px;
    font-size: 11px;
    color: var(--text-faint);
    text-align: center;
  }

  /* A row is the whole hit target: one click resumes what it names. */
  .row {
    display: block;
    width: 100%;
    text-align: left;
    font: inherit;
    padding: 8px 10px;
    border: 0;
    border-bottom: 1px solid var(--border);
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }

  .row:last-child {
    border-bottom: 0;
  }

  .row:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .row:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .row.busy {
    opacity: 1;
  }

  /* The prompt is the row's name, on one line: a wrapped paragraph per entry
     would make a list of ten unscannable. */
  .what {
    display: block;
    font-size: 12px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 3px;
    font-size: 10px;
    color: var(--text-dim);
  }

  .where {
    font-family: var(--font-mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .when {
    color: var(--text-faint);
  }

  .tag {
    flex: none;
    padding: 0 5px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    color: var(--text-dim);
  }

  .tag.live {
    border-color: var(--accent);
    color: var(--accent);
  }

  .row-actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 12px;
  }

  .row-actions button {
    font: inherit;
    font-size: 12px;
    padding: 6px 12px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }

  .row-actions button:hover {
    background: var(--bg-hover);
  }

  .error {
    margin: 0 0 10px;
    font-size: 11px;
    font-family: var(--font-mono);
    color: var(--state-permission);
    white-space: pre-wrap;
  }
</style>
