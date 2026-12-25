# What the attached screen looks like

The panel worked and looked borrowed. Output arrived in xterm's stock colours
— a pure green progress bar, a pure yellow warning, a red that belonged to a
different decade — inside a header of three outlined buttons, on a surface the
same shade as the table behind it, with the bottom line of the session sliced
in half along the panel's edge. Everything in this file is about the second
half of that sentence. Nothing about what the panel does changed.

## The sixteen colours were never set

`palette()` handed xterm four values: background, foreground, cursor,
selection. The other sixteen — the ANSI slots every coloured byte a program
writes actually lands in — were left at xterm's defaults, which are the stock
primaries. So the UI's own palette was warm, muted and had an indigo accent,
and the screen inside it painted in `#00ff00`. The two had nothing to do with
each other, and the screen read as the older thing.

All of it is tokens now, in `theme.css` beside everything else, light and
dark: `--term-bg` and `--term-fg` for the surface, `--term-cursor` and
`--term-sel` for the two marks the panel puts on it, and the sixteen as
`--term-red` through `--term-bright-white`. They are chosen against the panel
rather than taken from a stock set — enough saturation to tell a warning from
a diff, not enough to shout across the window.

Two xterm options go with them:

- **`drawBoldTextInBrightColors: false`.** Repainting bold in the bright slot
  is a workaround from hardware that had no bold. Claude Code uses bold for
  emphasis on almost every line, and the screen was washing out.
- **`cursorInactiveStyle: "outline"`.** The caret is still drawn while the
  focus is in the input line, hollow — which is how a terminal says "this is
  where typing lands, but you are not typing here".

## The sliced bottom row

A screen that is not a whole number of rows tall shows its last row cut off
along the panel edge: the row is there, the pixels for it are not.

The old fix trimmed the panel to a whole number of rows. That could not work
maximized — the height is the window's, there is nothing to trim — which is
exactly where the screenshot that started this was taken, and the rest of the
time it rewrote the stored height the grip was holding.

The leftover is handed back as a bottom margin instead. The screen is two
boxes: the outer one is sized by the panel and never moves, the inner one is
where xterm mounts, and the margin between them is `avail mod cell`. Measuring
against the box that does not move is the whole trick — the measurement cannot
change what it measures, so it settles in one extra frame rather than
oscillating, and it works at any size, maximized included. The stored height is
left alone.

## The frame

- **The title bar** is a row of its own height with a state dot before the
  label, the session id set as a chip rather than loose hex in the middle of a
  sentence, and the three controls in one bordered group at the far end —
  plain until pointed at, because three outlined boxes in the corner of a
  terminal are all frame and no content. Full screen is the one that shows a
  pressed state: it is how you get back out.
- **The screen** has a surface of its own, a step darker than the panel. The
  output of a session is not chrome, and the step down is what lets the bar
  above and the line below read as the frame around it.
- **The scrollbar** is xterm's, restyled: on Windows it was arriving as a wide
  light-grey slab with arrow buttons, the first thing the eye landed on in a
  dark panel. It is a hairline now, and it only comes up while the pointer is
  in the screen.
- **The input line** has a focus ring instead of a one-pixel outline, and Send
  is the one filled control in the panel — it is the thing the line is for.

## What the user can change

Settings, under the terminal, beside the switches that were already there:

| Setting | Default | Note |
| --- | --- | --- |
| Text size | 13 | Its own setting, not the UI font: a terminal is read at a different distance from a table |
| Row spacing | Tight | Claude Code draws its boxes out of characters, and anything above 1.0 opens a hairline in every border it draws — so the looser steps are opt-in |
| Caret | Bar | Block and underline for a session being driven from the screen itself |
| Blink the caret | On | Off is the calmer screen; on is the one you can find |

All four are applied to the terminal that is already up — `term.options.*` and
a refit, not a rebuild. A rebuild would take the scrollback with it, and
re-reading what is on the screen is the reason anyone changes the font size.
The theme follows the same path, including the system theme moving on its own
while the preference says "system".

## Still to confirm by hand

Attach to a working session and read it in both themes; change the text size
mid-stream and check the scrollback survives and the TUI redraws on the new
grid; maximize and look at the bottom row; drag a selection and check the
selection colour against the new surface; scroll back far enough to see the
scrollbar.

## One prompt, and a mouse that selects

Two things came back from the first look at this, and neither was a colour.

**There were two prompts.** Claude Code draws its own prompt box at the bottom
of the screen. The panel drew a second one under it, on by default, and the
two sat one above the other arguing about which one you were typing in. The
line is still the right thing for a long prompt, an attachment or a paste, so
it stays — as a switch in the title bar, off by default. An existing install
keeps whatever it had: the switch is one click.

**Nothing could be copied.** The panel used to hold Shift down on your behalf
— the single test xterm makes before letting a press through to selection
rather than reporting it to the session — by shadowing `shiftKey` on the event
object. It is a trick, it is silent in a webview that will not allow it, and
nothing in the panel could tell whether it had worked. From the outside that
is exactly "I drag and nothing selects, and Ctrl+C interrupts the session".

Mouse reporting is switched off at the source instead, through xterm's own
mouse service — the same path the terminal takes when a program stops asking
for the mouse. Selection is enabled again, the I-beam comes back, double-click
takes a word and triple-click a line, and the right-click menu is the ordinary
one. The protocol the session asked for is remembered and re-applied the
moment the mouse is handed back, and re-taken whenever the program asks again,
which it does on a redraw or a `/clear`.

Who the mouse belongs to is a switch in the title bar and in Settings, and it
is persisted: **Mouse selects** (the default) or **Mouse drives**. Beside it
is a **Copy** button, lit exactly when there is a selection — the panel saying
whether it can get the text out, instead of leaving you to find out by trying.
