<script lang="ts">
  /** The diff panel: what the selected row's repository has changed.
   *
   *  The Git column says how much has changed; this says what. It follows the
   *  table's selection rather than having a selection of its own — the row is
   *  how you say which repository you mean, and two selections to keep in
   *  agreement would be one too many.
   *
   *  Two levels: the file list, re-read on a slow poll while the panel is
   *  open, and one file's unified diff, read when its name is clicked. The
   *  host caches the first and not the second, which is the same split.
   */
  import {
    CHANGE_MARKS,
    fetchFileDiff,
    fetchSummary,
    label,
    lines,
    totals,
    type DiffLine,
    type FileChange,
    type FileDiff,
  } from "./diff";
  import { t } from "./i18n";
  import { pickDirectory } from "./pick";
  import {
    DIFF_CONTEXT_MAX,
    prefs,
    setDiffContext,
    setDiffWrap,
  } from "./prefs.svelte";
  import type { Session } from "./types";

  interface Props {
    /** The selected row, or nothing when the table has no selection. */
    session: Session | null;
    /** The live fleet, so a directory other than the selected row's can be
     *  named by the session sitting in it. */
    sessions: Session[];
    /** Directories already in use, offered the way the start dialog offers
     *  them: somewhere to point the panel without typing a path. */
    recentDirs: string[];
  }

  let { session, sessions, recentDirs }: Props = $props();

  /** How often an open panel re-reads the file list. Slower than the table:
   *  the host's own cache will not answer faster than a couple of seconds
   *  anyway, and a diff is read rather than watched. */
  const POLL_MS = 3000;

  /** Which side: the working tree against the index, or the index against the
   *  last commit. Not a stored preference — it is a question about the moment,
   *  and a panel that opened on the staged side after a restart would be
   *  showing the wrong thing more often than the right one. */
  let staged = $state(false);

  let summary = $state<{ files: FileChange[]; truncated: boolean } | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);

  /** The file whose diff is shown, by path. Kept as a path rather than an
   *  index: the list is re-read under it, and an index would quietly come to
   *  mean a different file. */
  let openPath = $state<string | null>(null);
  let body = $state<FileDiff | null>(null);
  let bodyError = $state<string | null>(null);
  let bodyLoading = $state(false);

  /** Where the panel is looking. Empty means "follow the table" — the
   *  selected row's directory, which is what it has always done. Anything
   *  else is a directory the user pointed it at, and it stays put while the
   *  selection moves: comparing a branch against the row you are reading is
   *  the whole reason to pin one.
   *
   *  A session is not a thing to pin — a diff is about a directory, and the
   *  session only happens to be standing in it. So choosing a session in the
   *  list below pins its directory, which then outlives the session.
   *
   *  Not stored, for the same reason the side is not: a panel that reopened
   *  on last week's directory would be showing the wrong thing more often
   *  than the right one. */
  let pinned = $state("");

  /** The leaf of a path, which is what names an unpinned directory. */
  function leaf(dir: string): string {
    const parts = dir.trim().replace(/[/\\]+$/, "").split(/[/\\]/);
    return parts[parts.length - 1] || dir;
  }

  const cwd = $derived(pinned || session?.cwd || null);

  /** Session directories, one entry per directory: two sessions in the same
   *  tree have the same diff, and offering it twice would only ask the user
   *  to choose between identical answers. */
  const sessionDirs = $derived.by(() => {
    const seen = new Map<string, string>();
    for (const s of sessions) {
      if (!seen.has(s.cwd)) seen.set(s.cwd, s.name);
    }
    return [...seen].map(([dir, name]) => ({ dir, name }));
  });

  /** The rest: saved and recently used directories with no session in them,
   *  plus whatever was picked from disk — a pinned path that is in neither
   *  list still has to be in the list that shows what is pinned. */
  const otherDirs = $derived.by(() => {
    const taken = new Set(sessionDirs.map((s) => s.dir));
    const out: string[] = [];
    for (const dir of [...prefs.savedDirs, ...recentDirs, pinned]) {
      if (dir && !taken.has(dir)) {
        taken.add(dir);
        out.push(dir);
      }
    }
    return out;
  });

  /** What the directory is called while it has nothing to show. The session
   *  standing in it, if there is one; the folder's name otherwise. */
  const name = $derived(
    cwd
      ? (sessions.find((s) => s.cwd === cwd)?.name ?? leaf(cwd))
      : ""
  );

  async function browse() {
    const picked = await pickDirectory(cwd);
    if (picked) pinned = picked;
  }
  const files = $derived(summary?.files ?? []);
  const sums = $derived(totals(files));
  const shown = $derived<DiffLine[]>(body ? lines(body.text) : []);
  /** The widest line number decides the gutter, so the two columns do not
   *  shift as the diff scrolls. */
  const gutter = $derived(
    Math.max(2, ...shown.map((l) => String(l.old ?? l.new ?? "").length))
  );

  /** A new row, or the other side, is a new file list — and the file that was
   *  open belonged to the old one. */
  $effect(() => {
    const dir = cwd;
    const side = staged;
    openPath = null;
    body = null;
    bodyError = null;
    if (!dir) {
      summary = null;
      error = null;
      return;
    }
    let live = true;
    loading = true;
    const read = () =>
      fetchSummary(dir, side)
        .then((s) => {
          if (!live) return;
          summary = s;
          error = null;
        })
        .catch((e) => {
          if (!live) return;
          // The list already on screen is kept: a repository mid-commit can
          // fail one read and answer the next, and blanking the panel for
          // that would be the worse half of the trade.
          error = String(e);
        })
        .finally(() => live && (loading = false));
    read();
    const timer = setInterval(read, POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  });

  /** One file's diff, re-read when the file, the side or the context changes.
   *  Not polled: a body that reflowed under the reader every three seconds
   *  would be unreadable, and the file list's poll is what notices that
   *  something moved. */
  $effect(() => {
    const dir = cwd;
    const path = openPath;
    const side = staged;
    const context = prefs.diff.context;
    if (!dir || !path) {
      body = null;
      bodyError = null;
      return;
    }
    let live = true;
    bodyLoading = true;
    fetchFileDiff(dir, path, side, context)
      .then((d) => {
        if (!live) return;
        body = d;
        bodyError = null;
      })
      .catch((e) => {
        if (!live) return;
        body = null;
        bodyError = String(e);
      })
      .finally(() => live && (bodyLoading = false));
    return () => {
      live = false;
    };
  });

  /** Clicking the open file closes it, which is how the list gets its full
   *  height back without a second control. */
  function toggle(file: FileChange) {
    openPath = openPath === file.path ? null : file.path;
  }

  function nudgeContext(by: number) {
    setDiffContext(prefs.diff.context + by);
  }
</script>

<div class="side">
  <div class="tabs" role="tablist">
    <button
      class="chip"
      class:on={!staged}
      role="tab"
      aria-selected={!staged}
      title={t("diff.unstagedHint")}
      onclick={() => (staged = false)}>{t("diff.unstaged")}</button
    >
    <button
      class="chip"
      class:on={staged}
      role="tab"
      aria-selected={staged}
      title={t("diff.stagedHint")}
      onclick={() => (staged = true)}>{t("diff.staged")}</button
    >
  </div>
  <span class="spacer"></span>
  {#if files.length}
    <span class="counts">
      <span class="plus">+{sums.added}</span>
      <span class="minus">&minus;{sums.removed}</span>
    </span>
  {/if}
</div>

<!-- Where to look. The row is still the default answer, so the panel keeps
     working without anyone touching this; the list is for the times the
     answer is a different tree. -->
<div class="side src">
  <select
    class="where"
    aria-label={t("diff.whereHint")}
    title={cwd ?? t("diff.whereHint")}
    value={pinned}
    onchange={(e) => (pinned = e.currentTarget.value)}
  >
    <option value="">
      {session ? t("diff.follow", { name: session.name }) : t("diff.followNone")}
    </option>
    {#if sessionDirs.length}
      <optgroup label={t("diff.whereSessions")}>
        {#each sessionDirs as s (s.dir)}
          <option value={s.dir}>{s.name} — {leaf(s.dir)}</option>
        {/each}
      </optgroup>
    {/if}
    {#if otherDirs.length}
      <optgroup label={t("diff.whereDirs")}>
        {#each otherDirs as dir (dir)}
          <option value={dir}>{leaf(dir)}</option>
        {/each}
      </optgroup>
    {/if}
  </select>
  <button class="link" title={t("diff.browseHint")} onclick={browse}
    >{t("diff.browse")}</button
  >
  {#if pinned}
    <button class="link" title={t("diff.unpinHint")} onclick={() => (pinned = "")}
      >{t("diff.unpin")}</button
    >
  {/if}
</div>

{#if !cwd}
  <p class="empty">
    {t("diff.noSession")}
    <span class="hint">{t("diff.noSessionHint")}</span>
  </p>
{:else if error && !files.length}
  <p class="empty">{error}</p>
{:else if loading && !summary}
  <p class="empty">{t("history.loading")}</p>
{:else if !files.length}
  <p class="empty">
    {t("diff.clean", { name })}
    <span class="hint">{staged ? t("diff.cleanStaged") : t("diff.cleanTree")}</span>
  </p>
{:else}
  <div class="files" class:split={openPath !== null}>
    {#each files as file (file.path)}
      <button
        class="file"
        class:on={openPath === file.path}
        title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
        onclick={() => toggle(file)}
      >
        <span class="mark s-{file.status}">{CHANGE_MARKS[file.status]}</span>
        <span class="path">{label(file)}</span>
        {#if file.binary}
          <span class="binary">{t("diff.binary")}</span>
        {:else}
          <span class="n plus">{file.added ? `+${file.added}` : ""}</span>
          <span class="n minus">{file.removed ? `−${file.removed}` : ""}</span>
        {/if}
      </button>
    {/each}
    {#if summary?.truncated}
      <p class="cut">{t("diff.tooManyFiles")}</p>
    {/if}
  </div>

  {#if openPath !== null}
    <div class="bodyhead">
      <span class="name" title={openPath}>{openPath}</span>
      <span class="spacer"></span>
      <!-- The context stepper and the wrap switch are about reading the
           diff, so they live with the diff rather than in Settings. -->
      <span class="stepper" title={t("diff.contextHint")}>
        <button
          class="link"
          disabled={prefs.diff.context <= 0}
          onclick={() => nudgeContext(-1)}>−</button
        >
        <span class="ctx">{t("diff.context", { n: prefs.diff.context })}</span>
        <button
          class="link"
          disabled={prefs.diff.context >= DIFF_CONTEXT_MAX}
          onclick={() => nudgeContext(1)}>+</button
        >
      </span>
      <button
        class="link"
        class:on={prefs.diff.wrap}
        aria-pressed={prefs.diff.wrap}
        title={t("diff.wrapHint")}
        onclick={() => setDiffWrap(!prefs.diff.wrap)}>{t("diff.wrap")}</button
      >
    </div>

    <div class="body" class:wrap={prefs.diff.wrap}>
      {#if bodyError}
        <p class="empty">{bodyError}</p>
      {:else if bodyLoading && !body}
        <p class="empty">{t("history.loading")}</p>
      {:else if body?.binary}
        <p class="empty">{t("diff.binaryBody")}</p>
      {:else if !shown.length}
        <p class="empty">{t("diff.emptyBody")}</p>
      {:else}
        {#each shown as line, i (i)}
          <div class="line l-{line.kind}">
            <span class="num" style="width: {gutter}ch">{line.old ?? ""}</span>
            <span class="num" style="width: {gutter}ch">{line.new ?? ""}</span>
            <span class="sign"
              >{line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}</span
            >
            <span class="text">{line.text}</span>
          </div>
        {/each}
        {#if body?.truncated}
          <p class="cut">{t("diff.tooLong")}</p>
        {/if}
      {/if}
    </div>
  {/if}
{/if}

<style>
  .side {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .spacer {
    flex: 1;
  }

  .chip {
    font: inherit;
    font-size: 11px;
    padding: 2px 8px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .chip:hover {
    background: var(--bg-hover);
  }
  .chip.on {
    border-color: var(--accent);
    color: var(--text);
  }

  /* The source row sits under the sides and reads as a caption rather than a
     second set of controls: it is answered once and then left alone. */
  .src {
    padding: 6px 12px;
    font-size: 11px;
    color: var(--text-dim);
  }
  .where {
    font: inherit;
    flex: 1;
    min-width: 0;
    padding: 2px 4px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 4px;
  }

  .counts {
    font-family: var(--font-mono);
    font-size: 11px;
    display: flex;
    gap: 6px;
  }
  .plus {
    color: var(--diff-add-text);
  }
  .minus {
    color: var(--diff-del-text);
  }

  /* With a file open the list keeps a third of the room and scrolls; with
     none open it has the drawer to itself. */
  .files {
    overflow-y: auto;
    flex: 1;
    min-height: 0;
  }
  .files.split {
    flex: none;
    max-height: 33%;
    border-bottom: 1px solid var(--border);
  }

  .file {
    font: inherit;
    width: 100%;
    display: flex;
    align-items: baseline;
    gap: 6px;
    padding: 4px 12px;
    background: none;
    border: none;
    border-bottom: 1px solid var(--border);
    color: var(--text);
    cursor: pointer;
    text-align: left;
  }
  .file:hover {
    background: var(--bg-hover);
  }
  .file.on {
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .mark {
    font-family: var(--font-mono);
    width: 1.2em;
    flex: none;
    text-align: center;
    color: var(--text-faint);
  }
  /* The statuses worth a colour: something arrived, something left, and
     something is in conflict. The rest stay quiet. */
  .mark.s-added,
  .mark.s-untracked {
    color: var(--diff-add-text);
  }
  .mark.s-deleted {
    color: var(--diff-del-text);
  }
  .mark.s-unmerged {
    color: var(--danger);
  }

  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    /* The end of a path says more than its beginning. */
    direction: rtl;
    text-align: left;
  }
  .n {
    font-family: var(--font-mono);
    font-size: 11px;
    flex: none;
  }
  .binary {
    font-size: 11px;
    color: var(--text-faint);
    flex: none;
  }

  .bodyhead {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
    font-size: 11px;
    color: var(--text-dim);
  }
  .name {
    font-family: var(--font-mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .stepper {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }
  .ctx {
    font-variant-numeric: tabular-nums;
  }

  .link {
    font: inherit;
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    padding: 1px 4px;
    border-radius: 4px;
  }
  .link:hover:not(:disabled) {
    color: var(--text);
    background: var(--bg-hover);
  }
  .link:disabled {
    color: var(--text-faint);
    cursor: default;
  }
  .link.on {
    color: var(--text);
    border-bottom: 1px solid var(--accent);
  }

  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    font-family: var(--font-mono);
    font-size: 11px;
    /* Long lines scroll by default: wrapping loses the column alignment that
       makes a diff readable at all. */
    white-space: pre;
  }
  .body.wrap {
    white-space: pre-wrap;
  }

  .line {
    display: flex;
    gap: 6px;
    padding: 0 8px;
  }
  .num {
    flex: none;
    text-align: right;
    color: var(--text-faint);
    user-select: none;
  }
  .sign {
    flex: none;
    width: 1ch;
    user-select: none;
  }
  .text {
    /* `pre` is inherited; `min-width: 0` would clip rather than scroll. */
    flex: 1;
    overflow-wrap: inherit;
  }
  .body.wrap .text {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .l-add {
    background: var(--diff-add-bg);
  }
  .l-add .sign,
  .l-add .text {
    color: var(--diff-add-text);
  }
  .l-del {
    background: var(--diff-del-bg);
  }
  .l-del .sign,
  .l-del .text {
    color: var(--diff-del-text);
  }
  .l-hunk {
    color: var(--accent);
    background: var(--bg-hover);
  }
  .l-meta,
  .l-header,
  .l-marker {
    color: var(--text-faint);
  }

  .empty {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 16px 12px;
    color: var(--text-dim);
  }
  .hint {
    font-size: 11px;
    color: var(--text-faint);
  }
  .cut {
    margin: 0;
    padding: 8px 12px;
    font-size: 11px;
    color: var(--text-faint);
  }
</style>
