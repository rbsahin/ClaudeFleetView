// Keeping a long job moving across phases.
//
// A session that finishes a phase stops and waits. For work that is laid out
// as "do this, then clear and carry on", that pause is the only thing between
// FleetView and the next phase — so an armed session gets `/clear` and the
// continuation prompt typed into it, through the same pty the terminal pane
// uses. Nothing is asked of a model to decide this: it fires on the session's
// own idle state, after it has settled.
//
// What gets typed is the session's own handoff where it wrote one — the
// protocol in `protocol.ts` asks it to, precisely because `/clear` erases the
// context that would otherwise make "carry on" meaningless. The prompt
// configured in the dialog is the fallback for a session that stopped without
// leaving one.
//
// A send is not the default. The loop fires on a handoff and on nothing
// else; a session that stopped for any other reason — a question in plain
// prose, a half-finished thought, a phase it did not write up — gets at most
// one fallback prompt before the loop lets go of it. The failure this guards
// against is the loud one: a question, cleared away unread, asked again by a
// session with no memory, for ever.
//
// So: a round count that only ever goes down, a cooldown between sends, a
// hard stop whenever the session wants a person, a cap on fallbacks, and the
// session's own end-of-work marker.

import { persist, prefs } from "./prefs.svelte";
import { call } from "./rpc";
import { looksLikeQuestion } from "./question";
import { PRIME_PROTOCOL, withProtocol } from "./protocol";
import type { Session } from "./types";

/** How long a session must sit idle before it counts as "finished a phase"
 *  rather than "between two tool calls". */
const SETTLE_MS = 8_000;

/** No second send inside this window, whatever the state says. */
const COOLDOWN_MS = 30_000;

/** The attached session needs a moment to draw before it reads a keystroke. */
const ATTACH_MS = 2_500;

/** And a moment between the two lines, so `/clear` has taken effect before
 *  the prompt lands. `/clear` tears the TUI down and redraws it from an empty
 *  transcript; a paste that arrives during that is dropped on the floor, with
 *  the Enter that follows landing on an empty box. That is the failure the
 *  loop was losing rounds to, so the wait is generous. */
const BETWEEN_MS = 4_000;

/** How long to give a sent prompt to show up in the session's own transcript
 *  before concluding the paste was lost and typing it again. The clear has
 *  already happened by then, so a retry is the prompt alone. */
const VERIFY_MS = 20_000;

/** Including the first, so one lost paste is recovered and a session that
 *  swallows everything is not typed at for ever. */
const SEND_TRIES = 3;

/** How long after a send the loop still counts as holding the session, armed
 *  or not. The last round disarms the moment it is sent, and auto-sleep can
 *  be set to fire the instant a session reads as idle — which it still does
 *  for the second or so between the Enter and the session picking it up. */
const HOLD_MS = VERIFY_MS;

/** A long line arrives at the session in one burst, and the session reads a
 *  burst as a paste: the carriage return at the end of it becomes a newline
 *  in the input box instead of submitting. So the handoff is wrapped in the
 *  terminal's own paste markers — which say plainly where it ends — and the
 *  Enter follows as a keystroke of its own, after the box has settled. */
const SUBMIT_MS = 900;
const PASTE_OPEN = "\u001b[200~";
const PASTE_CLOSE = "\u001b[201~";

/** Ctrl-U. Whatever a half-finished earlier attempt left in the input box
 *  would otherwise sit in front of what is typed next. */
const CLEAR_LINE = "\u0015";

/** The pty is headless here — nothing renders it — but the session still
 *  wraps its output to it, so it gets a size a terminal would have. */
const COLS = 120;
const ROWS = 30;

export interface Armed {
  /** Typed after the clear. One line: a newline would submit it early. */
  prompt: string;
  /** Rounds still to run; zero disarms. Null is the user's explicit "until I
   *  stop it": nothing counts down, and only the row's marker ends it. */
  left: number | null;
}

const sending = new Set<string>();
const lastSent = new Map<string, number>();
/** The last handoff typed into each session, keyed by the session id rather
 *  than the job: a session that stops again with the same text inside the
 *  same transcript has not written a new one — the row is simply still
 *  showing the old message — but one that writes the same brief again after a
 *  clear has. The second is a real round, and keying this on the job swallowed
 *  it: a phase that ends the same way twice ("tell me the time, then wait")
 *  stopped the loop dead on its third round. */
const lastHandoff = new Map<string, string>();
/** Consecutive sends that had no handoff behind them, per session. */
const fallbacks = new Map<string, number>();
/** A prompt that has been typed but has not yet been seen in the session's
 *  transcript. Kept so it can be typed again: the clear that preceded it
 *  erased the handoff it came from, so nothing else remembers the text. */
const pending = new Map<string, { text: string; tries: number }>();

/** How many of those a session gets before the loop stops carrying it. One:
 *  a session that stops twice without writing a handoff is not following the
 *  protocol, and typing the same generic line at it again will not help. */
const FALLBACK_LIMIT = 1;

export function arm(
  sessionId: string,
  prompt: string,
  rounds: number | null
): void {
  // An empty fallback is a choice, not a mistake: it means "carry this on
  // only while it keeps writing handoffs".
  const text = prompt.replace(/\s+/g, " ").trim();
  if (rounds !== null && rounds <= 0) return;
  prefs.autoContinue[sessionId] = {
    prompt: text,
    left: rounds === null ? null : Math.round(rounds),
  };
  persist();
}

/** Arming a session that is already running — the case the dialog at startup
 *  cannot cover, because the decision to keep a long job moving is usually
 *  made after watching it for a while.
 *
 *  A session started without auto-continue has never been told the protocol,
 *  so the loop would sit waiting for a handoff it has no reason to write. The
 *  arming therefore types the protocol into the live session once, as an
 *  ordinary prompt and with no `/clear` in front of it: whatever the session
 *  is in the middle of survives, and the rules land on top of it. A session
 *  that is still working reads it when it next takes input. */
export async function armRunning(
  s: { jobId: string | null; sessionId: string; cwd: string },
  prompt: string,
  rounds: number | null
): Promise<void> {
  const key = keyOf(s);
  arm(key, prompt, rounds);
  // Without a job id there is nothing to attach to; the entry stays armed,
  // and the loop will pick the session up if it ever reports one.
  if (!prefs.autoContinue[key] || !s.jobId) return;
  // Held for the same reason a round is: this is a keystroke into the
  // session, and nothing else may sleep it or type at it meanwhile.
  sending.add(key);
  lastSent.set(key, Date.now());
  try {
    const opened = await call<boolean>("terminal_open", {
      key,
      target: s.jobId,
      cwd: s.cwd,
      cols: COLS,
      rows: ROWS,
    });
    if (opened) await wait(ATTACH_MS);
    await submit(key, PRIME_PROTOCOL);
  } catch {
    // Left armed: the user asked for it, and a session that never got the
    // protocol simply writes no handoff — which the fallback budget covers.
  } finally {
    // The cooldown starts here, so the prime is not followed a second later
    // by a fallback prompt into the same box.
    lastSent.set(key, Date.now());
    sending.delete(key);
  }
}

export function disarm(sessionId: string): void {
  forget(sessionId);
  if (!prefs.autoContinue[sessionId]) return;
  delete prefs.autoContinue[sessionId];
  persist();
}

/** Everything this module remembers about a session, dropped in one place:
 *  the maps outlive the armed entry otherwise, and a job id can come back. */
function forget(key: string): void {
  fallbacks.delete(key);
  pending.delete(key);
  lastSent.delete(key);
}

export function armed(sessionId: string): Armed | null {
  return prefs.autoContinue[sessionId] ?? null;
}

/** What an armed session is filed under. Not the session id: `/clear` starts
 *  a new transcript, and the row's session id changes with it — keying on
 *  that lost the arming at the first clear, which is the only moment it
 *  matters. The job id is the session itself and survives. */
export function keyOf(s: { jobId: string | null; sessionId: string }): string {
  // Sleep is the exception the job id does not survive: a slept row reports
  // none at all, and a woken one comes back with a new one. Both would read
  // as a different session and lose the arming — the first by filing it under
  // the session id, the second by looking it up under an id nothing is stored
  // against. So the key a session was last armed under is remembered, and it
  // wins for as long as that entry exists.
  const prior = seenAs.get(s.sessionId);
  if (prior && prefs.autoContinue[prior]) return prior;
  const key = s.jobId ?? s.sessionId;
  seenAs.set(s.sessionId, key);
  return key;
}

/** The key each session id was last seen under. Only sleep and a respawn
 *  change a job id, so this is normally the job id itself. */
const seenAs = new Map<string, string>();

/** Whether the loop still has business with a row, whatever the armed entry
 *  says. Auto-sleep asks before putting a session down: the round it is in
 *  the middle of, or the prompt it was handed a moment ago, must not be slept
 *  away unread. */
export function holding(
  s: { jobId: string | null; sessionId: string },
  at = Date.now()
): boolean {
  const key = keyOf(s);
  if (sending.has(key)) return true;
  const sent = lastSent.get(key);
  return sent !== undefined && at - sent < HOLD_MS;
}

/** Called with every session list that arrives: that is the only clock this
 *  needs, and it is the same list the table draws. */
export function tick(sessions: Session[], at = Date.now()): void {
  // Both ids, not just the key: a slept row has no job id, and the entry it
  // was armed under is not dead just because the row cannot name it.
  const live = new Set(sessions.flatMap((s) => [keyOf(s), s.sessionId]));
  let forgot = false;
  for (const id of Object.keys(prefs.autoContinue)) {
    // A session that has gone cannot be continued, and its entry would
    // otherwise sit in the preferences file for ever.
    if (!live.has(id)) {
      delete prefs.autoContinue[id];
      forget(id);
      forgot = true;
    }
  }
  if (forgot) persist();

  // Keyed by session id, so an entry is dropped when that incarnation goes —
  // which `/clear` makes happen on every round.
  const ids = new Set(sessions.map((s) => s.sessionId));
  for (const id of lastHandoff.keys()) {
    if (!ids.has(id)) lastHandoff.delete(id);
  }
  for (const id of seenAs.keys()) {
    if (!ids.has(id)) seenAs.delete(id);
  }

  for (const session of sessions) {
    const key = keyOf(session);
    // A prompt that has turned up in the transcript arrived; nothing is owed.
    if (landed(session)) pending.delete(key);
    // The session says when the job is over; that outranks any round count.
    if (session.handoffDone && prefs.autoContinue[key]) {
      disarm(key);
      continue;
    }
    const next = due(session, at);
    if (next) void send(session, next);
  }
}

/** Whether the prompt last typed into a session is now its last user message.
 *  The message is clipped for the table, so only the opening is compared —
 *  and against the prompt as sent, markers and protocol stripped back off. */
function landed(s: Session): boolean {
  const owed = pending.get(keyOf(s));
  if (!owed) return false;
  const seen = squash(s.lastUserMessage);
  if (!seen) return false;
  const want = squash(owed.text).slice(0, 60);
  return want.length > 0 && seen.includes(want);
}

function squash(text: string | null): string {
  return (text ?? "").replace(/\s+/g, " ").trim();
}

/** What the loop owes a session right now, if anything: a fresh round, or the
 *  prompt it was already sent and never took. */
type Due =
  | { kind: "round"; text: string; handoff: boolean }
  | { kind: "retry"; text: string };

function due(s: Session, at: number): Due | null {
  const key = keyOf(s);
  const entry = prefs.autoContinue[key];
  if (!entry) return null;
  // Only a session that has stopped of its own accord. A question or an
  // approval prompt is exactly the case a person is needed for, and both
  // arrive here as `needs_you`.
  if (s.state !== "idle" || s.pendingQuestion) return null;
  // Including one asked in prose, which no flag on the row reports.
  if (looksLikeQuestion(s.doing)) return null;
  // Without a job id there is nothing for `claude attach` to address.
  if (!s.jobId) return null;
  if (sending.has(key)) return null;
  const quiet = at - (lastSent.get(key) ?? 0);

  // A prompt that was typed and never arrived comes first, and comes without
  // another `/clear`: the context is already gone, and clearing again would
  // only throw away whatever the session did manage to read.
  const owed = pending.get(key);
  if (owed) {
    if (quiet < VERIFY_MS) return null;
    if (owed.tries >= SEND_TRIES) {
      // Three pastes into a session that shows none of them: something other
      // than timing is wrong, and typing a fourth will not find it.
      pending.delete(key);
      return null;
    }
    return { kind: "retry", text: owed.text };
  }

  if (entry.left !== null && entry.left <= 0) return null;
  if (quiet < COOLDOWN_MS) return null;
  const since = s.lastActivityAt ?? s.stateSince ?? s.updatedAt ?? 0;
  if (since <= 0 || at - since < SETTLE_MS) return null;

  // A handoff is the signal. Without one there is a single fallback, and
  // only if the user left a prompt for it.
  const handoff = fresh(s);
  if (handoff) return { kind: "round", text: handoff, handoff: true };
  if (!entry.prompt) return null;
  if ((fallbacks.get(key) ?? 0) >= FALLBACK_LIMIT) {
    // Letting go means letting go: leaving the entry armed held the row in a
    // state no round would ever fire from, and auto-sleep — which steps aside
    // for an armed session — then never put it down either.
    disarm(key);
    return null;
  }
  return { kind: "round", text: entry.prompt, handoff: false };
}

async function send(s: Session, next: Due): Promise<void> {
  const key = keyOf(s);
  const entry = prefs.autoContinue[key];
  if (!entry) return;
  sending.add(key);
  lastSent.set(key, Date.now());
  try {
    // The terminal pane may already hold this pty; opening it again is a
    // no-op there, and the keystrokes land in the same place either way.
    // Keyed by the job id, not the session id: `/clear` gives the session a
    // new id, and keying on that opened a second `claude attach` on every
    // round — two TUIs racing for one session, which is how a paste gets
    // lost — while the pane went on showing the pty of a session id that no
    // longer existed.
    const opened = await call<boolean>("terminal_open", {
      key,
      target: s.jobId,
      cwd: s.cwd,
      cols: COLS,
      rows: ROWS,
    });
    if (opened) await wait(ATTACH_MS);

    // The clear erased the protocol along with everything else, so it goes
    // back in with every prompt — otherwise the session knows the markers
    // for exactly one round and writes a plain code block for the next.
    const text = withProtocol(next.text);
    if (!text) return;

    if (next.kind === "round") {
      // `/clear` is short enough to go in as plain keystrokes; the handoff is
      // not, and needs the paste markers.
      await write(key, CLEAR_LINE);
      await write(key, "/clear\r");
      await wait(BETWEEN_MS);
    }
    await submit(key, text);
    // Owed until the session's own transcript shows it.
    const tries = (pending.get(key)?.tries ?? 0) + 1;
    pending.set(key, { text: next.text, tries });

    if (next.kind === "retry") return;

    if (next.handoff) {
      lastHandoff.set(s.sessionId, next.text);
      // The protocol is being followed again; the fallback budget is whole.
      fallbacks.delete(key);
    } else {
      fallbacks.set(key, (fallbacks.get(key) ?? 0) + 1);
    }

    if (entry.left !== null) {
      entry.left -= 1;
      if (entry.left <= 0) delete prefs.autoContinue[key];
    }
    persist();
  } catch {
    // Left armed on purpose: the cooldown holds it off, and the next list
    // tries again rather than silently giving up on a long job.
  } finally {
    lastSent.set(key, Date.now());
    sending.delete(key);
  }
}

/** The handoff the session left, unless it is the one already sent. */
function fresh(s: Session): string | null {
  const handoff = s.handoff?.trim();
  if (!handoff) return null;
  return handoff === lastHandoff.get(s.sessionId) ? null : handoff;
}

/** Paste a line into the input box, then press Enter on it. */
async function submit(key: string, text: string): Promise<void> {
  await write(key, CLEAR_LINE);
  await write(key, `${PASTE_OPEN}${text}${PASTE_CLOSE}`);
  await wait(SUBMIT_MS);
  await write(key, "\r");
}

/** Test seam: everything the module remembers, for all sessions. */
export function reset(): void {
  sending.clear();
  lastSent.clear();
  lastHandoff.clear();
  fallbacks.clear();
  pending.clear();
  seenAs.clear();
}

function write(key: string, data: string): Promise<void> {
  return call<void>("terminal_write", { key, data });
}

function wait(ms: number): Promise<void> {
  return new Promise((done) => setTimeout(done, ms));
}
