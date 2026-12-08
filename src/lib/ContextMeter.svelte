<script lang="ts">
  import { formatTokens, type Context } from "./types";

  let {
    context,
    limit,
    pinned = false,
  }: {
    context: Context | null;
    /** The window to measure against: the inferred one unless the user pinned
     *  a size for this model. */
    limit: number;
    pinned?: boolean;
  } = $props();

  const pct = $derived(
    context && limit > 0 ? Math.min(100, (context.tokens / limit) * 100) : 0
  );

  // Three bands rather than a gradient: the number is the value, the bar is
  // only there to say how close the window is to full.
  const band = $derived(pct >= 90 ? "high" : pct >= 70 ? "mid" : "low");

  const title = $derived(
    context
      ? `${context.tokens.toLocaleString()} of ${pinned ? "" : "~"}${limit.toLocaleString()} tokens ` +
        `(window ${pinned ? "pinned" : "inferred"})\n` +
        `cache read ${context.cacheRead.toLocaleString()} · ` +
        `cache write ${context.cacheCreate.toLocaleString()} · ` +
        `new ${context.input.toLocaleString()}`
      : "No transcript read yet"
  );
</script>

{#if context && context.tokens > 0}
  <span class="meter" {title}>
    <span class="value">{formatTokens(context.tokens)}</span>
    <span class="track"
      ><span class="fill" data-band={band} style="width: {pct}%"></span></span
    >
  </span>
{:else}
  <span class="empty">&mdash;</span>
{/if}

<style>
  .meter {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    justify-content: flex-end;
    width: 100%;
  }
  .value {
    font-family: var(--font-mono);
    font-size: 12px;
    color: var(--text);
    min-width: 34px;
    text-align: right;
  }
  .track {
    width: 44px;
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

  .empty {
    color: var(--text-faint);
  }
</style>
