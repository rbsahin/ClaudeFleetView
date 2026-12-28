<script lang="ts">
  /** The queue drawer: the line of work, and the controls that shape it.
   *
   *  Everything here is about what the user wants done — a directory, a
   *  prompt, an order, and at most one job to wait for. Nothing here decides
   *  whether a job has finished or may start: that is the host's, and this
   *  panel only ever draws the worklist it is handed. See `jobs.svelte.ts`.
   */
  import { EFFORT_CHOICES, MODEL_CHOICES } from "./choices";
  import { t } from "./i18n";
  import { pickDirectory } from "./pick";
  import { confirmSkipped, prefs } from "./prefs.svelte";
  import Confirm from "./Confirm.svelte";
  import {
    addJob,
    cancelJob,
    candidates,
    clearJobs,
    editJob,
    failures,
    isOver,
    moveJob,
    queue,
    removeJob,
    type Draft,
    type Job,
  } from "./jobs.svelte";
  import { relativeTime, type Session } from "./types";

  interface Props {
    /** The live fleet: a running job's session is named from it, and its row
     *  in the table is what the job's name leads to. */
    sessions: Session[];
    selected: string | null;
    onselect: (sessionId: string) => void;
    /** Directories already in use, offered as a starting point like the start
     *  dialog's own list. */
    recentDirs: string[];
  }

  let { sessions, selected, onselect, recentDirs }: Props = $props();

  /** The form at the top. Open for a new job, or on one existing job to edit
   *  what the user typed into it. */
  let editing = $state<string | null>(null);
  let open = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let draft = $state<Draft>(blank());
  /** Clearing is asked about first: it is the one control here that takes away
   *  work the user typed, all of it, and a misclick beside "Add job" would
   *  otherwise cost the whole list. */
  let clearing = $state(false);

  function blank(): Draft {
    return {
      cwd: prefs.savedDirs[0] ?? recentDirs[0] ?? "",
      prompt: "",
      model: prefs.newSession.model,
      effort: prefs.newSession.effort,
      dependsOn: "",
    };
  }

  const dirs = $derived([
    ...prefs.savedDirs,
    ...recentDirs.filter((d) => !prefs.savedDirs.includes(d)),
  ]);

  /** The jobs this one may be made to wait for. While adding there is no job
   *  yet, so nothing can close a loop and everything is offered. */
  const waitable = $derived(candidates(queue.jobs, editing ?? ""));

  const byId = $derived(new Map(queue.jobs.map((job) => [job.id, job])));
  /** A running job's session, matched the way the host matches it: the id it
   *  recorded is a background job id, which is the row's `jobId`. */
  const sessionFor = $derived.by(() => {
    const live = new Map<string, Session>();
    for (const s of sessions) {
      live.set(s.sessionId, s);
      if (s.jobId) live.set(s.jobId, s);
    }
    return live;
  });

  function startAdd() {
    editing = null;
    draft = blank();
    open = true;
    error = null;
  }

  function startEdit(job: Job) {
    editing = job.id;
    draft = {
      cwd: job.cwd,
      prompt: job.prompt,
      model: job.model ?? "",
      effort: job.effort ?? "",
      dependsOn: job.dependsOn ?? "",
    };
    open = true;
    error = null;
  }

  function close() {
    open = false;
    editing = null;
    error = null;
  }

  async function submit() {
    if (!draft.cwd.trim()) {
      error = t("queue.needsCwd");
      return;
    }
    if (!draft.prompt.trim()) {
      error = t("queue.needsPrompt");
      return;
    }
    busy = true;
    error = null;
    try {
      if (editing) await editJob(editing, draft);
      else await addJob(draft);
      close();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  /** The one place a failed call to the host is reported: every control here
   *  sends the whole worklist and redraws what came back, so a failure means
   *  nothing moved. */
  async function guard(work: Promise<void>) {
    try {
      await work;
      error = null;
    } catch (e) {
      error = String(e);
    }
  }

  /** Asked once unless the user has said not to. Emptying the queue is
   *  destructive but recoverable by hand, which is exactly the kind of
   *  question worth being able to switch off. */
  function requestClear() {
    if (confirmSkipped("queue.clear")) void clearAll();
    else clearing = true;
  }

  async function clearAll() {
    clearing = false;
    await guard(clearJobs());
  }

  /** The leaf of a path, which is what the job is about. The full path is the
   *  row's tooltip. */
  function leaf(cwd: string): string {
    const parts = cwd.trim().replace(/[/\\]+$/, "").split(/[/\\]/);
    return parts[parts.length - 1] || cwd;
  }

  const GLYPH: Record<Job["status"], string> = {
    pending: "·",
    running: "●",
    done: "✓",
    failed: "✕",
    cancelled: "⊘",
  };

  /** One line about where the job stands. A pending job that waits for one
   *  that can no longer finish is the case worth spelling out: it will sit
   *  there for ever, and the row is the only explanation it gets. */
  function says(job: Job): string {
    if (job.status === "pending") {
      if (!job.dependsOn) return t("queue.waiting");
      const dep = byId.get(job.dependsOn);
      if (!dep) return t("queue.afterMissing");
      if (dep.status === "done") return t("queue.waiting");
      if (isOver(dep.status)) return t("queue.afterStuck");
      return t("queue.after", { what: label(dep) });
    }
    if (job.status === "running") {
      const live = job.sessionId ? sessionFor.get(job.sessionId) : undefined;
      if (live) return t(`state.${live.state}`);
      return job.sessionId ? t("queue.sessionGone") : t("queue.opening");
    }
    const when = job.endedAt ? relativeTime(job.endedAt) : "";
    if (job.status === "done") return t("queue.done", { when });
    if (job.status === "cancelled") return t("queue.cancelled", { when });
    return t("queue.failed", { when });
  }

  /** What a job is called in a sentence: the opening of its prompt. */
  function label(job: Job): string {
    const line = job.prompt.replace(/\s+/g, " ").trim();
    return line.length > 40 ? `${line.slice(0, 40)}…` : line || leaf(job.cwd);
  }
</script>

<div class="bar">
  <button class="chip" onclick={() => (open ? close() : startAdd())}>
    {open ? t("queue.close") : t("queue.add")}
  </button>
  <button
    class="chip"
    title={t("queue.clearHint")}
    disabled={!queue.jobs.length}
    onclick={requestClear}>{t("queue.clear")}</button
  >
  <span class="spacer"></span>
  <span class="count" title={t("queue.limitHint")}>
    {t("queue.limit", { n: prefs.queue.concurrency })}
  </span>
</div>

{#if open}
  <div class="form">
    <label>
      <span>{t("queue.cwd")}</span>
      <span class="cwd">
        <input bind:value={draft.cwd} spellcheck="false" list="queue-dirs" />
        <datalist id="queue-dirs">
          {#each dirs as dir (dir)}
            <option value={dir}></option>
          {/each}
        </datalist>
        <button
          class="browse"
          onclick={async () => {
            const picked = await pickDirectory(draft.cwd);
            if (picked) draft.cwd = picked;
          }}>{t("new.browse")}</button
        >
      </span>
    </label>
    <label>
      <span>{t("queue.prompt")}</span>
      <textarea
        bind:value={draft.prompt}
        rows="3"
        placeholder={t("queue.promptPlaceholder")}
      ></textarea>
    </label>
    <div class="pair">
      <label>
        <span>{t("new.model")}</span>
        <select bind:value={draft.model}>
          <option value="">{t("new.default")}</option>
          {#each MODEL_CHOICES as choice (choice.value)}
            <option value={choice.value}>{choice.label}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>{t("new.effort")}</span>
        <select bind:value={draft.effort}>
          <option value="">{t("new.default")}</option>
          {#each EFFORT_CHOICES as choice (choice.value)}
            <option value={choice.value}>{choice.label}</option>
          {/each}
        </select>
      </label>
    </div>
    <label>
      <span>{t("queue.dependsOn")} <em>{t("new.optional")}</em></span>
      <select bind:value={draft.dependsOn}>
        <option value="">{t("queue.dependsNone")}</option>
        {#each waitable as job (job.id)}
          <option value={job.id}>{label(job)}</option>
        {/each}
      </select>
    </label>
    {#if error}<p class="error">{error}</p>{/if}
    <div class="row">
      <button onclick={close}>{t("new.cancel")}</button>
      <button class="go" disabled={busy} onclick={submit}>
        {editing ? t("queue.saveEdit") : t("queue.addJob")}
      </button>
    </div>
  </div>
{:else if error}
  <p class="error standalone">{error}</p>
{/if}

{#if clearing}
  <Confirm
    title={t("queue.clearTitle")}
    body={t("queue.clearBody")}
    confirmLabel={t("queue.clearConfirm")}
    remember="queue.clear"
    onconfirm={clearAll}
    oncancel={() => (clearing = false)}
  />
{/if}

<div class="list">
  {#if !queue.jobs.length}
    <p class="empty">
      {t("queue.empty")}
      <span class="hint">{t("queue.emptyHint")}</span>
    </p>
  {:else}
    {#each queue.jobs as job, i (job.id)}
      {@const live = job.sessionId ? sessionFor.get(job.sessionId) : undefined}
      <div class="job" class:over={isOver(job.status)}>
        <span class="glyph {job.status}" title={t(`queue.status.${job.status}`)}
          >{GLYPH[job.status]}</span
        >
        <div class="what">
          <div class="top">
            {#if live}
              <button class="who" onclick={() => onselect(live.sessionId)}>
                {live.name}
              </button>
            {:else}
              <span class="who plain" title={job.cwd}>{leaf(job.cwd)}</span>
            {/if}
            <span class="when">{says(job)}</span>
          </div>
          <div class="said" class:selected={live && selected === live.sessionId}>
            {label(job)}
          </div>
          {#if failures[job.id]}
            <div class="gone">{failures[job.id]}</div>
          {/if}
        </div>
        <div class="controls">
          {#if job.status === "pending"}
            <button
              class="icon"
              title={t("queue.up")}
              disabled={i === 0}
              onclick={() => guard(moveJob(job.id, -1))}>↑</button
            >
            <button
              class="icon"
              title={t("queue.down")}
              disabled={i === queue.jobs.length - 1}
              onclick={() => guard(moveJob(job.id, 1))}>↓</button
            >
            <button class="icon" title={t("queue.edit")} onclick={() => startEdit(job)}
              >✎</button
            >
          {/if}
          {#if isOver(job.status)}
            <button
              class="icon"
              title={t("queue.remove")}
              onclick={() => guard(removeJob(job.id))}>🗑</button
            >
          {:else}
            <button
              class="icon"
              title={t("queue.cancelHint")}
              onclick={() => guard(cancelJob(job.id))}>⊘</button
            >
          {/if}
        </div>
      </div>
    {/each}
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .spacer {
    flex: 1;
  }
  .count {
    font-size: 11px;
    color: var(--text-faint);
  }

  .chip {
    font: inherit;
    font-size: 11px;
    padding: 2px 7px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--text-dim);
    cursor: pointer;
  }
  .chip:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }
  .chip:disabled {
    opacity: 0.45;
    cursor: default;
  }

  /* The form sits above the list rather than over it: the order it is about to
     join is the thing worth still seeing while typing. */
  .form {
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }

  label {
    display: block;
    margin-bottom: 8px;
    font-size: 11px;
    color: var(--text-dim);
  }
  label span {
    display: block;
    margin-bottom: 3px;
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
    padding: 5px 7px;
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

  .cwd {
    display: flex;
    gap: 6px;
    margin: 0;
  }
  .browse {
    flex: none;
    font: inherit;
    font-size: 11px;
    padding: 0 8px;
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

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .row {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
  .row button {
    font: inherit;
    font-size: 12px;
    padding: 5px 10px;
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
    opacity: 0.45;
    cursor: default;
  }

  .error {
    margin: 0 0 8px;
    font-size: 11px;
    font-family: var(--font-mono);
    color: var(--danger);
    white-space: pre-wrap;
  }
  .error.standalone {
    margin: 8px 12px;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .empty {
    margin: 0;
    padding: 18px 12px;
    font-size: 12px;
    color: var(--text-dim);
  }
  .empty .hint {
    display: block;
    margin-top: 4px;
    font-size: 11px;
    color: var(--text-faint);
  }

  .job {
    display: flex;
    gap: 8px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--border);
  }
  /* A finished job is kept for reading, not for acting on: it recedes. */
  .job.over {
    opacity: 0.6;
  }

  .glyph {
    flex: none;
    width: 12px;
    text-align: center;
    font-size: 12px;
    line-height: 1.5;
    color: var(--state-idle);
  }
  .glyph.running {
    color: var(--state-working);
  }
  .glyph.failed {
    color: var(--danger);
  }
  .glyph.cancelled {
    color: var(--state-asleep);
  }

  .what {
    flex: 1;
    min-width: 0;
  }
  .top {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }
  .who {
    font: inherit;
    font-size: 12px;
    font-weight: 600;
    padding: 0;
    border: none;
    background: none;
    color: var(--text);
    cursor: pointer;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who:hover {
    text-decoration: underline;
  }
  .who.plain {
    cursor: default;
    font-weight: 600;
  }
  .when {
    margin-left: auto;
    flex: none;
    font-size: 11px;
    color: var(--text-faint);
  }
  .said {
    font-size: 11px;
    color: var(--text-dim);
    overflow-wrap: anywhere;
  }
  .said.selected {
    color: var(--text);
  }
  .gone {
    margin-top: 2px;
    font-size: 11px;
    font-family: var(--font-mono);
    color: var(--danger);
    overflow-wrap: anywhere;
  }

  .controls {
    flex: none;
    display: flex;
    align-items: flex-start;
    gap: 2px;
  }
  .icon {
    font: inherit;
    font-size: 11px;
    line-height: 1;
    padding: 3px 4px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--text-faint);
    cursor: pointer;
  }
  .icon:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }
</style>
