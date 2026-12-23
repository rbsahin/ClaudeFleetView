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

import { call, isRemote } from "./rpc";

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
 *  the caller rather than an error.
 *
 *  "No text on the clipboard" reaches us as a failure to read it — the host
 *  cannot tell an empty clipboard from one holding a copied file — and a
 *  paste with nothing to paste is not something to put an error line on the
 *  panel for. */
export async function pasteText(): Promise<string> {
  try {
    if (!isRemote()) return (await (await host()).readText()) ?? "";
    return (await navigator.clipboard.readText()) ?? "";
  } catch {
    return "";
  }
}

/** The clipboard's image, spooled to a file by the host and named by its
 *  path — bytes a terminal can carry, and what Claude Code reads an image
 *  from. Empty when the clipboard holds no image, which is every ordinary
 *  paste of text.
 *
 *  Remote clients get nothing: the clipboard the host can read is the host's,
 *  and handing a viewer whatever the machine's owner last copied is not a
 *  paste. */
export async function pasteImage(): Promise<string> {
  if (isRemote()) return "";
  return (await call<string | null>("clipboard_image")) ?? "";
}

/** Whether the clipboard holds an image, with nothing spooled for it.
 *
 *  What an attached panel asks before handing Ctrl+V on: Claude Code reads
 *  the clipboard itself, so the only question here is which paste this is.
 *  False for a remote client, which has no claim on the host's clipboard. */
export async function hasClipboardImage(): Promise<boolean> {
  if (isRemote()) return false;
  return (await call<boolean>("clipboard_has_image")) === true;
}

/** How a spooled image enters the prompt: the path, quoted only when it has
 *  to be, and a trailing space so the next word is not stuck to it. */
export function imageRef(path: string): string {
  if (!path) return "";
  return /[\s"]/.test(path) ? `"${path.replace(/"/g, '\\"')}" ` : `${path} `;
}
