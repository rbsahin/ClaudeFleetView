<script lang="ts">
  /**
   * A fixed-scale sparkline: the vertical axis is always 0–100 %, never fitted
   * to the data. A flat line at 3 % must look flat, not busy.
   */
  let {
    values = [],
    capacity = 30,
    width = 72,
    height = 18,
    label = "",
  }: {
    values: number[];
    /** Samples the window holds, so a half-filled history draws half-width. */
    capacity?: number;
    width?: number;
    height?: number;
    label?: string;
  } = $props();

  const INSET = 1;

  const points = $derived.by(() => {
    if (values.length === 0) return "";
    const span = Math.max(1, capacity - 1);
    const usable = height - INSET * 2;
    return values
      .map((v, i) => {
        const x = (i / span) * width;
        const y = INSET + (1 - Math.min(100, Math.max(0, v)) / 100) * usable;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  });

  /** The same polyline closed along the baseline, for the wash underneath. */
  const area = $derived.by(() => {
    if (!points) return "";
    const first = points.split(" ")[0].split(",")[0];
    const last = points.split(" ").slice(-1)[0].split(",")[0];
    return `${first},${height} ${points} ${last},${height}`;
  });
</script>

<svg
  class="spark"
  viewBox="0 0 {width} {height}"
  width={width}
  height={height}
  role="img"
  aria-label={label}
  preserveAspectRatio="none"
>
  <line class="base" x1="0" y1={height - 0.5} x2={width} y2={height - 0.5} />
  {#if points}
    <polygon class="area" points={area} />
    <polyline class="line" {points} />
  {/if}
</svg>

<style>
  .spark {
    display: block;
    overflow: visible;
  }
  .base {
    stroke: var(--border);
    stroke-width: 1;
  }
  .area {
    fill: var(--accent);
    opacity: 0.12;
  }
  .line {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.25;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }
</style>
