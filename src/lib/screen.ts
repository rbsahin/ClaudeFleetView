/** Reading text back off a terminal screen.
 *
 *  Its own module so it can be tested: the panel it belongs to needs a live
 *  xterm, a canvas and a pty to exist at all, and the thing worth checking
 *  here is which rows are taken and where the line breaks go.
 *
 *  The types are the shape of what xterm hands back, not xterm's own: a test
 *  describes a screen as a list of rows, and the panel passes the buffer. */

export interface ScreenRow {
  /** True for every row of a wrapped line except the first. */
  readonly isWrapped: boolean;
  translateToString(trimRight?: boolean): string;
}

export interface ScreenBuffer {
  /** Rows in the buffer, scrollback included. */
  readonly length: number;
  /** Index of the first row on screen. */
  readonly viewportY: number;
  getLine(index: number): ScreenRow | undefined;
}

/** What the screen is showing, trailing blank rows dropped.
 *
 *  The visible rows only. `length` counts the scrollback too, so reading from
 *  zero handed back every line the session had ever printed — five thousand of
 *  them — to somebody who pressed a button labelled Copy while looking at
 *  twenty.
 *
 *  A line too long for the window occupies several rows, and every row after
 *  the first is marked as wrapped. They are joined back into the one line they
 *  were: a path or a command that broke at the window edge is the thing most
 *  likely to be copied out of a terminal, and a newline through the middle of
 *  it is what makes the paste useless. */
export function screenText(buf: ScreenBuffer, rows: number): string {
  const top = buf.viewportY;
  const lines: string[] = [];
  for (let i = top; i < top + rows && i < buf.length; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    // The first row kept starts a line whether or not it is a continuation:
    // the row it continues is above the screen and was not asked for.
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  while (lines.length && !lines[lines.length - 1].trim()) lines.pop();
  return lines.join("\n");
}
