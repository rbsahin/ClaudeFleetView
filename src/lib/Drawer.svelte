<script lang="ts">
  /** The panel on the right edge, and the tabs that share it.
   *
   *  The feed, the diff and the queue answer different questions about the
   *  same fleet, and all three want the same thing: a tall narrow column
   *  beside the table, resizable, that the table is given room for rather
   *  than squeezed by. So there is one drawer with one width and one grip,
   *  and the tab decides what is inside it.
   */
  import type { Snippet } from "svelte";

  import { t } from "./i18n";
  import { prefs, setDrawerTab, setDrawerWidth, type DrawerTab } from "./prefs.svelte";

  interface Props {
    onclose: () => void;
    /** The panel for the current tab. Rendered by the caller so each panel
     *  keeps its own data and its own polling. */
    children: Snippet;
  }

  let { onclose, children }: Props = $props();

  const TABS: DrawerTab[] = ["feed", "diff", "queue"];

  /** The drawer's grip, dragged from its leading edge. Pointer capture, like
   *  the table's column grips: the pointer leaves the 7px strip at once and
   *  the drag has to follow it. */
  function gripDown(e: PointerEvent) {
    e.preventDefault();
    const grip = e.currentTarget as HTMLElement;
    const startX = e.clientX;
    const startWidth = prefs.drawer.width;
    grip.setPointerCapture(e.pointerId);
    // Dragging left widens: the drawer is anchored to the right edge.
    const move = (ev: PointerEvent) => setDrawerWidth(startWidth + (startX - ev.clientX));
    const stop = () => {
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", stop);
      grip.removeEventListener("pointercancel", stop);
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", stop);
    grip.addEventListener("pointercancel", stop);
  }

  function gripKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 40 : 10;
    if (e.key === "ArrowLeft") setDrawerWidth(prefs.drawer.width + step);
    else if (e.key === "ArrowRight") setDrawerWidth(prefs.drawer.width - step);
    else return;
    e.preventDefault();
  }
</script>

<aside class="drawer" style="width: {prefs.drawer.width}px">
  <!-- A button, like the table's column grips: it is something to press and
       drag, and the arrow keys do the same job without a pointer. -->
  <button
    class="grip"
    aria-label={t("drawer.width")}
    title={t("drawer.width")}
    onpointerdown={gripDown}
    onkeydown={gripKey}
  ></button>

  <header>
    <div class="tabs" role="tablist">
      {#each TABS as tab (tab)}
        <button
          class="tab"
          class:on={prefs.drawer.tab === tab}
          role="tab"
          aria-selected={prefs.drawer.tab === tab}
          title={t(`drawer.${tab}Hint`)}
          onclick={() => setDrawerTab(tab)}
        >
          {t(`drawer.${tab}`)}
        </button>
      {/each}
    </div>
    <span class="spacer"></span>
    <button class="link" onclick={onclose}>{t("drawer.close")}</button>
  </header>

  <div class="body">{@render children()}</div>
</aside>

<style>
  /* Fixed rather than part of the shell's flow: the table keeps its own
     scrolling and its own column widths, and the drawer is given room by a
     margin on the shell instead of by squeezing the layout. */
  .drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border-left: 1px solid var(--border);
    z-index: 5;
  }

  .grip {
    font: inherit;
    border: none;
    padding: 0;
    position: absolute;
    top: 0;
    bottom: 0;
    left: -3px;
    width: 7px;
    cursor: col-resize;
    background: transparent;
  }
  .grip:hover,
  .grip:focus-visible {
    background: var(--accent);
    opacity: 0.35;
    outline: none;
  }

  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    flex: none;
  }
  .spacer {
    flex: 1;
  }

  .tabs {
    display: flex;
    gap: 2px;
  }
  .tab {
    font: inherit;
    font-weight: 600;
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--text-dim);
    cursor: pointer;
    padding: 2px 6px;
  }
  .tab:hover {
    color: var(--text);
  }
  .tab.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }

  .link {
    font: inherit;
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    padding: 2px 4px;
    border-radius: 4px;
  }
  .link:hover {
    color: var(--text);
    background: var(--bg-hover);
  }

  /* The panel fills what is left and scrolls inside itself, so the tab strip
     stays put however long the list is. */
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
</style>
