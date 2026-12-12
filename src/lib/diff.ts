/** The diff panel's data: a file list, and one file's unified diff as lines.
 *
 *  The host parses git's machine-readable output (`diff.rs`); what is left is
 *  the part that is about reading. Three things happen here:
 *
 *  * **Trust nothing.** The payload crosses a version boundary — an installed
 *    host and a reloaded panel are not built together — so an entry that is
 *    not shaped like a file change is dropped and the rest of the list is
 *    still drawn. A status this build has never heard of becomes `unknown`
 *    rather than removing the file: the file did change.
 *  * **Classify every line.** A unified diff is text; a reader needs to know
 *    which lines are additions, which are context, and which are git's own
 *    chatter. One pass, no regular expressions over the whole body.
 *  * **Say where you are.** A hunk header carries the line numbers; carrying
 *    them down the hunk is what lets the gutter show them.
 *
 *  No syntax highlighting, by choice: it would mean a lexer per language and
 *  a second colour system, for a panel whose job is to show *what changed*.
 */

import { call } from "./rpc";

/** Every status the host can send, as its serialised tag. */
export const CHANGE_KINDS = [
  "added",
  "modified",
  "deleted",
  "renamed",
  "copied",
  "typeChanged",
  "unmerged",
  "untracked",
  "unknown",
] as const;

export type ChangeKind = (typeof CHANGE_KINDS)[number];

/** One changed path, as the host serialises it. */
export type FileChange = {
  path: string;
  oldPath: string | null;
  status: ChangeKind;
  added: number;
  removed: number;
  binary: boolean;
};

export type DiffSummary = {
  files: FileChange[];
  /** The list was cut: the tree has more changed files than the host will
   *  send. Said out loud in the panel — a list that stops silently reads as
   *  "that is all of it". */
  truncated: boolean;
};

export type FileDiff = {
  text: string;
  truncated: boolean;
  binary: boolean;
};

/** The one-letter mark shown next to a path. Short on purpose: the file list
 *  is narrow, and the status is also in the row's title. */
export const CHANGE_MARKS: Record<ChangeKind, string> = {
  added: "A",
  modified: "M",
  deleted: "D",
  renamed: "R",
  copied: "C",
  typeChanged: "T",
  unmerged: "U",
  untracked: "?",
  unknown: "·",
};

function isChangeKind(v: unknown): v is ChangeKind {
  return typeof v === "string" && (CHANGE_KINDS as readonly string[]).includes(v);
}

function count(v: unknown): number {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.round(v) : 0;
}

/** Reads a `DiffSummary` off the wire, dropping what is not a file change.
 *
 *  A missing `files` array is an empty list rather than a thrown error: the
 *  panel's answer to "nothing came back" and to "nothing has changed" is the
 *  same screen. */
export function parseSummary(raw: unknown): DiffSummary {
  const o = raw as { files?: unknown; truncated?: unknown } | null;
  const list = Array.isArray(o?.files) ? o.files : [];
  const files: FileChange[] = [];
  for (const entry of list) {
    const e = entry as Record<string, unknown> | null;
    // A row with no path is the one thing that cannot be drawn or clicked.
    if (!e || typeof e.path !== "string" || !e.path) continue;
    files.push({
      path: e.path,
      oldPath: typeof e.oldPath === "string" && e.oldPath ? e.oldPath : null,
      status: isChangeKind(e.status) ? e.status : "unknown",
      added: count(e.added),
      removed: count(e.removed),
      binary: e.binary === true,
    });
  }
  return { files, truncated: o?.truncated === true };
}

export function parseFileDiff(raw: unknown): FileDiff {
  const o = raw as { text?: unknown; truncated?: unknown; binary?: unknown } | null;
  return {
    text: typeof o?.text === "string" ? o.text : "",
    truncated: o?.truncated === true,
    binary: o?.binary === true,
  };
}

/** Added and removed lines across a file list, for the header. */
export function totals(files: FileChange[]): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const f of files) {
    added += f.added;
    removed += f.removed;
  }
  return { added, removed };
}

/** What a path is called in the list: `old → new` for a rename, and the
 *  directory left off the front when it is shared with the old name, because
 *  the interesting half of a rename is usually the end of it. */
export function label(file: FileChange): string {
  if (!file.oldPath) return file.path;
  const from = file.oldPath.split("/");
  const to = file.path.split("/");
  // Peel off the directories the two names share: `src/a/x.rs → src/b/x.rs`
  // reads as `a/x.rs → b/x.rs`, and a plain rename inside one directory as
  // `old.rs → new.rs`.
  let shared = 0;
  while (shared < from.length - 1 && shared < to.length - 1 && from[shared] === to[shared]) {
    shared += 1;
  }
  return `${from.slice(shared).join("/")} → ${to.slice(shared).join("/")}`;
}

/** The kinds of line a unified diff is made of.
 *
 *  `meta` is everything git says about the file rather than its contents —
 *  the `diff --git` line, modes, blob ids, `Binary files … differ`. `marker`
 *  is git's own note that a line is missing its newline. */
export type LineKind = "meta" | "header" | "hunk" | "add" | "del" | "context" | "marker";

export type DiffLine = {
  kind: LineKind;
  /** The line without its leading `+`, `-` or space. A hunk header and the
   *  meta lines keep their text as it came. */
  text: string;
  /** Line numbers in the old and new file, where there is one. */
  old: number | null;
  new: number | null;
};

/** Reads the numbers out of `@@ -12,7 +12,9 @@ fn main()`.
 *
 *  A count of 1 may be left out (`@@ -1 +1 @@`), and the trailing section
 *  heading is anything at all, including more `@@`. */
export function parseHunk(line: string): { old: number; new: number } | null {
  const at = line.indexOf("@@", 2);
  if (!line.startsWith("@@ ") || at < 0) return null;
  const parts = line.slice(2, at).trim().split(" ");
  const from = parts.find((p) => p.startsWith("-"));
  const to = parts.find((p) => p.startsWith("+"));
  if (!from || !to) return null;
  const start = (s: string) => Number.parseInt(s.slice(1).split(",")[0] ?? "", 10);
  const oldAt = start(from);
  const newAt = start(to);
  if (!Number.isFinite(oldAt) || !Number.isFinite(newAt)) return null;
  return { old: oldAt, new: newAt };
}

/** Classifies a unified diff line by line, carrying the hunk's line numbers
 *  down the hunk.
 *
 *  Order matters in one place: `+++` and `---` are the file headers and must
 *  be read before `+` and `-`, which would otherwise claim them as an
 *  addition and a deletion of something. A `+` or `-` outside any hunk is
 *  treated the same way as inside one, but numbered `null`: it is text git
 *  wrote, and inventing a line number for it would be worse than showing
 *  none. */
export function lines(text: string): DiffLine[] {
  const out: DiffLine[] = [];
  if (!text) return out;
  let oldAt: number | null = null;
  let newAt: number | null = null;
  // `split` on \n and dropping one trailing empty keeps a diff that ends with
  // a newline from growing a blank last row. \r is stripped: on Windows the
  // file's own line endings arrive inside the diff.
  const raw = text.split("\n");
  if (raw.length && raw[raw.length - 1] === "") raw.pop();

  for (const r of raw) {
    const line = r.endsWith("\r") ? r.slice(0, -1) : r;
    if (line.startsWith("@@")) {
      const at = parseHunk(line);
      oldAt = at?.old ?? null;
      newAt = at?.new ?? null;
      out.push({ kind: "hunk", text: line, old: null, new: null });
    } else if (line.startsWith("+++") || line.startsWith("---")) {
      out.push({ kind: "header", text: line, old: null, new: null });
    } else if (line.startsWith("+")) {
      out.push({ kind: "add", text: line.slice(1), old: null, new: newAt });
      if (newAt !== null) newAt += 1;
    } else if (line.startsWith("-")) {
      out.push({ kind: "del", text: line.slice(1), old: oldAt, new: null });
      if (oldAt !== null) oldAt += 1;
    } else if (line.startsWith("\\")) {
      // `\ No newline at end of file`: about the line above, not a line of
      // its own, so it advances nothing.
      out.push({ kind: "marker", text: line.slice(1).trim(), old: null, new: null });
    } else if (line.startsWith(" ")) {
      out.push({ kind: "context", text: line.slice(1), old: oldAt, new: newAt });
      if (oldAt !== null) oldAt += 1;
      if (newAt !== null) newAt += 1;
    } else if (oldAt === null && newAt === null) {
      // Before the first hunk: `diff --git`, `index`, `new file mode`,
      // `Binary files … differ`.
      out.push({ kind: "meta", text: line, old: null, new: null });
    } else {
      // An empty line inside a hunk. git writes context as a space and a
      // line, but a lone newline has been seen from enough tools that it is
      // read as empty context rather than dropped.
      out.push({ kind: "context", text: line, old: oldAt, new: newAt });
      if (oldAt !== null) oldAt += 1;
      if (newAt !== null) newAt += 1;
    }
  }
  return out;
}

/** The file list for one side of a session's repository. */
export async function fetchSummary(cwd: string, staged: boolean): Promise<DiffSummary> {
  return parseSummary(await call<unknown>("session_diff", { cwd, staged }));
}

export async function fetchFileDiff(
  cwd: string,
  path: string,
  staged: boolean,
  context: number
): Promise<FileDiff> {
  return parseFileDiff(await call<unknown>("file_diff", { cwd, path, staged, context }));
}
