<script lang="ts">
  import { t } from "./i18n";
  import { skipConfirm, type ConfirmKey } from "./prefs.svelte";

  interface Props {
    title: string;
    body: string;
    /** Named so the button says what happens, not "OK". */
    confirmLabel: string;
    /** Which confirmation this is. Given one, the dialog offers to stop
     *  asking and remembers the answer itself, so no caller has to. Left out
     *  — for a question that must always be asked — the checkbox is not
     *  drawn. */
    remember?: ConfirmKey;
    onconfirm: () => void;
    oncancel: () => void;
  }

  let {
    title,
    body,
    confirmLabel,
    remember,
    onconfirm,
    oncancel,
  }: Props = $props();

  let dialog: HTMLDivElement | undefined = $state();
  let dontAsk = $state(false);

  /** The box is only honoured by going through with it: ticking "don't ask
   *  again" and then cancelling means "I did not want this one", not "never
   *  ask me before doing it". */
  function go() {
    if (remember && dontAsk) skipConfirm(remember);
    onconfirm();
  }

  // The destructive button is never the one focus lands on.
  $effect(() => {
    dialog?.querySelector<HTMLButtonElement>(".cancel")?.focus();
  });

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") oncancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation" onclick={oncancel}>
  <div
    class="dialog"
    role="alertdialog"
    tabindex="-1"
    aria-modal="true"
    aria-label={title}
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      // Handled here as well as on the window: focus inside the dialog means
      // the window listener never sees the key.
      if (e.key === "Escape") oncancel();
      e.stopPropagation();
    }}
  >
    <h2>{title}</h2>
    <p>{body}</p>
    {#if remember}
      <label class="again" title={t("confirm.againHint")}>
        <input
          type="checkbox"
          checked={dontAsk}
          onchange={(e) => (dontAsk = e.currentTarget.checked)}
        />
        <span>{t("confirm.again")}</span>
      </label>
    {/if}
    <div class="row">
      <button class="cancel" onclick={oncancel}>{t("confirm.cancel")}</button>
      <button class="danger" onclick={go}>{confirmLabel}</button>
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

  .again {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 14px;
    font-size: 12px;
    color: var(--text-dim);
    cursor: pointer;
  }

  .again input {
    margin: 0;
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

  .danger {
    border-color: var(--danger);
    color: var(--danger);
  }
</style>
