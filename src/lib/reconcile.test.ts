import { describe, expect, it } from "vitest";
import {
  ACCOUNTS_MAX,
  COLUMNS,
  COOLDOWN_MAX,
  defaults,
  DIFF_CONTEXT_MAX,
  DRAWER_WIDTH_MAX,
  DRAWER_WIDTH_MIN,
  reconcile,
  ROUNDS_MAX,
} from "./prefs.svelte";

/** `reconcile` is the one function standing between a file anyone can edit and
 *  the rest of the panel, so what it refuses is pinned here. */
describe("reconcile", () => {
  it("returns the defaults for anything that is not an object", () => {
    for (const junk of [null, undefined, 42, "{}", [], true]) {
      expect(reconcile(junk)).toEqual(defaults());
    }
  });

  it("ignores a theme or density it does not have", () => {
    const base = reconcile({ theme: "solarized", density: "enormous" });
    expect(base.theme).toBe("system");
    expect(base.density).toBe("normal");
    const kept = reconcile({ theme: "dark", density: "compact" });
    expect(kept.theme).toBe("dark");
    expect(kept.density).toBe("compact");
  });

  it("keeps the stored column order and appends ones it did not know", () => {
    const stored = reconcile({
      columns: [
        { key: "doing", visible: true },
        { key: "state", visible: true },
        { key: "a-column-from-next-year", visible: true },
      ],
    });
    expect(stored.columns.slice(0, 2).map((c) => c.key)).toEqual([
      "doing",
      "state",
    ]);
    // Every column is present exactly once, whatever the file said.
    expect(stored.columns).toHaveLength(COLUMNS.length);
    expect(new Set(stored.columns.map((c) => c.key)).size).toBe(COLUMNS.length);
  });

  it("drops a duplicated column rather than drawing it twice", () => {
    const stored = reconcile({
      columns: [
        { key: "name", visible: true },
        { key: "name", visible: false },
      ],
    });
    expect(stored.columns.filter((c) => c.key === "name")).toHaveLength(1);
  });

  it("will not let a locked column be hidden", () => {
    const stored = reconcile({
      columns: [
        { key: "state", visible: false },
        { key: "name", visible: false },
      ],
    });
    for (const key of ["state", "name"]) {
      expect(stored.columns.find((c) => c.key === key)!.visible).toBe(true);
    }
  });

  it("ignores a sort on a column that does not exist", () => {
    expect(reconcile({ sort: { key: "vibes", dir: "desc" } }).sort).toEqual(
      defaults().sort
    );
    expect(reconcile({ sort: { key: "cost", dir: "sideways" } }).sort).toEqual({
      key: "cost",
      dir: "asc",
    });
  });

  it("clamps a stored width and ignores one for an unknown column", () => {
    const stored = reconcile({
      colWidths: { name: 99_999, doing: -5, nonsense: 100 },
    });
    expect(stored.colWidths.name).toBe(720);
    expect(stored.colWidths.doing).toBeUndefined();
    expect("nonsense" in stored.colWidths).toBe(false);
  });

  it("keeps only the row states this build has", () => {
    // A state it does not have would filter every row out, with nothing on
    // screen to say why.
    const stored = reconcile({
      filter: { states: ["working", "compacting", "idle"], query: "x" },
    });
    expect(stored.filter.states).toEqual(["working", "idle"]);
    expect(stored.filter.query).toBe("x");
  });

  it("hides a row control only on an explicit false", () => {
    const stored = reconcile({ actions: { stop: false, logs: "nope" } });
    expect(stored.actions.stop).toBe(false);
    // Anything but false leaves the control on: one added by a newer build
    // should appear, not go missing.
    expect(stored.actions.logs).toBe(true);
  });

  it("drops an auto-continue entry with no rounds left", () => {
    const stored = reconcile({
      autoContinue: {
        done: { prompt: "carry on", left: 0 },
        running: { prompt: "carry on", left: 3 },
        forever: { prompt: "", left: null },
        malformed: { left: 2 },
      },
    });
    expect(Object.keys(stored.autoContinue).sort()).toEqual([
      "forever",
      "running",
    ]);
    expect(stored.autoContinue.forever.left).toBeNull();
    expect(stored.autoContinue.running.left).toBe(3);
  });

  it("caps a stored round count at what the dialog offers", () => {
    const stored = reconcile({
      autoContinue: { big: { prompt: "go", left: 9999 } },
    });
    expect(stored.autoContinue.big.left).toBe(ROUNDS_MAX);
  });

  it("drops the fallback an earlier build filled in for everyone", () => {
    const legacy =
      "Continue with the next phase. Read the plan and progress files in the repository first.";
    const stored = reconcile({
      newSession: { continuePrompt: legacy },
      autoContinue: { s: { prompt: legacy, left: 2 } },
    });
    expect(stored.newSession.continuePrompt).toBe("");
    expect(stored.autoContinue.s.prompt).toBe("");
  });

  it("keeps saved directories unique and in the stored order", () => {
    const stored = reconcile({
      savedDirs: ["C:/b", "  C:/a  ", "C:/b", "", 7, "C:/c"],
    });
    expect(stored.savedDirs).toEqual(["C:/b", "C:/a", "C:/c"]);
  });

  it("leaves the notification switches alone unless the file says otherwise", () => {
    const stored = reconcile({
      notify: { enabled: true, context85: true, sound: "loud", cooldownSec: 5 },
    });
    expect(stored.notify.enabled).toBe(true);
    expect(stored.notify.context85).toBe(true);
    expect(stored.notify.cooldownSec).toBe(5);
    // Not a boolean, and not mentioned at all: both keep their defaults rather
    // than reading as off.
    expect(stored.notify.sound).toBe(true);
    expect(stored.notify.permission).toBe(true);
  });

  it("clamps a silly notification cooldown", () => {
    expect(reconcile({ notify: { cooldownSec: -30 } }).notify.cooldownSec).toBe(0);
    expect(reconcile({ notify: { cooldownSec: 9e9 } }).notify.cooldownSec).toBe(
      COOLDOWN_MAX
    );
    expect(reconcile({ notify: { cooldownSec: 61.6 } }).notify.cooldownSec).toBe(62);
    // A file from before the feature existed leaves notifications off.
    expect(reconcile({ theme: "dark" }).notify).toEqual(defaults().notify);
  });

  it("ignores a pinned window that is not a positive number", () => {
    const stored = reconcile({
      windows: { "claude-opus-5": 1_000_000, bad: 0, worse: "1m" },
    });
    expect(stored.windows).toEqual({ "claude-opus-5": 1_000_000 });
  });

  it("leaves the drawer closed for a file written before it existed", () => {
    expect(reconcile({ theme: "dark" }).drawer).toEqual(defaults().drawer);
    expect(reconcile({ theme: "dark" }).feed).toEqual(defaults().feed);
    expect(reconcile({ theme: "dark" }).diff).toEqual(defaults().diff);
  });

  it("reads the drawer block and bounds its width", () => {
    const stored = reconcile({ drawer: { open: true, width: 400, tab: "diff" } });
    expect(stored.drawer.open).toBe(true);
    expect(stored.drawer.width).toBe(400);
    expect(stored.drawer.tab).toBe("diff");

    expect(reconcile({ drawer: { width: 10 } }).drawer.width).toBe(DRAWER_WIDTH_MIN);
    expect(reconcile({ drawer: { width: 5000 } }).drawer.width).toBe(DRAWER_WIDTH_MAX);
    expect(reconcile({ drawer: { width: "wide" } }).drawer.width).toBe(
      defaults().drawer.width
    );
  });

  it("refuses a tab this build does not have", () => {
    expect(reconcile({ drawer: { tab: "terminal" } }).drawer.tab).toBe(
      defaults().drawer.tab
    );
  });

  it("reads the feed's filter", () => {
    expect(reconcile({ feed: { types: ["doing"] } }).feed.types).toEqual(["doing"]);
  });

  it("takes the drawer's place from a file written before the diff shared it", () => {
    // The geometry used to live under `feed`. Ignoring it would close a
    // drawer the user had left open, and narrow one they had widened.
    const stored = reconcile({ feed: { open: true, width: 400, types: ["doing"] } });
    expect(stored.drawer.open).toBe(true);
    expect(stored.drawer.width).toBe(400);
    expect(stored.feed.types).toEqual(["doing"]);
    expect(reconcile({ feed: { width: 5000 } }).drawer.width).toBe(DRAWER_WIDTH_MAX);
    // A file that has both is a current one: `drawer` wins, and the old block
    // is not allowed to drag it back.
    const both = reconcile({ drawer: { open: false, width: 300 }, feed: { open: true, width: 600 } });
    expect(both.drawer.open).toBe(false);
    expect(both.drawer.width).toBe(300);
  });

  it("leaves the account list empty for a file written before it existed", () => {
    // An empty list is the one account the CLI itself uses — exactly what
    // earlier builds read, so an untouched file keeps its single pair of
    // gauges.
    expect(reconcile({ theme: "dark" }).accounts).toEqual([]);
  });

  it("reads the account list field by field", () => {
    const stored = reconcile({
      accounts: [
        { id: " a ", label: " work ", configDir: " D:/accounts/work " },
        { id: "b" },
        { id: "c", label: 7, configDir: 12 },
        { id: "a", label: "duplicate" },
        { label: "no id" },
        "nonsense",
        null,
        { id: "   " },
      ],
    });
    expect(stored.accounts).toEqual([
      { id: "a", label: "work", configDir: "D:/accounts/work" },
      // A missing label is not a missing account; the header falls back to
      // showing the id.
      { id: "b", label: "", configDir: "" },
      // A field whose type has changed costs that field alone.
      { id: "c", label: "", configDir: "" },
    ]);
  });

  it("caps the account list", () => {
    const many = Array.from({ length: ACCOUNTS_MAX + 5 }, (_, i) => ({ id: `a${i}` }));
    expect(reconcile({ accounts: many }).accounts).toHaveLength(ACCOUNTS_MAX);
  });

  it("reads the diff block and bounds the context", () => {
    const stored = reconcile({ diff: { context: 8, wrap: true } });
    expect(stored.diff.context).toBe(8);
    expect(stored.diff.wrap).toBe(true);

    expect(reconcile({ diff: { context: -4 } }).diff.context).toBe(0);
    expect(reconcile({ diff: { context: 500 } }).diff.context).toBe(DIFF_CONTEXT_MAX);
    expect(reconcile({ diff: { context: "three" } }).diff.context).toBe(
      defaults().diff.context
    );
    expect(reconcile({ diff: { wrap: "yes" } }).diff.wrap).toBe(defaults().diff.wrap);
  });

  it("keeps the terminal's input line and attach mode, and rejects the rest", () => {
    expect(reconcile({ termInputBar: false }).termInputBar).toBe(false);
    expect(reconcile({ termInputBar: "no" }).termInputBar).toBe(
      defaults().termInputBar
    );
    expect(reconcile({ termAttach: "mention" }).termAttach).toBe("mention");
    expect(reconcile({ termAttach: "off" }).termAttach).toBe("off");
    // An invented mode would leave the attach button writing nothing a
    // session could read.
    expect(reconcile({ termAttach: "uri" }).termAttach).toBe(
      defaults().termAttach
    );
  });

  it("leaves the diagnostic log off unless the stored file says otherwise", () => {
    // The whole point of the switch: a file written before logging existed —
    // or one with nonsense in its place — must not start writing to the disk.
    expect(defaults().logging).toEqual({ enabled: false, level: "info", dir: "" });
    expect(reconcile({}).logging).toEqual(defaults().logging);
    expect(reconcile({ logging: "yes" }).logging).toEqual(defaults().logging);
    expect(reconcile({ logging: { enabled: "yes" } }).logging.enabled).toBe(false);

    const on = reconcile({
      logging: { enabled: true, level: "debug", dir: "  D:/logs  " },
    });
    expect(on.logging.enabled).toBe(true);
    expect(on.logging.level).toBe("debug");
    // Trimmed, so a path pasted with a space is the same path the host reads.
    expect(on.logging.dir).toBe("D:/logs");

    // A level this build does not have would otherwise read as "off" on one
    // side and "everything" on the other.
    expect(reconcile({ logging: { enabled: true, level: "chatty" } }).logging.level).toBe(
      "info"
    );
  });

  it("drops a stored event kind this build does not know", () => {
    // Kept, it would filter out everything and read as a broken drawer.
    const stored = reconcile({ feed: { types: ["doing", "invented", 7] } });
    expect(stored.feed.types).toEqual(["doing"]);
    // Not a list at all: the default filter stands rather than being read as
    // "show nothing".
    expect(reconcile({ feed: { types: "doing" } }).feed.types).toEqual(
      defaults().feed.types
    );
  });
});
