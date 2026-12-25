# The terminal panel as a console

The Select and Copy buttons in 0.3.1 were a patch over the real problem rather
than a fix for it, and they read like one: two buttons in a header that had to
be explained in their own tooltips, and a mode you had to remember to turn on
before the drag you wanted to make. This replaces them.

## What the problem actually is

`claude attach` turns on mouse reporting. From then on every press inside the
screen is reported to the TUI: a drag never becomes a selection, nothing is
ever selected, and Ctrl+C — which copies a selection and interrupts the session
when there is none — interrupts the session. xterm has exactly one override,
`event.shiftKey`, and no option for it.

So the mouse can belong to the session, or it can belong to the panel. It
cannot do both, and nothing about the clipboard changes that. The buttons made
the user arbitrate. The fix is to take the question away.

## Typing moves out of the screen

With an input line of its own under the screen, there is nothing left for a
click inside the screen to do but select — so the panel holds Shift down the
whole time and the screen becomes what it looks like: output you read, drag
over and copy, the ordinary way. No mode, nothing to turn on.

- **The screen**: drag selects, Ctrl+C copies, right-click opens a menu, the
  wheel scrolls the scrollback instead of the TUI's.
- **The line**: Enter sends and submits; Shift+Enter adds a line; Esc, Tab and
  the arrows go straight to the session while the box is empty, which is how a
  TUI's menus are still driven from in front of it; Alt+↑/↓ walks back through
  what this panel has sent. A block with newlines in it is sent as a bracketed
  paste, so it arrives as one prompt rather than as a line each.
- **Ctrl+C in the line** keeps a terminal's layering, one step deeper: the
  box's own selection first, then the screen's, and the interrupt only when
  there was nothing to copy. Without that last step the panel would have no way
  left to interrupt a session, the screen no longer being where you type.
- A press in the screen takes focus to xterm's hidden textarea, so the line
  takes it back on mouseup. The selection survives it — a selection lives on
  the screen, not on the focus — and there stays one place to type.

Switching the line off in Settings puts the old behaviour back: typing goes
into the screen, as a terminal usually works, and the right-click menu grows
the switch that hands the mouse to the panel. The preference is the only thing
that decides; nothing infers it from the session.

## The right-click menu

Copy, Paste, Select all, Attach file…, Clear screen — a `role="menu"` of our
own, because a webview does not get to put items in the host's. Copy's text is
decided when the menu opens, not when Copy is clicked: opening it is itself
what takes the focus and the selection off the input box, so the box's
selection is read first and the screen's second, and the item is disabled with
its reason in the tooltip when there is neither. Clear empties the scrollback
and tells the session nothing — it clears what the panel is showing, which is
not the same as sending `clear`.

Right-click used to paste outright, Windows-console style. A menu is the better
trade now that there is more than one thing it could mean.

## Attaching files

A `+` beside the input line opens a picker, and files dropped anywhere on the
panel do the same. Both put paths into the box at the cursor, which is where a
path has to land: the thing you do next with an attached file is write the
sentence around it.

The webview never sees an ordinary HTML drop — the host swallows the drag and
reports it as an event of its own, which is also the only place a real path is
available, a `File` in a webview having none. The position arrives in physical
pixels and is divided back down before it is compared against the panel.

Settings decides what a path is written as:

| Mode | Writes | For |
| --- | --- | --- |
| A quoted path (default) | `"C:\path\with space.txt" ` | What a shell takes |
| `@path` | `@C:\path\file.txt ` | Claude Code's own file mention, which asks it to read the file |
| Off | nothing | Takes the button and the drop target away |

Remote clients get no attach button either way: a picker there would show the
viewer's own files, and the path it produced would mean nothing to a session on
the other machine.

## An image is still not a path

Pasting an image into the line works as it did in the screen: attached, the key
is handed to the TUI as Alt+V — its own "paste the clipboard's image", which
puts a real `[Image #1]` in the prompt instead of a path the model has to be
told to read. A plain shell gets the spooled path. Text pastes are left to the
browser, which does them correctly and without a round trip.

## Still to confirm by hand

Drag a line out of an attached session and copy it, with and without the input
line; send a multi-line prompt and check it arrives as one; drive a TUI menu
with the arrows from an empty box; drop a file on the panel in each of the
three attach modes.
