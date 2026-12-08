// Telling a question from a stopping point.
//
// Kept on its own, with no imports: it is the one piece of the auto-continue
// loop that is pure text, and the piece most worth testing directly.

/** A question asked in prose — no tool, no registry flag, just a message that
 *  ends in a question mark. The session is waiting on a person as surely as
 *  if it had used AskUserQuestion, and clearing that away is how a loop ends
 *  up asking the same thing for ever.
 *
 *  A message carrying a handoff ends with the closing marker, so this never
 *  mistakes one for a question. */
export function looksLikeQuestion(text: string | null): boolean {
  const lines = (text ?? "")
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
  const last = lines[lines.length - 1];
  if (!last) return false;
  // Trailing emphasis, quotes and brackets are punctuation, not an answer.
  return /[?？][*_"'`)\]]*$/.test(last);
}
