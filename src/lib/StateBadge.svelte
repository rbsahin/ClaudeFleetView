<script lang="ts">
  import { t } from "./i18n";
  import type { SessionState } from "./types";

  let { state, raw }: { state: SessionState; raw: string | null } = $props();

  // An unrecognised status is surfaced verbatim rather than flattened into
  // "Unknown" — the registry's vocabulary may grow.
  const label = $derived(
    state === "unknown" && raw ? raw : t(`state.${state}`)
  );
</script>

<span class="badge" data-state={state} title={raw ?? ""}>
  <span class="dot"></span>{label}
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex: none;
  }
  [data-state="working"] { color: var(--state-working); }
  [data-state="working"] .dot {
    background: var(--state-working);
    animation: pulse 1.8s ease-in-out infinite;
  }
  [data-state="idle"] { color: var(--state-idle); }
  [data-state="idle"] .dot { background: var(--state-idle); }
  [data-state="needs_you"] { color: var(--state-needs-you); }
  [data-state="needs_you"] .dot { background: var(--state-needs-you); }
  [data-state="permission"] { color: var(--state-permission); }
  [data-state="permission"] .dot { background: var(--state-permission); }
  /* Hollow, like "unknown": nothing is running behind it. The dot is filled
     only for a state with a process doing something. */
  [data-state="asleep"] { color: var(--state-asleep); }
  [data-state="asleep"] .dot {
    background: transparent;
    border: 1.5px solid var(--state-asleep);
  }
  [data-state="unknown"] { color: var(--state-unknown); }
  [data-state="unknown"] .dot {
    background: transparent;
    border: 1.5px solid var(--state-unknown);
  }

  @keyframes pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.35; }
  }
</style>
