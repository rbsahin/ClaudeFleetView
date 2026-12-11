<script lang="ts">
  import {
    clearFeed,
    FEED_KINDS,
    fetchFeed,
    look,
    mark,
    rows,
    step,
    transition,
    type FeedEvent,
    type FeedKind,
  } from "./feed";
  import { t } from "./i18n";
  import {
    clearFeedKinds,
    prefs,
    setFeedWidth,
    toggleFeedKind,
  } from "./prefs.svelte";
  import { relativeTime, type Session } from "./types";

  interface Props {
    /** The live fleet, for naming the session a row belongs to and for
     *  knowing whether it is still there to be selected. */
    sessions: Session[];
    /** The table's selection, which the drawer both follows and sets. */
    selected: string | null;
    onselect: (sessionId: string) => void;
    onclose: () => void;
  }

  let { sessions, selected, onselect, onclose }: Props = $props();

  /** How often an open drawer asks for what it has not seen. Slower than the
   *  table's own refresh: a feed is read, not watched, and the events are
   *  already on disk by the time they could be shown. */
  const POLL_MS = 2000;

  /** How much is held. The host's own ring is larger; this is one drawer's
   *  worth of scrolling, and an older event is still in `feed.jsonl`. */
  const HELD = 500;

  let events = $state<FeedEvent[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  /** Only this session's events, when the user asked for that. Kept apart
   *  from the table's selection: clicking a row to see it in the table is not
   *  the same as narrowing the feed to it. */
  let onlyId = $state<string | null>(null);

  const names = $derived(new Map(sessions.map((s) => [s.sessionId, s.name])));
  const live = $derived(new Set(sessions.map((s) => s.sessionId)));
  const shown = $derived(
    rows(events, { kinds: prefs.feed.kinds, sessionId: onlyId })
  );
  const onlyName = $derived(onlyId ? (names.get(onlyId) ?? onlyId.slice(0, 8)) : null);

  /** Re-read from scratch when the session filter changes — the host can
   *  answer that query itself, and asking it is cheaper than holding every
   *  session's events to filter one out of them. */
  $effect(() => {
    const id = onlyId;
    let live = true;
    loading = true;
    fetchFeed({ sessionId: id, limit: HELD })
      .then((list) => {
        if (!live) return;
        events = list;
        error = null;
      })
      .catch((e) => live && (error = String(e)))
      .finally(() => live && (loading = false));
    return () => {
      live = false;
    };
  });

  /** The poll. `since` is the newest stamp held, so only what has happened
   *  since the last tick crosses the bridge. */
  $effect(() => {
    const timer = setInterval(() => {
      const since = events.length ? events[0].at : null;
      fetchFeed({ since, sessionId: onlyId, limit: HELD })
        .then((fresh) => {
          if (!fresh.length) return;
          events = [...fresh, ...events].slice(0, HELD);
        })
        .catch(() => {
          /* a dropped poll is corrected by the next one */
        });
    }, POLL_MS);
    return () => clearInterval(timer);
  });

  async function clear() {
    try {
      await clearFeed();
      events = [];
    } catch (e) {
      error = String(e);
    }
  }

  /** What one row says. The host stores the event; the wording is the
   *  panel's, so every string stays in `i18n.ts`. */
  function line(event: FeedEvent): string {
    switch (event.kind) {
      case "doing":
        return t("feed.doing", { what: step(event) ?? "" });
      case "stateChanged": {
        const move = transition(event);
        return move
          ? t("feed.stateChanged", {
              from: t(`state.${move.from}`),
              to: t(`state.${move.to}`),
            })
          : t("feed.unknown");
      }
      case "contextCrossed": {
        const pct = mark(event);
        return pct === null ? t("feed.unknown") : t("feed.contextCrossed", { pct });
      }
      case "started":
        return t("feed.started");
      case "finished":
        return t("feed.finished");
      case "vanished":
        return t("feed.vanished");
      case "slept":
        return t("feed.slept");
      case "woke":
        return t("feed.woke");
      case "gitChanged":
        return t("feed.gitChanged");
      default:
        return t("feed.unknown");
    }
  }

  /** Clicking a row selects its session in the table — unless the session has
   *  ended, in which case there is no row to select and the click does
   *  nothing rather than clearing the selection. */
  function pick(event: FeedEvent) {
    if (live.has(event.sessionId)) onselect(event.sessionId);
  }

  /** The drawer's own grip, dragged from its leading edge. Pointer capture,
   *  like the table's column grips: the pointer leaves the 6px strip at once
   *  and the drag has to follow it. */
  function gripDown(e: PointerEvent) {
    e.preventDefault();
    const grip = e.currentTarget as HTMLElement;
    const startX = e.clientX;
    const startWidth = prefs.feed.width;
    grip.setPointerCapture(e.pointerId);
    // Dragging left widens: the drawer is anchored to the right edge.
    const move = (ev: PointerEvent) => setFeedWidth(startWidth + (startX - ev.clientX));
    const stop = () => {
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", stop);
      grip.removeEventListener("pointercancel", stop);
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", stop);
    grip.addEventListener("pointercancel", stop);
  }

  function gripKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 40 : 10;
    if (e.key === "ArrowLeft") setFeedWidth(prefs.feed.width + step);
    else if (e.key === "ArrowRight") setFeedWidth(prefs.feed.width - step);
    else return;
    e.preventDefault();
  }
</script>

<aside class="feed" style="width: {prefs.feed.width}px">
  <!-- A button, like the table's column grips: it is something to press and
       drag, and the arrow keys do the same job without a pointer. -->
  <button
    class="grip"
    aria-label={t("feed.width")}
    title={t("feed.width")}
    onpointerdown={gripDown}
    onkeydown={gripKey}
  ></button>

  <header>
    <strong>{t("feed.title")}</strong>
    <span class="spacer"></span>
    <button class="link" title={t("feed.clearHint")} onclick={clear}>
      {t("feed.clear")}
    </button>
    <button class="link" onclick={onclose}>{t("feed.close")}</button>
  </header>

  <div class="filters">
    <button
      class="chip"
      class:on={!prefs.feed.kinds.length}
      title={t("feed.allHint")}
      onclick={clearFeedKinds}>{t("feed.all")}</button
    >
    {#each FEED_KINDS as kind (kind)}
      <button
        class="chip"
        class:on={prefs.feed.kinds.includes(kind)}
        onclick={() => toggleFeedKind(kind as FeedKind)}
      >
        <span class="glyph {look(kind).tone}">{look(kind).glyph}</span>
        {t(`feed.k.${kind}`)}
      </button>
    {/each}
  </div>

  {#if onlyId}
    <div class="scope">
      <span>{t("feed.onlyOne", { name: onlyName ?? "" })}</span>
      <button class="link" onclick={() => (onlyId = null)}>
        {t("feed.allSessions")}
      </button>
    </div>
  {/if}

  <div class="list">
    {#if error}
      <p class="empty">{error}</p>
    {:else if loading && !events.length}
      <p class="empty">{t("history.loading")}</p>
    {:else if !events.length}
      <p class="empty">
        {t("feed.empty")}
        <span class="hint">{t("feed.emptyHint")}</span>
      </p>
    {:else if !shown.length}
      <p class="empty">{t("feed.noMatch")}</p>
    {:else}
      <!-- The index is part of the key: two events can share a session, a
           millisecond and a kind, and a duplicate key is a crash. -->
      {#each shown as row, i (`${row.event.sessionId}-${row.event.at}-${row.event.kind}-${i}`)}
        <div class="row" class:selected={selected === row.event.sessionId}>
          <span class="glyph {look(row.event.kind).tone}"
            >{look(row.event.kind).glyph}</span
          >
          <div class="what">
            <div class="top">
              <button class="who" onclick={() => pick(row.event)}>
                {names.get(row.event.sessionId) ?? row.event.name}
              </button>
              <span class="when">{relativeTime(row.event.at)}</span>
            </div>
            <div class="said">
              {line(row.event)}
              {#if row.folded}
                <span class="folded">{t("feed.folded", { n: row.folded })}</span>
              {/if}
            </div>
            {#if !live.has(row.event.sessionId)}
              <div class="gone">{t("feed.gone")}</div>
            {:else if onlyId !== row.event.sessionId}
              <button
                class="link only"
                onclick={() => (onlyId = row.event.sessionId)}
              >
                {t("feed.onlyOne", {
                  name: names.get(row.event.sessionId) ?? row.event.name,
                })}
              </button>
            {/if}
          </div>
        </div>
      {/each}
    {/if}
  </div>
</aside>

<style>
  /* Fixed rather than part of the shell's flow: the table keeps its own
     scrolling and its own column widths, and the drawer is given room by a
     margin on the shell instead of by squeezing the layout. */
  .feed {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border-left: 1px solid var(--border);
    z-index: 5;
  }

  .grip {
    font: inherit;
    border: none;
    padding: 0;
    position: absolute;
    top: 0;
    bottom: 0;
    left: -3px;
    width: 7px;
    cursor: col-resize;
    background: transparent;
  }
  .grip:hover,
  .grip:focus-visible {
    background: var(--accent);
    opacity: 0.35;
    outline: none;
  }

  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .spacer {
    flex: 1;
  }

  .link {
    font: inherit;
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    padding: 2px 4px;
    border-radius: 4px;
  }
  .link:hover {
    color: var(--text);
    background: var(--bg-hover);
  }

  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .chip {
    font: inherit;
    font-size: 11px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .chip:hover {
    background: var(--bg-hover);
  }
  .chip.on {
    border-color: var(--accent);
    color: var(--text);
  }

  .scope {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    font-size: 11px;
    color: var(--text-dim);
    border-bottom: 1px solid var(--border);
    flex: none;
  }

  .list {
    flex: 1;
    overflow-y: auto;
    padding: 4px 0;
  }

  .row {
    display: flex;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .row.selected {
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .glyph {
    width: 14px;
    text-align: center;
    flex: none;
    font-family: var(--font-mono);
  }
  /* Tones, not colours, in the markup: see `look` in feed.ts. */
  .glyph.news {
    color: var(--accent);
  }
  .glyph.good {
    color: var(--state-working);
  }
  .glyph.warn {
    color: var(--state-needs-you);
  }
  .glyph.bad {
    color: var(--state-permission);
  }
  .glyph.quiet {
    color: var(--text-faint);
  }

  .what {
    flex: 1;
    min-width: 0;
  }
  .top {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .who {
    font: inherit;
    font-weight: 600;
    background: none;
    border: none;
    padding: 0;
    color: var(--text);
    cursor: pointer;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who:hover {
    color: var(--accent);
  }
  .when {
    margin-left: auto;
    flex: none;
    font-size: 11px;
    color: var(--text-faint);
  }
  .said {
    color: var(--text-dim);
    overflow-wrap: anywhere;
  }
  .folded {
    font-size: 11px;
    color: var(--text-faint);
  }
  .gone {
    font-size: 11px;
    color: var(--text-faint);
  }
  /* The per-session filter is a row's second action, so it stays out of the
     way until the row is under the pointer. */
  .only {
    font-size: 11px;
    padding: 0;
    opacity: 0;
  }
  .row:hover .only,
  .only:focus-visible {
    opacity: 1;
  }

  .empty {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 16px 12px;
    color: var(--text-dim);
  }
  .hint {
    font-size: 11px;
    color: var(--text-faint);
  }
</style>
