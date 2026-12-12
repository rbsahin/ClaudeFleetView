<script lang="ts">
  import {
    FEED_GLYPH,
    FEED_KINDS,
    matches,
    rowText,
    tone,
    type FeedKind,
  } from "./feed";
  import { clearFeed, feed } from "./feed.svelte";
  import { t } from "./i18n";
  import {
    clampFeedWidth,
    FEED_WIDTH_DEFAULT,
    FEED_WIDTH_MIN,
    prefs,
    persist,
  } from "./prefs.svelte";
  import { relativeTime, type Session } from "./types";

  interface Props {
    /** The fleet as the table has it, for the session picker's labels. A feed
     *  line names its own session, so a row whose session is gone still reads;
     *  the picker only offers the ones still there. */
    sessions: Session[];
    /** Ticks once a second in the panel, so the relative times move. */
    now: number;
    onpick: (sessionId: string) => void;
    onclose: () => void;
  }

  let { sessions, now, onpick, onclose }: Props = $props();

  /** Narrowed to one session, by id. Not a preference: it is a thing you do
   *  while reading, not how you like the panel. */
  let only = $state<string | null>(null);

  // Newest first: the question the feed answers is "what just happened".
  const shown = $derived(
    feed.rows
      .filter((row) => matches(row, { types: prefs.feed.types, sessionId: only }))
      .reverse()
  );

  const names = $derived(
    new Map(sessions.map((s) => [s.sessionId, s.name] as const))
  );

  function toggleKind(kind: FeedKind) {
    const types = prefs.feed.types;
    prefs.feed.types = types.includes(kind)
      ? types.filter((k) => k !== kind)
      : [...types, kind];
    persist();
  }

  /** Dragging the left edge. The width is a preference, so it is written once
   *  the grip is let go rather than on every mouse move. */
  function grip(e: PointerEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = prefs.feed.width;
    const move = (m: PointerEvent) => {
      prefs.feed.width = clampFeedWidth(startWidth + (startX - m.clientX));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      persist();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
</script>

<aside class="feed" style:width={`${prefs.feed.width}px`} aria-label={t("feed.title")}>
  <!-- The grip is a separator rather than a button: it moves the edge, it does
       not do anything. -->
  <div
    class="grip"
    role="separator"
    aria-label={t("feed.width")}
    aria-orientation="vertical"
    aria-valuenow={prefs.feed.width}
    aria-valuemin={FEED_WIDTH_MIN}
    onpointerdown={grip}
    ondblclick={() => {
      prefs.feed.width = FEED_WIDTH_DEFAULT;
      persist();
    }}
  ></div>

  <header>
    <strong>{t("feed.title")}</strong>
    <span class="spacer"></span>
    <button class="plain" onclick={clearFeed}>{t("feed.clear")}</button>
    <button class="plain" aria-label={t("feed.close")} onclick={onclose}>×</button>
  </header>

  <p class="hint">{t("feed.hint")}</p>

  <div class="filters">
    {#each FEED_KINDS as kind (kind)}
      <button
        class="chip"
        class:on={prefs.feed.types.includes(kind)}
        aria-pressed={prefs.feed.types.includes(kind)}
        onclick={() => toggleKind(kind)}>{t(`feed.kind.${kind}`)}</button
      >
    {/each}
  </div>

  <select
    class="who"
    value={only ?? ""}
    onchange={(e) => (only = e.currentTarget.value || null)}
  >
    <option value="">{t("feed.allSessions")}</option>
    {#each sessions as s (s.sessionId)}
      <option value={s.sessionId}>{s.name}</option>
    {/each}
  </select>

  <div class="list">
    {#if feed.rows.length === 0}
      <p class="empty">{t("feed.empty")}</p>
    {:else if shown.length === 0}
      <p class="empty">{t("feed.noMatch")}</p>
    {:else}
      {#each shown as row (row.id)}
        <button
          class="row"
          class:gone={!names.has(row.event.sessionId)}
          onclick={() => onpick(row.event.sessionId)}
        >
          <span class={`glyph ${tone(row.event)}`}>{FEED_GLYPH[row.event.kind]}</span>
          <span class="body">
            <span class="what">{rowText(row)}</span>
            <span class="meta">
              <span class="who-name"
                >{names.get(row.event.sessionId) ?? row.event.name}</span
              >
              <!-- The tick is passed in rather than read from the clock, so
                   the line re-renders with it. -->
              <span class="when">{relativeTime(row.event.at, now)}</span>
            </span>
          </span>
        </button>
      {/each}
    {/if}
  </div>

  {#if feed.dropped > 0}
    <p class="dropped">{t("feed.dropped", { n: feed.dropped })}</p>
  {/if}
</aside>

<style>
  .feed {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: none;
    min-height: 0;
    padding: 10px 12px 8px;
    border-left: 1px solid var(--border);
    background: var(--bg-raised);
    color: var(--text);
  }

  /* Sits on the border itself, a few pixels wide, so the edge is grabbable
     without taking any room from the list. */
  .grip {
    position: absolute;
    top: 0;
    bottom: 0;
    left: -3px;
    width: 6px;
    cursor: col-resize;
  }

  .grip:hover {
    background: var(--accent);
    opacity: 0.35;
  }

  header {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }

  .spacer {
    flex: 1;
  }

  .plain {
    font: inherit;
    font-size: 11px;
    padding: 2px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
  }

  .plain:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .hint {
    margin: 4px 0 8px;
    font-size: 10px;
    color: var(--text-faint);
  }

  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-bottom: 6px;
  }

  .chip {
    font: inherit;
    font-size: 10px;
    padding: 1px 6px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
  }

  .chip.on {
    border-color: var(--accent);
    color: var(--accent);
  }

  .who {
    font: inherit;
    font-size: 11px;
    width: 100%;
    margin-bottom: 8px;
    padding: 3px 4px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
  }

  /* The list is the drawer: it takes what is left and scrolls. */
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    border-top: 1px solid var(--border);
  }

  .empty {
    margin: 0;
    padding: 24px 8px;
    font-size: 11px;
    color: var(--text-faint);
    text-align: center;
  }

  .row {
    display: flex;
    gap: 7px;
    width: 100%;
    text-align: left;
    font: inherit;
    padding: 5px 2px;
    border: 0;
    border-bottom: 1px solid var(--border);
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }

  .row:hover {
    background: var(--bg-hover);
  }

  /* A line whose session has since gone still says what happened; it just
     cannot be clicked anywhere useful. */
  .row.gone {
    opacity: 0.6;
  }

  .glyph {
    flex: none;
    width: 12px;
    font-family: var(--font-mono);
    font-size: 11px;
    text-align: center;
    color: var(--text-faint);
  }

  .glyph.good {
    color: var(--state-working);
  }

  .glyph.warn {
    color: var(--state-needs-you);
  }

  .glyph.alert {
    color: var(--state-permission);
  }

  .glyph.plain {
    color: var(--text-dim);
  }

  .body {
    min-width: 0;
    flex: 1;
  }

  .what {
    display: block;
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta {
    display: flex;
    gap: 6px;
    font-size: 10px;
    color: var(--text-faint);
  }

  .who-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .when {
    flex: none;
  }

  .dropped {
    margin: 6px 0 0;
    font-size: 10px;
    color: var(--text-faint);
  }
</style>
