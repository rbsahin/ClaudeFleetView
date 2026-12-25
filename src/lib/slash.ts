// The `/` menu, as text.
//
// The host finds out what the commands are; this decides when the menu is
// open, which entries a half-typed name matches, and what the box holds once
// one is picked. All of it is pure, because all of it is the part that is
// wrong in ways a screenshot cannot show: a menu that opens mid-sentence, a
// filter that hides the command you are plainly typing.

export type SlashSource = "builtin" | "project" | "user" | "skill" | "plugin";

export interface SlashCommand {
  /** Without the leading slash, as it is typed: `review`, `frontend:build`. */
  name: string;
  description: string | null;
  source: SlashSource;
}

/** The name being typed, or `null` when nothing is.
 *
 *  A slash command is the whole of the first token or it is not a command at
 *  all — `see /tmp/x` is a sentence, and a menu that opened on it would be a
 *  menu that opens on half the messages anyone writes. So the menu is open
 *  only while the caret sits inside a leading slash token: the draft starts
 *  with `/`, and everything from there to the caret is still name. */
export function slashQuery(draft: string, caret: number): string | null {
  const before = draft.slice(0, Math.max(0, caret));
  const match = /^\/([A-Za-z0-9:._-]*)$/.exec(before);
  return match ? match[1] : null;
}

/** How many rows the menu will show. Past this the filter is doing the work,
 *  not the list. */
const SHOWN = 40;

/** How much has to be typed before a description counts as a match. */
const DESC_FROM = 3;

/** The commands a half-typed name matches, best first.
 *
 *  Four tiers, which is what makes a short query useful: the name's own start,
 *  then the start of the part after a `:` — a plugin's commands are all
 *  `plugin:something`, and nobody types the plugin to find them — then
 *  anywhere in the name, then the description, so `/charts` can still find a
 *  skill called `dataviz`. Within a tier the given order is kept, which is the
 *  host's: built-ins first, then each group alphabetically.
 *
 *  The description tier waits for a real word. One or two letters appear in
 *  every sentence ever written, and a tier that matched them would answer the
 *  first keystroke with the whole list again, in a worse order. */
export function matchCommands(
  all: SlashCommand[],
  query: string,
  limit: number = SHOWN,
): SlashCommand[] {
  const q = query.trim().toLowerCase();
  if (!q) return all.slice(0, limit);

  const tiers: SlashCommand[][] = [[], [], [], []];
  for (const command of all) {
    const name = command.name.toLowerCase();
    const leaf = name.slice(name.lastIndexOf(":") + 1);
    if (name.startsWith(q)) tiers[0].push(command);
    else if (leaf.startsWith(q)) tiers[1].push(command);
    else if (name.includes(q)) tiers[2].push(command);
    else if (
      q.length >= DESC_FROM &&
      (command.description ?? "").toLowerCase().includes(q)
    )
      tiers[3].push(command);
  }
  return tiers.flat().slice(0, limit);
}

/** The draft with the half-typed name replaced by the one that was picked.
 *
 *  A trailing space, because a command that takes an argument is the common
 *  case and a command that does not is unharmed by one: return sends it
 *  either way. */
export function applyPick(
  draft: string,
  caret: number,
  name: string,
): { text: string; caret: number } {
  const at = Math.max(0, Math.min(caret, draft.length));
  const typed = `/${name} `;
  return { text: typed + draft.slice(at), caret: typed.length };
}
