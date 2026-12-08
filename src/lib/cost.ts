// Putting a price on what a session has already spent.
//
// Nothing here calls a model: the token counts come from the transcripts the
// sessions write anyway, and the rates below are a table. A model the table
// does not know is reported as unpriced rather than guessed at, so a number
// shown is a number that was actually derived from published rates.
//
// Rates are US dollars per million tokens, as published for the first-party
// Claude API (Anthropic rates, last checked 2026-06). Bedrock and Vertex are
// billed by the partner and are not these numbers.

import type { ModelUsage, Usage } from "./types";

interface Rate {
  /** Prompt tokens that were neither read from nor written to the cache. */
  input: number;
  output: number;
  /** Multiple of the input rate a cache read costs. 0.1 nearly everywhere. */
  cacheRead?: number;
}

/** Longest matching prefix wins, so `claude-opus-4-8` is not priced as
 *  `claude-opus-4`. `#fast` keys are looked up first and fall back to the
 *  standard rate for a model whose fast-mode price is not published. */
const RATES: Record<string, Rate> = {
  "claude-fable-5-1": { input: 10, output: 50, cacheRead: 0.025 },
  "claude-mythos-5-1": { input: 10, output: 50 },
  "claude-fable-5": { input: 10, output: 50 },
  "claude-opus-5": { input: 5, output: 25 },
  "claude-opus-5#fast": { input: 10, output: 50 },
  "claude-opus-4-8": { input: 5, output: 25 },
  "claude-opus-4-7": { input: 5, output: 25 },
  "claude-opus-4-6": { input: 5, output: 25 },
  "claude-sonnet-5": { input: 2, output: 10 },
  "claude-sonnet-4-6": { input: 3, output: 15 },
  "claude-haiku-4-5": { input: 1, output: 5 },
};

/** A cache read costs a tenth of the input rate; writes cost more than input,
 *  and more again for the hour-long entries Claude Code asks for. */
const CACHE_READ = 0.1;
const WRITE_5M = 1.25;
const WRITE_1H = 2;

/** `claude-haiku-4-5-20251001` and `claude-sonnet-5[1m]` are both the rate
 *  their family is published at: the date suffix and the long-context marker
 *  are not separate price points in the table above. */
function rateFor(key: string): Rate | null {
  const clean = key.replace(/\[1m\]/g, "").trim();
  let best: Rate | null = null;
  let bestLen = 0;
  for (const [model, rate] of Object.entries(RATES)) {
    if (clean.startsWith(model) && model.length > bestLen) {
      best = rate;
      bestLen = model.length;
    }
  }
  // A fast-mode key with no fast rate of its own is priced as standard; the
  // result is a floor, and `unpriced` is not the right word for it.
  if (!best && clean.includes("#fast")) return rateFor(clean.replace("#fast", ""));
  return best;
}

function dollars(usage: ModelUsage, rate: Rate): number {
  const perMillion =
    usage.input * rate.input +
    usage.output * rate.output +
    usage.cacheRead * rate.input * (rate.cacheRead ?? CACHE_READ) +
    usage.cacheWrite5m * rate.input * WRITE_5M +
    usage.cacheWrite1h * rate.input * WRITE_1H;
  return perMillion / 1_000_000;
}

export interface Estimate {
  usd: number;
  /** Models the table has no rate for, so their tokens are not in `usd`. */
  unpriced: string[];
  /** The underlying token counts start mid-transcript. */
  partial: boolean;
}

export function estimate(usage: Usage | null): Estimate | null {
  if (!usage) return null;
  let usd = 0;
  const unpriced: string[] = [];
  for (const [key, totals] of Object.entries(usage.byModel)) {
    const rate = rateFor(key);
    if (!rate) {
      unpriced.push(key);
      continue;
    }
    usd += dollars(totals, rate);
  }
  return { usd, unpriced, partial: usage.partial };
}

/** `$1.84`, `$12.40`, `<$0.01` — cents matter at this scale, fractions of one
 *  do not. */
export function formatUsd(usd: number): string {
  if (usd > 0 && usd < 0.01) return "<$0.01";
  if (usd >= 100) return `$${Math.round(usd)}`;
  return `$${usd.toFixed(2)}`;
}
