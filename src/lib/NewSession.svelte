<script lang="ts">
  import { t } from "./i18n";
  import { untrack } from "svelte";
  import { startSession, type SpawnResult } from "./manage";
  import {
    addSavedDir,
    removeSavedDir,
    clampRounds,
    persist,
    prefs,
    ROUNDS_MAX,
  } from "./prefs.svelte";
  import { BULK_MAX, clampCount, expandNames } from "./bulk";
  import { EFFORT_CHOICES, MODEL_CHOICES } from "./choices";
  import { pickDirectory } from "./pick";
  import { withProtocol } from "./protocol";

  interface Props {
    /** Directories already in the fleet, offered as a starting point. */
    recentDirs: string[];
    /** The session id is not known yet, so an auto-continue request travels
     *  with the result: the panel arms the row once it appears. The directory
     *  travels with it too — the panel attaches to the new session before any
     *  scan has seen it, and that is the one thing the result does not say. */
    onstarted: (
      result: SpawnResult,
      auto: { prompt: string; rounds: number | null } | null,
      cwd: string
    ) => void;
    onclose: () => void;
  }

  let { recentDirs, onstarted, onclose }: Props = $props();

  // A starting point only: the field is the user's from the first keystroke.
  // A saved directory wins over the fleet's: it was put there deliberately.
  let cwd = $state(
    untrack(() => prefs.savedDirs[0] ?? recentDirs[0] ?? "")
  );
  let prompt = $state("");
  // The stored defaults are a starting point, like the directory above: the
  // fields are the user's from the first change.
  let model = $state(untrack(() => prefs.newSession.model));
  let effort = $state(untrack(() => prefs.newSession.effort));
  let name = $state("");
  let remoteControl = $state(untrack(() => prefs.newSession.remoteControl));
  let autoContinue = $state(untrack(() => prefs.newSession.autoContinue));
  let continueRounds = $state(untrack(() => prefs.newSession.continueRounds));
  let continueUnlimited = $state(
    untrack(() => prefs.newSession.continueUnlimited)
  );
  let remoteName = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);

  /** One session with a task, or a directory filled with idle ones. The two
   *  share the directory and the model; nothing else carries over, because a
   *  bulk start has no prompt to supervise. */
  let mode = $state<"single" | "bulk">("single");
  let bulkCount = $state(untrack(() => prefs.newSession.bulkCount));
  let bulkName = $state(untrack(() => prefs.newSession.bulkName));
  /** How far a bulk start has got, so the button can say so. */
  let bulkAt = $state(0);
  /** The names that did not start, with the reason each gave. A session that
   *  failed does not stop the ones behind it: the rest are still wanted. */
  let bulkErrors = $state<{ name: string; error: string }[]>([]);

  const bulkNames = $derived(expandNames(bulkName, bulkCount));

  /** Saved first, then whatever the fleet is running in that is not saved. */
  const options = $derived([
    ...prefs.savedDirs,
    ...recentDirs.filter((d) => !prefs.savedDirs.includes(d)),
  ]);
  const isSaved = $derived(prefs.savedDirs.includes(cwd.trim()));

  // The list is a picker, not a filter: it only narrows once the user has
  // actually typed into the field. Opened from the caret it always shows
  // everything, however full the field already is.
  let dirOpen = $state(false);
  let dirTyped = $state(false);
  const dirOptions = $derived.by(() => {
    const q = cwd.trim().toLowerCase();
    if (!dirTyped || !q) return options;
    return options.filter((d) => d.toLowerCase().includes(q));
  });

  async function startBulk() {
    if (!cwd.trim()) {
      error = "A working directory is required.";
      return;
    }
    busy = true;
    error = null;
    bulkAt = 0;
    bulkErrors = [];
    const names = bulkNames;
    let first: SpawnResult | null = null;
    for (const [i, sessionName] of names.entries()) {
      bulkAt = i + 1;
      try {
        const result = await startSession({
          cwd: cwd.trim(),
          // No task and no protocol: a bulk session starts idle on purpose.
          prompt: null,
          model: model || null,
          effort: effort || null,
          name: sessionName,
          remoteControl: false,
          remoteName: null,
        });
        first ??= result;
      } catch (e) {
        bulkErrors = [...bulkErrors, { name: sessionName, error: String(e) }];
      }
    }
    prefs.newSession = {
      ...prefs.newSession,
      model,
      effort,
      bulkCount: clampCount(bulkCount),
      bulkName,
    };
    persist();
    busy = false;
    bulkAt = 0;
    // The panel follows the first session that actually started; if none did,
    // the dialog stays open with the reasons still on it.
    if (first) onstarted(first, null, cwd.trim());
  }

  async function start() {
    if (mode === "bulk") return startBulk();
    if (!cwd.trim()) {
      error = "A working directory is required.";
      return;
    }
    busy = true;
    error = null;
    try {
      const result = await startSession({
        cwd: cwd.trim(),
        // A supervised session is started with the protocol attached to the
        // task: everything the loop does afterwards depends on it.
        prompt: (autoContinue ? withProtocol(prompt) : prompt.trim()) || null,
        model: model || null,
        effort: effort || null,
        name: name.trim() || null,
        remoteControl,
        remoteName: remoteName.trim() || null,
      });
      // What was actually started becomes the next dialog's starting point.
      prefs.newSession = {
        ...prefs.newSession,
        model,
        effort,
        remoteControl,
        autoContinue,
        continuePrompt: "",
        continueRounds: clampRounds(continueRounds),
        continueUnlimited,
      };
      persist();
      onstarted(
        result,
        autoContinue
          ? {
              prompt: "",
              rounds: continueUnlimited ? null : clampRounds(continueRounds),
            }
          : null,
        cwd.trim()
      );
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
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
    aria-label="Start a background session"
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      // Handled here as well as on the window: focus inside the dialog means
      // the window listener never sees the key.
      if (e.key === "Escape") onclose();
      e.stopPropagation();
    }}
  >
    <h2>{t("new.title")}</h2>
    <div class="tabs" role="tablist">
      <button
        type="button"
        role="tab"
        class:on={mode === "single"}
        aria-selected={mode === "single"}
        onclick={() => (mode = "single")}>{t("new.tabSingle")}</button
      >
      <button
        type="button"
        role="tab"
        class:on={mode === "bulk"}
        aria-selected={mode === "bulk"}
        onclick={() => (mode = "bulk")}>{t("new.tabBulk")}</button
      >
    </div>
    <p class="hint">{mode === "bulk" ? t("new.bulkHint") : t("new.hint")}</p>

    <label>
      <span>{t("new.cwd")}</span>
      <span class="cwd">
        <span class="combo">
          <input
            bind:value={cwd}
            spellcheck="false"
            autocomplete="off"
            onfocus={() => (dirOpen = true)}
            oninput={() => {
              dirTyped = true;
              dirOpen = true;
            }}
            onblur={() => (dirOpen = false)}
            onkeydown={(e) => {
              // Escape closes the list before it reaches the dialog.
              if (e.key === "Escape" && dirOpen) {
                e.stopPropagation();
                dirOpen = false;
              }
            }}
          />
          <button
            class="caret"
            type="button"
            tabindex="-1"
            aria-label={t("new.cwd")}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => {
              dirTyped = false;
              dirOpen = !dirOpen;
            }}>&#9662;</button
          >
          {#if dirOpen && dirOptions.length}
            <ul class="menu">
              {#each dirOptions as dir (dir)}
                <li>
                  <button
                    type="button"
                    class:saved={prefs.savedDirs.includes(dir)}
                    onmousedown={(e) => e.preventDefault()}
                    onclick={() => {
                      cwd = dir;
                      dirTyped = false;
                      dirOpen = false;
                    }}>{dir}</button
                  >
                </li>
              {/each}
            </ul>
          {/if}
        </span>
        <button
          class="browse"
          title={t("new.browseHint")}
          onclick={async () => {
            const picked = await pickDirectory(cwd);
            if (picked) cwd = picked;
          }}>{t("new.browse")}</button
        >
        <button
          class="star"
          class:on={isSaved}
          title={isSaved ? t("new.unsave") : t("new.save")}
          disabled={!cwd.trim()}
          onclick={() =>
            isSaved ? removeSavedDir(cwd.trim()) : addSavedDir(cwd)}
          >{isSaved ? "★" : "☆"}</button
        >
      </span>
    </label>
    {#if mode === "single"}
      <label>
        <span>{t("new.prompt")} <em>{t("new.optional")}</em></span>
        <textarea bind:value={prompt} rows="3" placeholder={t("new.promptPlaceholder")}
        ></textarea>
      </label>
    {:else}
      <div class="pair">
        <label class="count">
          <span>{t("new.bulkCount")}</span>
          <input type="number" min="1" max={BULK_MAX} bind:value={bulkCount} />
        </label>
        <label class="pattern" title={t("new.bulkNameHint")}>
          <span>{t("new.bulkName")}</span>
          <input
            bind:value={bulkName}
            spellcheck="false"
            autocomplete="off"
            placeholder={t("new.bulkNamePlaceholder")}
          />
        </label>
      </div>
      <p class="hint preview">
        {t("new.bulkPreview", {
          first: bulkNames[0],
          last: bulkNames[bulkNames.length - 1],
        })}
      </p>
    {/if}

    <div class="pair">
      <label>
        <span>{t("new.model")}</span>
        <select bind:value={model}>
          <option value="">{t("new.default")}</option>
          {#each MODEL_CHOICES as choice (choice.value)}
            <option value={choice.value}>{choice.label}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>{t("new.effort")}</span>
        <select bind:value={effort}>
          <option value="">{t("new.default")}</option>
          {#each EFFORT_CHOICES as choice (choice.value)}
            <option value={choice.value}>{choice.label}</option>
          {/each}
        </select>
      </label>
    </div>

    {#if mode === "single"}
      <label>
        <span>{t("new.name")} <em>{t("new.optional")}</em></span>
        <input bind:value={name} spellcheck="false" placeholder={t("new.namePlaceholder")} />
      </label>

    <label class="check" title={t("new.autoHint")}>
      <input type="checkbox" bind:checked={autoContinue} />
      <span>{t("new.auto")}</span>
    </label>
    {#if autoContinue}
      {#if !prompt.trim()}
        <p class="warn">{t("new.autoNeedsTask")}</p>
      {/if}
      <div class="pair auto">
        <label class="rounds">
          <span>{t("new.autoRounds")}</span>
          <input
            type="number"
            min="1"
            max={ROUNDS_MAX}
            disabled={continueUnlimited}
            bind:value={continueRounds}
          />
        </label>
        <label class="check limit" title={t("new.autoUnlimitedHint")}>
          <input type="checkbox" bind:checked={continueUnlimited} />
          <span>{t("new.autoUnlimited")}</span>
        </label>
      </div>
    {/if}

    <label class="check" title={t("new.remoteHint")}>
      <input type="checkbox" bind:checked={remoteControl} />
      <span>{t("new.remote")}</span>
    </label>
    {#if remoteControl}
      <label>
        <span>{t("new.remoteName")} <em>{t("new.optional")}</em></span>
        <input
          bind:value={remoteName}
          spellcheck="false"
          placeholder={t("new.remoteNamePlaceholder")}
        />
      </label>
    {/if}

    {/if}

    {#if error}<p class="error">{error}</p>{/if}
    {#if bulkErrors.length}
      <p class="error">
        {t("new.bulkFailed", {
          n: bulkErrors.length,
          total: bulkNames.length,
        })}
      </p>
      <ul class="fails">
        {#each bulkErrors as fail (fail.name)}
          <li class="error">{fail.name}: {fail.error}</li>
        {/each}
      </ul>
    {/if}

    <div class="row">
      <button onclick={onclose}>{t("new.cancel")}</button>
      <button class="go" onclick={start} disabled={busy}>
        {#if mode === "bulk"}
          {busy
            ? t("new.bulkStarting", { i: bulkAt, n: bulkNames.length })
            : t("new.bulkStart", { n: bulkNames.length })}
        {:else}
          {busy ? t("new.starting") : t("new.start")}
        {/if}
      </button>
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
    width: min(480px, calc(100vw - 32px));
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
    margin: 0 0 14px;
    font-size: 11px;
    color: var(--text-dim);
  }

  /* The two ways in, as tabs rather than a switch: they are different forms,
     not one form with a setting. */
  .tabs {
    display: flex;
    gap: 2px;
    margin: 8px 0 10px;
    border-bottom: 1px solid var(--border-strong);
  }

  .tabs button {
    font: inherit;
    font-size: 12px;
    padding: 5px 12px;
    margin-bottom: -1px;
    border: 1px solid transparent;
    border-bottom-color: transparent;
    border-radius: 6px 6px 0 0;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }

  .tabs button:hover {
    color: var(--text);
  }

  .tabs button.on {
    border-color: var(--border-strong);
    border-bottom-color: var(--bg-raised);
    background: var(--bg-raised);
    color: var(--text);
  }

  /* The count is a two-digit field; the pattern takes the rest of the row. */
  .pair .count {
    flex: 0 0 76px;
  }
  .pair .pattern {
    flex: 1;
    min-width: 0;
  }

  /* Sits right under the pattern it is showing, not a paragraph away. */
  .hint.preview {
    margin-top: -4px;
    font-family: var(--font-mono);
  }

  label {
    display: block;
    margin-bottom: 12px;
    font-size: 11px;
    color: var(--text-dim);
  }
  /* The round count needs a fraction of the width its prompt does, and the
     switch beside it only as much as its own name. */
  .pair .rounds {
    flex: 0 0 76px;
  }
  /* Bottoms are aligned and then lifted half the gap between a checkbox row
     and a text field, so the switch reads as sitting on the count's line
     rather than floating against its label. */
  .pair .limit {
    flex: none;
    align-self: flex-end;
    margin-bottom: 19px;
  }
  input:disabled {
    opacity: 0.45;
  }

  /* A switch, not a field: the box and its name sit on one line. */
  label.check {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    color: var(--text);
    cursor: pointer;
  }
  /* The width rule below is for the text fields; a checkbox that obeyed it
     would stretch across the dialog and push its own name off the line. */
  label.check input {
    width: auto;
    flex: none;
    margin: 0;
    padding: 0;
    accent-color: var(--accent);
  }
  label.check span {
    display: inline;
    margin: 0;
  }

  label span {
    display: block;
    margin-bottom: 4px;
  }

  label em {
    font-style: normal;
    color: var(--text-faint);
  }

  input,
  textarea,
  select {
    width: 100%;
    font: inherit;
    font-size: 12px;
    padding: 6px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
  }

  input,
  textarea {
    font-family: var(--font-mono);
  }

  textarea {
    resize: vertical;
  }

  /* The star sits against the field so it reads as acting on that path. */
  .cwd {
    display: flex;
    gap: 6px;
  }

  /* The field plus its own list: a datalist would filter the saved
     directories away as soon as the field holds a path. */
  .combo {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
  }

  .caret {
    position: absolute;
    top: 1px;
    right: 1px;
    bottom: 1px;
    width: 22px;
    font: inherit;
    font-size: 11px;
    line-height: 1;
    border: 0;
    border-radius: 0 6px 6px 0;
    background: transparent;
    color: var(--text-faint);
    cursor: pointer;
  }
  .caret:hover {
    color: var(--text);
  }

  .combo input {
    padding-right: 26px;
  }

  .menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    z-index: 20;
    margin: 0;
    padding: 4px;
    list-style: none;
    max-height: 190px;
    overflow-y: auto;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg-raised, var(--bg));
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.35);
  }

  .menu button {
    display: block;
    width: 100%;
    text-align: left;
    font: inherit;
    font-family: var(--font-mono);
    font-size: 12px;
    padding: 5px 7px;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Saved directories are the deliberate ones: they read first. */
  .menu button.saved {
    color: var(--text);
  }

  .menu button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  /* Sits between the path and the star, in the same quiet register as both:
     the field is still the primary way in. */
  .browse {
    flex: none;
    font: inherit;
    font-size: 11px;
    padding: 0 10px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
  }
  .browse:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .star {
    flex: none;
    width: 30px;
    font: inherit;
    font-size: 13px;
    line-height: 1;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
  }

  .star:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .star.on {
    color: var(--accent);
    border-color: var(--accent);
    opacity: 1;
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  /* The auto-continue row is two small controls, not two equal halves. */
  .pair.auto {
    display: flex;
  }

  /* Not an error — the session still starts; it just starts unsupervised. */
  .warn {
    margin: 0 0 10px;
    font-size: 11px;
    color: var(--state-needs-you);
  }

  .fails {
    margin: 0 0 12px;
    padding: 0 0 0 14px;
    max-height: 120px;
    overflow-y: auto;
  }
  .fails .error {
    margin: 0;
  }

  .error {
    margin: 0 0 12px;
    font-size: 11px;
    font-family: var(--font-mono);
    color: var(--danger);
    white-space: pre-wrap;
  }

  .row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .row button {
    font: inherit;
    font-size: 12px;
    padding: 6px 12px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }

  .row button:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .go {
    border-color: var(--accent);
    color: var(--accent);
  }

  button:disabled {
    opacity: 0.6;
    cursor: default;
  }
</style>
