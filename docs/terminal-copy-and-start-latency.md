# The terminal panel: copying, pasting, and how long a start takes

Two complaints, measured on Windows 11 against the installed 0.3.0 build, and
what was done about each. Everything below was checked rather than guessed; the
numbers are from this machine.

## Measurements taken first

| What | Measured |
| --- | --- |
| `claude --version` (the CLI is a native binary, not a node script) | 59 ms |
| FleetView cold start, launch to window on screen | 499 ms |
| `claude --bg` in a scratch directory, call to the id being printed | 856–945 ms |
| From `claude --bg` returning to its registry record existing | **+670 ms** |

So neither the CLI nor the app is slow. The wait was in between.

## Starting a session

`claude --bg` prints the job id and returns while the session is still getting
up: its record under `~/.claude/sessions` lands about two thirds of a second
afterwards. The panel rescanned the moment the spawn returned, found nothing,
and then waited for whatever the registry watcher did next — a 150 ms debounce
on top of a one-second floor under file-event rescans. The row, and with it the
terminal that opens on the row, therefore arrived somewhere between 1.6 s and
2.6 s after the click, and where in that range was luck.

Two changes:

- `registry::has_job` answers "is this id in the registry yet" for the price of
  reading the ids out of a handful of small files — no process table, no
  transcripts. `nudge_for_job` polls it every 100 ms for up to 8 s after a
  spawn and publishes the instant the record appears, instead of leaving it to
  the watcher's floor.
- The panel no longer waits for the row at all. The job id to attach to and the
  directory to run in are both known when the spawn returns, so `onStarted`
  opens the terminal there and then; the row, when it arrives, hashes to the
  same key and nothing is remounted. The spawn's own answer deliberately keeps
  winning over the row for the life of the panel — both describe the same
  session, but the terminal is rebuilt if its target or directory changes, and
  a directory spelled even slightly differently by the registry would blank a
  screen the TUI has already painted and will not paint again.

Click to terminal should now be about the 0.9 s the CLI itself takes.

## Copy

> Superseded by [the console panel](terminal-console.md): the Select and Copy
> buttons described here are gone, and typing has moved out of the screen so
> that the mouse belongs to the panel without anyone having to say so. The
> diagnosis below still holds — it is why that change is shaped the way it is.

The root of it is not the clipboard. `claude attach` turns on mouse reporting,
so every press inside the screen is reported to the TUI: a drag never becomes a
selection, nothing is ever selected, and Ctrl+C — which copies a selection and
interrupts the session when there is none — interrupts the session. xterm has
exactly one override, and it is `event.shiftKey`; there is no option for it.

- A **Select** button in the panel header turns the mouse over to selection:
  while it is on, a press arrives at xterm carrying Shift whether or not it was
  held, so an ordinary drag selects and Ctrl+C copies. The flag is written onto
  the event rather than re-dispatched as a copy — `shiftKey` is a prototype
  getter and an own property shadows it, verified in Chromium 159, the engine
  WebView2 is. The button lights up and the pointer becomes an I-beam, because
  the session gets no clicks while it is on.
- The **Copy** button copied the selection when there was one and otherwise the
  entire scrollback: `buffer.active.length` counts offscreen rows, so it handed
  back up to five thousand lines to somebody looking at twenty. It copies the
  selection and nothing else now, and is disabled with its reason in the
  tooltip when there is none — a button that quietly does something far larger
  than what was asked is worse than a button that is plainly not available.

## Paste

- Text now wins over an image. A copy out of Excel, Word or a chat window
  leaves a bitmap on the clipboard beside the text; the old order asked about
  the image first, so every one of those pastes went down the image path and
  the text the user had selected never arrived. (Plain text carries no bitmap —
  checked — so a Notepad copy was never affected, which is why this hid.)
- "Nothing on the clipboard" reaches us as a failure to read it, and that used
  to put an error line in the panel header. It is a no-op now.

## Not changed

- FleetView's own start (499 ms) and the CLI's (59 ms) are not worth touching.
- `claude attach`'s own time to first paint belongs to the CLI.
- A respawn still just nudges: it may mint a new id and what the CLI prints
  around it is prose, so there is no id to watch for.

## Still to confirm by hand

Select mode and the paste ordering are the two that want a person at the
keyboard: start a session, drag out a line with Select on, copy it with either
Ctrl+C or the button, and paste it somewhere; then copy a cell out of Excel and
Ctrl+V into the panel.
