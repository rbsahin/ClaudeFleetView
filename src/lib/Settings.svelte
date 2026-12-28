<script lang="ts">
  import {
    ACCOUNTS_MAX,
    ANY_MODEL,
    COLUMN_DEF,
    COOLDOWN_MAX,
    SLEEP_MINUTES_MAX,
    TERM_ATTACHES,
    SESSION_VIEWS,
    TERM_MICE,
    TERM_CURSORS,
    TERM_FONT_MAX,
    TERM_FONT_MIN,
    TERM_SPACINGS,
    WINDOW_TIERS,
    addAccount,
    addSavedDir,
    clampCooldown,
    clampTermFont,
    clampSleepMinutes,
    moveColumn,
    moveColumnTo,
    moveSavedDir,
    removeAccount,
    removeSavedDir,
    restoreConfirms,
    skippedConfirmCount,
    setAccountLabel,
    resetColWidth,
    persist,
    prefs,
    setConcurrency,
    setDiffContext,
    setDiffWrap,
    setDrawerOpen,
    CONCURRENCY_MAX,
    CONCURRENCY_MIN,
    DIFF_CONTEXT_MAX,
    LOG_LEVELS,
    type ColumnKey,
    type Density,
    type LogLevel,
    type NotifyEvent,
    type Theme,
  } from "./prefs.svelte";
  import { call } from "./rpc";
  import { t, type Key } from "./i18n";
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

  /** The panel grew past what one scroll can hold, so it is cut into tabs:
   *  one category on screen at a time, in the order a setting is reached for.
   *  The key doubles as the label's dictionary key. */
  const TABS = ["general", "fleet", "sessions", "table", "dirs", "diag"] as const;
  type Tab = (typeof TABS)[number];
  let tab = $state<Tab>("general");

  /** The per-event switches, in the order the toasts matter: urgent first,
   *  the optional threshold last. */
  const NOTIFY_EVENTS: { key: NotifyEvent; label: Key }[] = [
    { key: "needsYou", label: "set.notifyNeedsYou" },
    { key: "finished", label: "set.notifyFinished" },
    { key: "died", label: "set.notifyDied" },
    { key: "context85", label: "set.notifyContext85" },
  ];

  const rows = $derived([ANY_MODEL, ...models]);

  /** How many columns the user has dragged off their default width — the
   *  reset is pointless, and so disabled, when that is none. */
  const customWidths = $derived(
    Object.keys(prefs.colWidths).length + (prefs.actWidth === null ? 0 : 1)
  );

  /** How many confirmations have been told to stop asking. Read through the
   *  helper rather than off the record directly, so a key this build no
   *  longer has is not counted. */
  const silenced = $derived(skippedConfirmCount());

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
  let newAccountLabel = $state("");
  let newAccountDir = $state("");

  /** An account is its directory: without one it would be a second row
   *  reading the same figures as the first. */
  function addNewAccount() {
    if (!newAccountDir.trim()) return;
    if (addAccount(newAccountLabel, newAccountDir) === null) return;
    newAccountLabel = "";
    newAccountDir = "";
  }

  /* ------------------------------------------------------- diagnostics -- */

  /** What the host says about the log: where it writes, which files exist and
   *  how much they come to. Asked for rather than pushed — the panel is the
   *  only reader, and it only reads while this tab is open. */
  interface LogFile {
    name: string;
    bytes: number;
    hourMs: number;
  }
  interface LogStatus {
    dir: string | null;
    defaultDir: string | null;
    level: string;
    writable: boolean;
    files: LogFile[];
    bytes: number;
    retainHours: number;
  }

  let logStatus = $state<LogStatus | null>(null);
  /** Whether the delete button has been pressed once. Reset whenever the tab
   *  is left, so an armed button is never found armed later. */
  let clearArmed = $state(false);
  let logBusy = $state(false);
  let logSaid = $state<string | null>(null);
  let logError = $state<string | null>(null);

  async function refreshLog() {
    try {
      logStatus = await call<LogStatus>("log_status");
      logError = null;
    } catch (e) {
      logError = String(e);
    }
  }

  // Asked for when the tab is opened, and again after the switch is flipped:
  // the directory it names is the one thing here the user cannot work out for
  // themselves.
  $effect(() => {
    if (tab === "diag") void refreshLog();
    else clearArmed = false;
  });

  /** Runs one of the file operations, keeping the buttons honest while it is
   *  in flight: a bundle of a day of logs is a real amount of copying. */
  async function logAct(what: () => Promise<string | null>) {
    if (logBusy) return;
    logBusy = true;
    logSaid = null;
    logError = null;
    try {
      logSaid = await what();
    } catch (e) {
      logError = String(e);
    } finally {
      logBusy = false;
      await refreshLog();
    }
  }

  /** Log files are kilobytes for the most part, which `formatBytes` rounds
   *  away to "0 MB". */
  function logSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  }

  /** The hour a file covers, in the reader's own locale: the file itself is
   *  named and stamped in UTC, because it is read on another machine. */
  function logHour(ms: number): string {
    const start = new Date(ms);
    return `${start.toLocaleDateString()} ${start.toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
    })}`;
  }

  function setLogLevel(level: LogLevel) {
    prefs.logging.level = level;
    persist();
  }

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

<!-- The backdrop closes the dialog, like every other overlay in the panel;
     a click inside it must not travel up and do the same. -->
<div
  class="scrim"
  role="presentation"
  onclick={onclose}
  ondragover={(e) => e.preventDefault()}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="panel"
    role="dialog"
    aria-modal="true"
    tabindex="-1"
    aria-label={t("set.title")}
    onclick={(e) => e.stopPropagation()}
  >
    <header>
      <h2>{t("set.title")}</h2>
      <button class="close" title={`${t("set.close")} (Esc)`} onclick={onclose}
        >×</button
      >
    </header>

    <div class="main">
      <nav aria-label={t("set.title")}>
        {#each TABS as key}
          <button class:active={tab === key} onclick={() => (tab = key)}
            >{t(`set.tab.${key}`)}</button
          >
        {/each}
      </nav>

      <div class="body">
        {#if tab === "general"}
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
          <h3>{t("set.terminal")}</h3>
          <div class="field">
            <span class="label">{t("sess.view")}</span>
            <div class="segmented">
              {#each SESSION_VIEWS as view}
                <button
                  class:active={prefs.sessionView === view}
                  onclick={() => {
                    prefs.sessionView = view;
                    persist();
                  }}>{t(`sess.view.${view}`)}</button
                >
              {/each}
            </div>
          </div>
          <p class="note">{t("sess.viewHint")}</p>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.termAutoHideHint")}>
                <span class="name">{t("set.termAutoHide")}</span>
                <input
                  type="checkbox"
                  checked={prefs.termAutoHide}
                  onchange={(e) => {
                    prefs.termAutoHide = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.termAutoHideHint")}</p>
          <div class="field">
            <span class="label">{t("set.termMouse")}</span>
            <div class="segmented">
              {#each TERM_MICE as owner}
                <button
                  class:active={prefs.termMouse === owner}
                  onclick={() => {
                    prefs.termMouse = owner;
                    persist();
                  }}>{t(`set.termMouse.${owner}`)}</button
                >
              {/each}
            </div>
          </div>
          <p class="note">{t("set.termMouseHint")}</p>

          <div class="field">
            <span class="label">{t("set.termAttach")}</span>
            <div class="segmented">
              {#each TERM_ATTACHES as mode}
                <button
                  class:active={prefs.termAttach === mode}
                  onclick={() => {
                    prefs.termAttach = mode;
                    persist();
                  }}>{t(`set.termAttach.${mode}`)}</button
                >
              {/each}
            </div>
          </div>
          <p class="note">{t("set.termAttachHint")}</p>

          <h3>{t("set.termLook")}</h3>
          <p class="note">{t("set.termLookHint")}</p>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.termFontHint")}>
                <span class="name">{t("set.termFont")}</span>
                <input
                  class="minutes"
                  type="number"
                  min={TERM_FONT_MIN}
                  max={TERM_FONT_MAX}
                  step="1"
                  value={prefs.termFont}
                  onchange={(e) => {
                    // Written back, like every other number here: a clamped
                    // or empty field should show what was stored.
                    const px = clampTermFont(e.currentTarget.valueAsNumber);
                    prefs.termFont = px;
                    e.currentTarget.value = String(px);
                    persist();
                  }}
                />
              </label>
            </li>
            <li>
              <label class="switch" title={t("set.termBlinkHint")}>
                <span class="name">{t("set.termBlink")}</span>
                <input
                  type="checkbox"
                  checked={prefs.termBlink}
                  onchange={(e) => {
                    prefs.termBlink = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
          </ul>
          <div class="field">
            <span class="label">{t("set.termSpacing")}</span>
            <div class="segmented">
              {#each TERM_SPACINGS as step}
                <button
                  class:active={prefs.termSpacing === step}
                  onclick={() => {
                    prefs.termSpacing = step;
                    persist();
                  }}>{t(`set.termSpacing.${step}`)}</button
                >
              {/each}
            </div>
          </div>
          <p class="note">{t("set.termSpacingHint")}</p>
          <div class="field">
            <span class="label">{t("set.termCursor")}</span>
            <div class="segmented">
              {#each TERM_CURSORS as shape}
                <button
                  class:active={prefs.termCursor === shape}
                  onclick={() => {
                    prefs.termCursor = shape;
                    persist();
                  }}>{t(`set.termCursor.${shape}`)}</button
                >
              {/each}
            </div>
          </div>
        </section>

        {:else if tab === "fleet"}
        <section>
          <h3>{t("set.onClose")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.autoSaveHint")}>
                <span class="name">{t("set.autoSave")}</span>
                <input
                  type="checkbox"
                  checked={prefs.autoSave}
                  onchange={(e) => {
                    prefs.autoSave = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.autoSaveHint")}</p>
        </section>
        <section>
          <h3>{t("set.autoSleepTitle")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.autoSleepHint")}>
                <span class="name">{t("set.autoSleep")}</span>
                <input
                  type="checkbox"
                  checked={prefs.autoSleep}
                  onchange={(e) => {
                    prefs.autoSleep = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
            <li>
              <label class="switch" title={t("set.autoSleepHint")}>
                <span class="name">{t("set.autoSleepDelay")}</span>
                <input
                  class="minutes"
                  type="number"
                  min="0"
                  max={SLEEP_MINUTES_MAX}
                  step="1"
                  disabled={!prefs.autoSleep}
                  value={prefs.autoSleepMinutes}
                  onchange={(e) => {
                    const min = clampSleepMinutes(e.currentTarget.valueAsNumber);
                    prefs.autoSleepMinutes = min;
                    // Written back: a clamped or empty field should show what was
                    // actually stored, not what was typed.
                    e.currentTarget.value = String(min);
                    persist();
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.autoSleepHint")}</p>
        </section>
        <section>
          <h3>{t("set.confirmTitle")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.confirmHint")}>
                <span class="name">
                  {silenced
                    ? t("set.confirmSome", { n: silenced })
                    : t("set.confirmAll")}
                </span>
                <button disabled={!silenced} onclick={restoreConfirms}>
                  {t("set.confirmRestore")}
                </button>
              </label>
            </li>
          </ul>
          <p class="note">{t("set.confirmHint")}</p>
        </section>
        <section>
          <h3>{t("set.notifyTitle")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.notifyHint")}>
                <span class="name">{t("set.notify")}</span>
                <input
                  type="checkbox"
                  checked={prefs.notify.enabled}
                  onchange={(e) => {
                    prefs.notify.enabled = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
            {#each NOTIFY_EVENTS as event (event.key)}
              <li>
                <label class="switch">
                  <span class="name sub">{t(event.label)}</span>
                  <input
                    type="checkbox"
                    disabled={!prefs.notify.enabled}
                    checked={prefs.notify[event.key]}
                    onchange={(e) => {
                      prefs.notify[event.key] = e.currentTarget.checked;
                      persist();
                    }}
                  />
                </label>
              </li>
            {/each}
            <li>
              <label class="switch" title={t("set.notifyOnlyWhenHiddenHint")}>
                <span class="name">{t("set.notifyOnlyWhenHidden")}</span>
                <input
                  type="checkbox"
                  disabled={!prefs.notify.enabled}
                  checked={prefs.notify.onlyWhenHidden}
                  onchange={(e) => {
                    prefs.notify.onlyWhenHidden = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
            <li>
              <label class="switch">
                <span class="name">{t("set.notifySound")}</span>
                <input
                  type="checkbox"
                  disabled={!prefs.notify.enabled}
                  checked={prefs.notify.sound}
                  onchange={(e) => {
                    prefs.notify.sound = e.currentTarget.checked;
                    persist();
                  }}
                />
              </label>
            </li>
            <li>
              <label class="switch" title={t("set.notifyCooldownHint")}>
                <span class="name">{t("set.notifyCooldown")}</span>
                <input
                  class="minutes"
                  type="number"
                  min="0"
                  max={COOLDOWN_MAX}
                  step="5"
                  disabled={!prefs.notify.enabled}
                  value={prefs.notify.cooldownSec}
                  onchange={(e) => {
                    const sec = clampCooldown(e.currentTarget.valueAsNumber);
                    prefs.notify.cooldownSec = sec;
                    // Written back, like the sleep delay: a clamped or empty
                    // field should show what was stored, not what was typed.
                    e.currentTarget.value = String(sec);
                    persist();
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.notifyHint")}</p>
          <p class="note">{t("set.notifyDev")}</p>
        </section>
        <section>
          <h3>{t("set.queueTitle")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.concurrencyHint")}>
                <span class="name">{t("set.concurrency")}</span>
                <input
                  class="minutes"
                  type="number"
                  min={CONCURRENCY_MIN}
                  max={CONCURRENCY_MAX}
                  step="1"
                  value={prefs.queue.concurrency}
                  onchange={(e) => {
                    const n = setConcurrency(e.currentTarget.valueAsNumber);
                    // Written back, like the auto-sleep delay: a clamped or
                    // empty field should show what was stored.
                    e.currentTarget.value = String(n);
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.concurrencyHint")}</p>
          <p class="note">{t("set.queueHint")}</p>
        </section>
        <section>
          <h3>{t("set.drawerTitle")}</h3>
          <ul class="rows">
            <li>
              <!-- The same toggle as the header buttons: each panel carries
                   its own controls, so this is only the way in. -->
              <label class="switch" title={t("set.drawerHint")}>
                <span class="name">{t("set.drawerOpen")}</span>
                <input
                  type="checkbox"
                  checked={prefs.drawer.open}
                  onchange={(e) => setDrawerOpen(e.currentTarget.checked)}
                />
              </label>
            </li>
            <li>
              <label class="switch" title={t("diff.contextHint")}>
                <span class="name">{t("set.diffContext")}</span>
                <input
                  type="number"
                  min="0"
                  max={DIFF_CONTEXT_MAX}
                  value={prefs.diff.context}
                  onchange={(e) => setDiffContext(e.currentTarget.valueAsNumber)}
                />
              </label>
            </li>
            <li>
              <label class="switch" title={t("diff.wrapHint")}>
                <span class="name">{t("set.diffWrap")}</span>
                <input
                  type="checkbox"
                  checked={prefs.diff.wrap}
                  onchange={(e) => setDiffWrap(e.currentTarget.checked)}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.drawerHint")}</p>
          <p class="note">{t("set.feedKeep")}</p>
          <p class="note">{t("set.diffHint")}</p>
        </section>
        <section>
          <h3>{t("set.accounts")}</h3>
          <p class="note">{t("set.accountsHint")}</p>
          {#if prefs.accounts.length}
            <ul class="dirs">
              {#each prefs.accounts as account (account.id)}
                <li>
                  <input
                    class="who"
                    value={account.label}
                    spellcheck="false"
                    placeholder={t("set.accountsNamePlaceholder")}
                    title={t("set.accountsName")}
                    onchange={(e) => setAccountLabel(account.id, e.currentTarget.value)}
                    onkeydown={(e) => e.stopPropagation()}
                  />
                  <span class="path" title={account.configDir || t("set.accountsDefaultDir")}
                    >{account.configDir || t("set.accountsDefaultDir")}</span
                  >
                  <span class="move">
                    <button
                      title={t("set.accountsRemove")}
                      onclick={() => removeAccount(account.id)}>×</button
                    >
                  </span>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="note">{t("set.accountsEmpty")}</p>
          {/if}
          {#if prefs.accounts.length >= ACCOUNTS_MAX}
            <p class="note">{t("set.accountsFull")}</p>
          {:else}
            <div class="add">
              <input
                class="who"
                bind:value={newAccountLabel}
                spellcheck="false"
                placeholder={t("set.accountsNamePlaceholder")}
                onkeydown={(e) => {
                  if (e.key === "Enter") addNewAccount();
                  e.stopPropagation();
                }}
              />
              <input
                bind:value={newAccountDir}
                spellcheck="false"
                placeholder={t("set.accountsDirPlaceholder")}
                onkeydown={(e) => {
                  if (e.key === "Enter") addNewAccount();
                  e.stopPropagation();
                }}
              />
              <button
                title={t("new.browseHint")}
                onclick={async () => {
                  const picked = await pickDirectory(newAccountDir);
                  if (picked) newAccountDir = picked;
                }}>{t("new.browse")}</button
              >
              <button disabled={!newAccountDir.trim()} onclick={addNewAccount}
                >{t("set.accountsAdd")}</button
              >
            </div>
          {/if}
          <p class="note">{t("set.accountsSessions")}</p>
        </section>

        {:else if tab === "sessions"}
        <section>
          <h3>{t("set.newSession")}</h3>
          <p class="note">{t("set.newSessionHint")}</p>
          <ul class="rows">
            <li>
              <span class="name">{t("new.model")}</span>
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
              <span class="name">{t("new.effort")}</span>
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
                <span class="name">{t("set.newSessionRemote")}</span>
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

        {:else if tab === "table"}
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

        {:else if tab === "dirs"}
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

        {:else if tab === "diag"}
        <section>
          <h3>{t("set.logTitle")}</h3>
          <ul class="rows">
            <li>
              <label class="switch" title={t("set.logHint")}>
                <span class="name">{t("set.log")}</span>
                <input
                  type="checkbox"
                  checked={prefs.logging.enabled}
                  onchange={(e) => {
                    prefs.logging.enabled = e.currentTarget.checked;
                    persist();
                    // The host applies the switch as it writes the file, so by
                    // the time this returns there is a directory to name.
                    void refreshLog();
                  }}
                />
              </label>
            </li>
          </ul>
          <p class="note">{t("set.logHint")}</p>

          <div class="field">
            <span class="label">{t("set.logLevel")}</span>
            <div class="segmented">
              {#each LOG_LEVELS as level}
                <button
                  disabled={!prefs.logging.enabled}
                  class:active={prefs.logging.level === level}
                  onclick={() => setLogLevel(level)}>{t(`set.logLevel.${level}`)}</button
                >
              {/each}
            </div>
          </div>
          <p class="note">{t("set.logLevelHint")}</p>

          <div class="add">
            <input
              value={prefs.logging.dir}
              spellcheck="false"
              placeholder={logStatus?.defaultDir ?? ""}
              onchange={(e) => {
                prefs.logging.dir = e.currentTarget.value.trim();
                persist();
                void refreshLog();
              }}
            />
            <button
              title={t("new.browseHint")}
              onclick={async () => {
                const picked = await pickDirectory(
                  prefs.logging.dir || logStatus?.dir || null
                );
                if (!picked) return;
                prefs.logging.dir = picked;
                persist();
                void refreshLog();
              }}>{t("set.logDirBrowse")}</button
            >
            <button
              disabled={!prefs.logging.dir}
              title={t("set.logDirHint")}
              onclick={() => {
                prefs.logging.dir = "";
                persist();
                void refreshLog();
              }}>{t("set.logDirDefault")}</button
            >
          </div>
          <p class="note">{t("set.logDirHint")}</p>
          <p class="note">
            {t("set.logRetention", { n: logStatus?.retainHours ?? 24 })}
          </p>
          <p class="note">{t("set.logPrivacy")}</p>

          <!-- What is actually on disk. The path is shown in full and is
               selectable: a user who would rather attach the file themselves
               needs to be able to copy it. -->
          {#if logStatus?.dir}
            <p class="path" title={logStatus.dir}>{logStatus.dir}</p>
          {/if}
          {#if logStatus && !logStatus.writable}
            <!-- The folder was typed or picked and cannot be written to. Said
                 here rather than left as an empty file list, which is what it
                 otherwise looks like. -->
            <p class="note error">{t("set.logUnwritable")}</p>
          {/if}
          {#if logStatus && logStatus.files.length > 0}
            <p class="note">
              {t("set.logFiles", {
                n: logStatus.files.length,
                size: logSize(logStatus.bytes),
              })}
            </p>
            <ul class="dirs">
              {#each logStatus.files.slice(0, 8) as file (file.name)}
                <li>
                  <span class="path" title={file.name}>{logHour(file.hourMs)}</span>
                  <span class="move">
                    <span class="note">{logSize(file.bytes)}</span>
                    <button
                      title={t("set.logOpen")}
                      onclick={() => void logAct(async () => {
                        await call("log_reveal", { name: file.name });
                        return null;
                      })}>↗</button
                    >
                  </span>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="note">{t("set.logNone")}</p>
          {/if}

          <div class="add">
            <button
              disabled={logBusy}
              onclick={() => void logAct(async () => {
                await call("log_reveal", {});
                return null;
              })}>{t("set.logOpen")}</button
            >
            <button
              disabled={logBusy || !logStatus?.files.length}
              title={t("set.logBundleHint")}
              onclick={() => void logAct(async () => {
                const path = await call<string>("log_bundle");
                return t("set.logBundleDone", { path });
              })}>{t("set.logBundle")}</button
            >
            <button
              disabled={logBusy || !logStatus?.files.length}
              title={clearArmed ? t("set.logClearWarn") : undefined}
              class:armed={clearArmed}
              onclick={() => {
                // Two presses rather than a dialog: a confirm box in a webview
                // blocks everything behind it, and this is a button nobody
                // reaches for twice by accident.
                if (!clearArmed) {
                  clearArmed = true;
                  return;
                }
                clearArmed = false;
                void logAct(async () => {
                  await call("log_clear");
                  return null;
                });
              }}>{clearArmed ? t("set.logClearWarn") : t("set.logClear")}</button
            >
            <button disabled={logBusy} onclick={() => void refreshLog()}
              >{t("set.logRefresh")}</button
            >
          </div>
          {#if logSaid}
            <p class="note">{logSaid}</p>
          {/if}
          {#if logError}
            <p class="note error">{logError}</p>
          {/if}
        </section>

        {/if}
      </div>
    </div>

    <footer>
      <span class="note">{t("set.storedIn", { path: "%LOCALAPPDATA%\\fleetview" })}</span>
    </footer>
  </div>
</div>

<style>
  /* A dialog in the middle of the window rather than a drawer down its edge:
     the panel had outgrown a 320px column, and the settings are read, not
     watched alongside the fleet. */
  .scrim {
    position: fixed;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
    background: rgb(0 0 0 / 0.42);
    z-index: 20;
  }

  .panel {
    display: flex;
    flex-direction: column;
    width: min(720px, 100%);
    max-height: min(600px, 100%);
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: calc(var(--radius) * 2);
    box-shadow: 0 18px 48px rgb(0 0 0 / 0.32);
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: center;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }

  /* The tab list beside the panel, so a category is one click away and the
     body scrolls on its own. */
  .main {
    display: flex;
    min-height: 0;
    flex: 1;
  }
  nav {
    flex: none;
    width: 150px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 8px;
    border-right: 1px solid var(--border);
    overflow: auto;
  }
  nav button {
    font: inherit;
    font-size: 12px;
    text-align: left;
    padding: 6px 10px;
    border: none;
    border-radius: var(--radius);
    background: transparent;
    color: var(--text-dim);
    cursor: pointer;
  }
  nav button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  nav button.active {
    background: var(--bg-hover);
    color: var(--text);
    font-weight: 500;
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
    min-width: 0;
    overflow: auto;
    padding: 4px 16px 16px;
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
  .rows li,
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
  /* An account's name is typed into the row itself: it is the one field of an
     account that is worth changing after the fact, and the directory is not
     something to re-point by editing. Narrow and not monospaced — it is a
     word, where everything else on the row is a path. */
  .who {
    flex: none;
    width: 110px;
    min-width: 0;
    font: inherit;
    font-size: 12px;
    padding: 2px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg);
    color: var(--text);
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
  /* A delete that has been pressed once and is waiting for the second press.
     The same colour the destructive row actions use. */
  .add button.armed {
    border-color: color-mix(in srgb, var(--danger) 50%, var(--border));
    color: var(--danger);
  }
  .note.error {
    color: var(--danger);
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

  /* A setting's name: the sentence it is, in the body font. Only the context
     window list below wants mono, because its rows are model ids. */
  .name {
    flex: 1;
    font-size: 12px;
    color: var(--text-dim);
  }
  /* The per-event switches sit under the one that turns the feature on. */
  .name.sub {
    padding-left: 12px;
  }
  /* A switch row carries a whole sentence, so it is allowed two lines rather
     than ellipsizing the setting's name away. */
  .rows li {
    height: auto;
    min-height: 26px;
  }
  .rows select {
    width: 150px;
    flex: none;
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
  .minutes {
    width: 72px;
    padding: 2px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    text-align: right;
  }

  .minutes:disabled {
    opacity: 0.5;
  }
</style>
