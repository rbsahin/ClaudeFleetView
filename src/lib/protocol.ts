// The brief a supervised session is started with.
//
// Auto-continue types `/clear` and a prompt into a session that has gone
// quiet. On its own that is a blunt instrument: `/clear` erases the context,
// so whatever is typed next lands in a session that remembers nothing. This
// protocol fixes that by asking the session to write its own handoff before
// it stops — ClaudeFleetView then clears and hands that text straight back.
//
// The markers are fixed ASCII so they can be found in a transcript without
// ambiguity; everything the user reads stays in the user's own language.

/** Appended to the first prompt of a session started with auto-continue. */
export const AUTO_CONTINUE_PROTOCOL = `
---

## Auto-continue protocol (ClaudeFleetView)

This session is supervised by ClaudeFleetView. When you stop, it runs
\`/clear\` and sends your own handoff back to you as the next prompt, so the
work continues in a fresh context. Follow this protocol exactly.

Write to me in the language I write to you in. The three markers below are
fixed tokens: reproduce them character for character, and never use them for
anything else. Each one is a signal in its own right, so emit each at most
once and never inside another: write the handoff's text without naming any
marker in it, and say "stop when the job is done" rather than quoting the
done marker to your successor — it will have these instructions too.

The handoff block is the only thing that continues this session. Emit it when
— and only when — you are deliberately pausing between phases with the work in
a state someone else could pick up. Stopping for any other reason means
stopping for good: write no block, and I will come back to you myself.

**End a working stretch** when a phase is finished, or earlier if the context
is getting large (roughly past two thirds of the window). To end one:

1. Persist the state of the work somewhere a new session can read it — a file
   in the repository, such as \`PLAN.md\` or a short progress note, with what
   is done, what is left, and any decision that is not obvious from the code.
   This conversation is about to be erased; the files are what survive.
2. Tell me briefly what you finished and what is next.
3. Emit the handoff block as the last thing in your message:

<<<FLEETVIEW-CONTINUE
A single line, under 600 characters: the next phase, the files to read first
(plan and state), and the first concrete step. Write it for someone who has
never seen this conversation.
FLEETVIEW-CONTINUE>>>

4. Stop there and wait. Do not begin the next phase yourself.

**When the whole task is finished**, say so and emit exactly:

<<<FLEETVIEW-DONE>>>

That ends the supervision; no further prompt will be sent.

**If you need a decision from me**, ask the question, end your message with
it, and emit no handoff block. A message that ends in a question pauses the
loop and waits for me — a block in the same message would erase the question
before I ever read it. The same goes for anything you are unsure about: no
block means no clear.

Never emit a block merely to keep going. If the phase is not finished, carry
on working instead of handing off.
`.trim();

/** The task and the protocol, as one first prompt. A session started without
 *  a task of its own gets neither: there would be nothing to carry. */
export function withProtocol(task: string): string {
  const trimmed = task.trim();
  return trimmed ? `${trimmed}\n\n${AUTO_CONTINUE_PROTOCOL}` : "";
}

/** The same protocol, handed to a session that was already running when the
 *  user armed it. A session started without auto-continue has never seen the
 *  markers, so the loop would wait for a handoff that could not arrive: the
 *  arming types this into the live session once, as an ordinary prompt and
 *  without a `/clear`, so the work in progress is kept and the rules land on
 *  top of it. */
export const PRIME_PROTOCOL = `From here on this session is supervised by ClaudeFleetView's auto-continue.
Carry on with whatever you were doing — this changes nothing about the task
itself — and follow the protocol below from now on, including when you stop.

${AUTO_CONTINUE_PROTOCOL}`;
