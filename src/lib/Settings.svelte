<script lang="ts">
  import {
    ANY_MODEL,
    COLUMN_DEF,
    WINDOW_TIERS,
    addSavedDir,
    moveColumn,
    moveColumnTo,
    moveSavedDir,
    removeSavedDir,
    resetColWidth,
    persist,
    prefs,
    type ColumnKey,
    type Density,
    type Theme,
  } from "./prefs.svelte";
  import { t } from "./i18n";
  import { EFFORT_CHOICES, MODEL_CHOICES } from "./choices";
  import { pickDirectory } from "./pick";
  import { actionLabel, ROW_CONTROLS } from "./manage";

  let {
    models,
    onclose,
  }: {
    /** Models seen in the live session list, so the window pins are offered
     *  for what is actually running rather than for a hardcoded list. */
    models: string[];
    onclose: () => void;
  } = $props();

  const THEMES: Theme[] = ["system", "light", "dark"];
  /** The same choices the start dialog offers, so a default can be set for
   *  anything that can be picked there. */
  const MODELS = MODEL_CHOICES;
  const EFFORTS = EFFORT_CHOICES;
  const DENSITIES: Density[] = ["compact", "normal", "relaxed", "fit"];

  const rows = $derived([ANY_MODEL, ...models]);

  /** How many columns the user has dragged off their default width — the
   *  reset is pointless, and so disabled, when that is none. */
  const customWidths = $derived(
    Object.keys(prefs.colWidths).length + (prefs.actWidth === null ? 0 : 1)
  );

  /** `1M` rather than `1000k`: the tiers are the names people use for them. */
  function tierLabel(tokens: number): string {
    return tokens >= 1_000_000 ? `${tokens / 1_000_000}M` : `${tokens / 1000}k`;
  }

  function setWindow(model: string, value: string) {
    const limit = Number(value);
    if (limit > 0) prefs.windows[model] = limit;
    else delete prefs.windows[model];
    persist();
  }

  let newDir = $state("");

  // Column reordering by drag. The arrows stay: a pointer is not the only way
  // to work the panel, and one step at a time is sometimes what is wanted.
  let dragging = $state<ColumnKey | null>(null);
  let over = $state<ColumnKey | null>(null);
  /** Whether the pointer is in the lower half of the row it is over, which is
   *  what decides whether the column lands above or below it. */
  let below = $state(false);

  function onDragOver(e: DragEvent, key: ColumnKey) {
    if (!dragging) return;
    // Without this the drop is refused and the row springs back.
    e.preventDefault();
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    below = e.clientY > box.top + box.height / 2;
    over = key;
  }

  function onDrop(e: DragEvent, index: number) {
    e.preventDefault();
    const key = dragging;
    dragging = null;
    over = null;
    if (!key) return;
    const from = prefs.columns.findIndex((c) => c.key === key);
    let to = index + (below ? 1 : 0);
    // Removing the row first shifts everything after it up by one.
    if (from < to) to -= 1;
    moveColumnTo(key, to);
  }

  function addDir() {
    if (addSavedDir(newDir)) newDir = "";
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window {onkeydown} />

<aside class="panel" aria-label={t("set.title")}>
  <header>
    <h2>{t("set.title")}</h2>
    <button class="close" title={`${t("set.close")} (Esc)`} onclick={onclose}
      >×</button
    >
  </header>

  <div class="body">
    <section>
      <h3>{t("set.general")}</h3>

      <div class="field">
        <span class="label">{t("set.theme")}</span>
        <div class="segmented">
          {#each THEMES as theme}
            <button
              class:active={prefs.theme === theme}
              onclick={() => {
                prefs.theme = theme;
                persist();
              }}>{t(`set.theme.${theme}`)}</button
            >
          {/each}
        </div>
      </div>

      <div class="field">
        <span class="label">{t("set.density")}</span>
        <div class="segmented">
          {#each DENSITIES as density}
            <button
              title={density === "fit" ? t("set.density.fitHint") : undefined}
              class:active={prefs.density === density}
              onclick={() => {
                prefs.density = density;
                persist();
              }}>{t(`set.density.${density}`)}</button
            >
          {/each}
        </div>
      </div>

    </section>

    <section>
      <h3>{t("set.newSession")}</h3>
      <p class="note">{t("set.newSessionHint")}</p>
      <ul class="windows">
        <li>
          <span class="model">{t("new.model")}</span>
          <select
            value={prefs.newSession.model}
            onchange={(e) => {
              prefs.newSession.model = e.currentTarget.value;
              persist();
            }}
          >
            <option value="">{t("new.default")}</option>
            {#each MODELS as model (model.value)}
              <option value={model.value}>{model.label}</option>
            {/each}
          </select>
        </li>
        <li>
          <span class="model">{t("new.effort")}</span>
          <select
            value={prefs.newSession.effort}
            onchange={(e) => {
              prefs.newSession.effort = e.currentTarget.value;
              persist();
            }}
          >
            <option value="">{t("new.default")}</option>
            {#each EFFORTS as effort (effort.value)}
              <option value={effort.value}>{effort.label}</option>
            {/each}
          </select>
        </li>
        <li>
          <label class="switch" title={t("new.remoteHint")}>
            <span class="model">{t("set.newSessionRemote")}</span>
            <input
              type="checkbox"
              checked={prefs.newSession.remoteControl}
              onchange={(e) => {
                prefs.newSession.remoteControl = e.currentTarget.checked;
                persist();
              }}
            />
          </label>
        </li>
      </ul>
    </section>

    <section>
      <h3>{t("set.columns")}</h3>
      <p class="note">{t("set.columnsHint")}</p>
      <ul class="columns">
        {#each prefs.columns as col, i (col.key)}
          <li
            draggable="true"
            class:dragging={dragging === col.key}
            class:over-above={over === col.key && !below && dragging !== col.key}
            class:over-below={over === col.key && below && dragging !== col.key}
            ondragstart={(e) => {
              dragging = col.key;
              e.dataTransfer?.setData("text/plain", col.key);
              if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
            }}
            ondragover={(e) => onDragOver(e, col.key)}
            ondrop={(e) => onDrop(e, i)}
            ondragend={() => {
              dragging = null;
              over = null;
            }}
          >
            <span class="grip" title={t("set.drag")} aria-hidden="true">⠿</span>
            <label>
              <input
                type="checkbox"
                checked={col.visible}
                disabled={COLUMN_DEF[col.key].locked}
                onchange={(e) => {
                  col.visible = e.currentTarget.checked;
                  persist();
                }}
              />
              <span>{t(`col.${col.key}`)}</span>
            </label>
            <span class="move">
              <button
                title={t("set.moveLeft")}
                disabled={i === 0}
                onclick={() => moveColumn(col.key, -1)}>↑</button
              >
              <button
                title={t("set.moveRight")}
                disabled={i === prefs.columns.length - 1}
                onclick={() => moveColumn(col.key, 1)}>↓</button
              >
            </span>
          </li>
        {/each}
      </ul>
      <div class="widths">
        <span class="note"
          >{customWidths > 0
            ? t("set.widthsCustom", { n: customWidths })
            : t("set.widthsDefault")}</span
        >
        <button disabled={customWidths === 0} onclick={() => resetColWidth()}
          >{t("set.widthsReset")}</button
        >
      </div>
    </section>

    <section>
      <h3>{t("set.actions")}</h3>
      <p class="note">{t("set.actionsHint")}</p>
      <ul class="columns">
        {#each ROW_CONTROLS as control (control)}
          <li>
            <label>
              <input
                type="checkbox"
                checked={prefs.actions[control]}
                onchange={(e) => {
                  prefs.actions[control] = e.currentTarget.checked;
                  persist();
                }}
              />
              <span>{control === "show" ? t("action.show") : actionLabel(control)}</span>
            </label>
          </li>
        {/each}
      </ul>
    </section>

    <section>
      <h3>{t("set.windows")}</h3>
      <p class="note">{t("set.windowsHint")}</p>
      <ul class="windows">
        {#each rows as model (model)}
          <li>
            <span class="model" title={model}>
              {model === ANY_MODEL ? t("set.anyModel") : model}
            </span>
            <select
              value={prefs.windows[model] ?? 0}
              onchange={(e) => setWindow(model, e.currentTarget.value)}
            >
              <option value={0}>{t("set.inferred")}</option>
              {#each WINDOW_TIERS as tier}
                <option value={tier}>{tierLabel(tier)}</option>
              {/each}
            </select>
          </li>
        {/each}
      </ul>
    </section>
    <section>
      <h3>{t("set.dirs")}</h3>
      <p class="note">{t("set.dirsHint")}</p>
      {#if prefs.savedDirs.length}
        <ul class="dirs">
          {#each prefs.savedDirs as dir, i (dir)}
            <li>
              <span class="path" title={dir}>{dir}</span>
              <span class="move">
                <button
                  title={t("set.moveUp")}
                  disabled={i === 0}
                  onclick={() => moveSavedDir(dir, -1)}>↑</button
                >
                <button
                  title={t("set.moveDown")}
                  disabled={i === prefs.savedDirs.length - 1}
                  onclick={() => moveSavedDir(dir, 1)}>↓</button
                >
                <button title={t("set.dirsRemove")} onclick={() => removeSavedDir(dir)}
                  >×</button
                >
              </span>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="note">{t("set.dirsEmpty")}</p>
      {/if}
      <div class="add">
        <input
          bind:value={newDir}
          spellcheck="false"
          placeholder={t("set.dirsPlaceholder")}
          onkeydown={(e) => {
            if (e.key === "Enter") addDir();
            e.stopPropagation();
          }}
        />
        <button
          title={t("new.browseHint")}
          onclick={async () => {
            const picked = await pickDirectory(newDir || prefs.savedDirs[0]);
            if (picked) newDir = picked;
          }}>{t("new.browse")}</button
        >
        <button disabled={!newDir.trim()} onclick={addDir}>{t("set.dirsAdd")}</button>
      </div>
    </section>
  </div>

  <footer>
    <span class="note">{t("set.storedIn", { path: "~/.fleetview.json" })}</span>
  </footer>
</aside>

<style>
  .panel {
    position: fixed;
    inset: 0 0 0 auto;
    width: 320px;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border-left: 1px solid var(--border);
    box-shadow: -12px 0 32px rgb(0 0 0 / 0.14);
    z-index: 20;
  }

  header {
    display: flex;
    align-items: center;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
  }
  .close {
    margin-left: auto;
    font: inherit;
    font-size: 16px;
    line-height: 1;
    width: 22px;
    height: 22px;
    border: none;
    border-radius: var(--radius);
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .close:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .body {
    flex: 1;
    overflow: auto;
    padding: 4px 14px 14px;
  }
  section {
    padding: 12px 0;
    border-bottom: 1px solid var(--border);
  }
  section:last-child {
    border-bottom: none;
  }
  h3 {
    margin: 0 0 8px;
    font-size: 11px;
    font-weight: 500;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-faint);
  }
  .note {
    margin: 0 0 8px;
    font-size: 11px;
    color: var(--text-faint);
    line-height: 1.45;
  }

  /* A labelled row inside a section: several settings now share one heading,
     so each needs a name of its own. */
  .field {
    margin-bottom: 12px;
  }
  .field:last-child {
    margin-bottom: 0;
  }
  .field .label {
    display: block;
    margin-bottom: 5px;
    font-size: 11px;
    color: var(--text-dim);
  }

  .segmented {
    display: flex;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .segmented button {
    flex: 1;
    font: inherit;
    font-size: 12px;
    padding: 5px 0;
    border: none;
    border-right: 1px solid var(--border);
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .segmented button:last-child {
    border-right: none;
  }
  .segmented button:hover {
    background: var(--bg-hover);
  }
  .segmented button.active {
    background: var(--accent);
    color: #fff;
    font-weight: 500;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  /* A row being dragged, and the gap it would land in: a line where the drop
     would put it, rather than a guess from the cursor alone. */
  .columns li {
    cursor: grab;
    border-top: 1px solid transparent;
    border-bottom: 1px solid transparent;
  }
  .columns li.dragging {
    opacity: 0.4;
    cursor: grabbing;
  }
  .columns li.over-above {
    border-top-color: var(--accent);
  }
  .columns li.over-below {
    border-bottom-color: var(--accent);
  }
  .grip {
    flex: none;
    width: 10px;
    font-size: 11px;
    line-height: 1;
    color: var(--text-faint);
    cursor: grab;
  }

  .columns li,
  .dirs li,
  .windows li {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 26px;
  }
  .columns label {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    font-size: 12px;
    cursor: pointer;
  }
  .columns input:disabled + span {
    color: var(--text-faint);
  }
  .move {
    display: flex;
    gap: 2px;
  }
  .move button {
    font: inherit;
    font-size: 11px;
    width: 20px;
    height: 20px;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  .move button:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--text);
  }
  .move button:disabled {
    opacity: 0.3;
    cursor: default;
  }

  /* Long paths ellipsize rather than pushing the buttons out of the panel. */
  .path {
    flex: 1;
    min-width: 0;
    font-size: 12px;
    font-family: var(--font-mono);
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The reset sits under the column list and reads as a footnote to it, not
     as another row in the list. */
  .widths {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }
  .widths .note {
    flex: 1;
    margin: 0;
  }
  .widths button {
    font: inherit;
    font-size: 11px;
    padding: 3px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
    white-space: nowrap;
  }
  .widths button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }
  .widths button:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .add {
    display: flex;
    gap: 6px;
    margin-top: 8px;
  }
  .add input {
    flex: 1;
    min-width: 0;
    font: inherit;
    font-size: 12px;
    font-family: var(--font-mono);
    padding: 3px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text);
  }
  .add button {
    font: inherit;
    font-size: 12px;
    padding: 3px 10px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  .add button:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .add button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* Reads as the value beside its name, like the selects above it, rather
     than as a lone box at the end of the row. */
  .switch {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }
  .switch input {
    margin: 0;
    accent-color: var(--accent);
  }

  .model {
    flex: 1;
    font-size: 12px;
    font-family: var(--font-mono);
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* One width for every row's control, so a list of them lines up instead of
     stepping in and out with the length of the longest option. */
  .windows select {
    width: 112px;
    flex: none;
  }
  select {
    font: inherit;
    font-size: 12px;
    padding: 2px 4px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text);
  }

  footer {
    padding: 8px 14px;
    border-top: 1px solid var(--border);
    flex: none;
  }
  footer .note {
    margin: 0;
  }
</style>
