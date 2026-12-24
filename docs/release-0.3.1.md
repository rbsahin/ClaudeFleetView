# 0.3.1

Two complaints about the terminal panel, both measured on Windows before
anything was changed. `docs/terminal-copy-and-start-latency.md` carries the
numbers and the reasoning; this is what shipped.

**Selecting text in an attached session.** Copying out of the panel was never
about the clipboard. `claude attach` turns on mouse reporting, so every press
inside the screen is reported to the TUI: a drag never became a selection,
nothing was ever selected, and Ctrl+C — which copies a selection and interrupts
the session when there is none — interrupted the session. A **Select** button
in the panel header hands the mouse to selection instead: while it is on, an
ordinary drag selects and Ctrl+C copies. It lights up and the pointer becomes an
I-beam, because the session gets no clicks while it is on. Shift+drag still
works without it.

**Copy copies the selection.** The button copied the selection when there was
one and the entire scrollback when there was not — up to five thousand lines to
somebody looking at twenty. It copies the selection and nothing else now, and
is disabled, with its reason in the tooltip, when there is none.

**Pasting text that came with a picture.** A copy out of Excel, Word or a chat
window leaves a bitmap on the clipboard beside the text. The panel asked about
the image first, so every one of those pastes went down the image path and the
text that had been selected never arrived. Text wins now. Plain text carries no
bitmap, which is why a Notepad copy always worked and this hid for a release.

**A clipboard with nothing on it** reaches the panel as a failure to read one,
and that used to put an error line in the panel header. It is a no-op.

**Starting a session was waiting on nothing.** `claude --bg` prints the job id
and returns about two thirds of a second before the session writes its registry
record, so the rescan fired too early and the row then waited on the watcher's
debounce and its one-second floor: 1.6 s to 2.6 s from click to terminal, and
where in that range was luck. The registry is now polled for the id, cheaply,
until it appears — and the panel no longer waits for the row at all, since the
id to attach to and the directory to run in are both known the moment the spawn
returns. Click to terminal is about the 0.9 s the CLI itself takes.

## Known limits

- Select mode takes the whole mouse, scroll included, for as long as it is on.
- The session list, and everything that reads it, is one account's.
- The packages are not signed. Windows SmartScreen will warn; see the README.
