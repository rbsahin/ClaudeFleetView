/** Copy and paste, which the terminal panel has to do by hand.
 *
 *  xterm owns every key that reaches it: Ctrl+C becomes a SIGINT byte and
 *  Ctrl+V a stray 0x16, so neither ever reaches the clipboard. The panel
 *  intercepts both and comes here.
 *
 *  Under Tauri the host does the work through the clipboard plugin. The
 *  webview's own `navigator.clipboard` is not an option there: a release build
 *  is served from `http://tauri.localhost`, which is not a secure context, so
 *  the API is simply absent. It is the only option on the remote browser path,
 *  where there is no host to ask. */

import { isRemote } from "./rpc";

/** Imported lazily for the same reason as the Tauri api in `rpc.ts`: the
 *  module is meaningless in a plain browser tab. */
let plugin: Promise<{
  readText: () => Promise<string>;
  writeText: (text: string) => Promise<void>;
}> | null = null;

function host() {
  plugin ??= import("@tauri-apps/plugin-clipboard-manager").then((m) => ({
    readText: () => m.readText(),
    writeText: (text: string) => m.writeText(text),
  }));
  return plugin;
}

export async function copyText(text: string): Promise<void> {
  if (!text) return;
  if (!isRemote()) {
    await (await host()).writeText(text);
    return;
  }
  await navigator.clipboard.writeText(text);
}

/** Empty when the clipboard holds nothing we can paste, which is a no-op for
 *  the caller rather than an error. */
export async function pasteText(): Promise<string> {
  if (!isRemote()) return (await (await host()).readText()) ?? "";
  return (await navigator.clipboard.readText()) ?? "";
}
