<script lang="ts">
  // Arming auto-continue on a session that is already running.
  //
  // The dialog at startup asks for this before there is anything to watch;
  // in practice the decision comes later, once a job turns out to be long.
  // This is that second chance: the same two settings — how many rounds, or
  // none at all — for a session already in the fleet.
  //
  // It says plainly what arming does to a live session, because the arming
  // types the protocol into it: that is a visible message in the session's
  // own transcript, and a surprise is worse than a sentence of warning.
  import { t } from "./i18n";
  import { clampRounds, prefs, ROUNDS_MAX } from "./prefs.svelte";

  interface Props {
    name: string;
    onarm: (rounds: number | null) => void;
    oncancel: () => void;
  }

  let { name, onarm, oncancel }: Props = $props();

  // The new-session dialog's settings are the starting point: a user who
  // supervises in threes supervises in threes here too.
  let rounds = $state(prefs.newSession.continueRounds);
  let unlimited = $state(prefs.newSession.continueUnlimited);

  let dialog: HTMLDivElement | undefined = $state();

  $effect(() => {
    dialog?.querySelector<HTMLInputElement>("input")?.focus();
  });

  function confirm() {
    onarm(unlimited ? null : clampRounds(rounds));
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") oncancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation" onclick={oncancel}>
  <div
    class="dialog"
    role="dialog"
    tabindex="-1"
    aria-modal="true"
    aria-label={t("arm.title", { name })}
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      if (e.key === "Escape") oncancel();
      if (e.key === "Enter") confirm();
      e.stopPropagation();
    }}
  >
    <h2>{t("arm.title", { name })}</h2>
    <p>{t("arm.body")}</p>
    <div class="pair">
      <label class="rounds">
        <span>{t("new.autoRounds")}</span>
        <input
          type="number"
          min="1"
          max={ROUNDS_MAX}
          disabled={unlimited}
          bind:value={rounds}
        />
      </label>
      <label class="check" title={t("new.autoUnlimitedHint")}>
        <input type="checkbox" bind:checked={unlimited} />
        <span>{t("new.autoUnlimited")}</span>
      </label>
    </div>
    <div class="row">
      <button class="cancel" onclick={oncancel}>{t("confirm.cancel")}</button>
      <button class="go" onclick={confirm}>{t("arm.confirm")}</button>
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
    width: min(420px, calc(100vw - 32px));
    padding: 18px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: var(--text);
    box-shadow: 0 18px 48px rgb(0 0 0 / 0.3);
  }

  h2 {
    margin: 0 0 8px;
    font-size: 14px;
  }

  p {
    margin: 0 0 16px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-dim);
  }

  .pair {
    display: flex;
    align-items: flex-end;
    gap: 12px;
    margin-bottom: 16px;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
  }

  .check {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    padding-bottom: 6px;
  }

  .rounds input {
    width: 72px;
    font: inherit;
    font-size: 12px;
    padding: 5px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
  }

  .row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  button {
    font: inherit;
    font-size: 12px;
    padding: 6px 12px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }

  button:hover {
    background: var(--bg-hover);
  }

  .go {
    border-color: var(--accent);
    color: var(--accent);
  }
</style>
