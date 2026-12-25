// Choosing a directory the way the rest of the desktop does.
//
// Typing a path stays the fast route — every field that offers this button is
// still a plain text input — but a path that has to be remembered character
// by character is a path that gets mistyped.

import { open } from "@tauri-apps/plugin-dialog";

/** The chosen directory, or null when the picker was dismissed. A picker that
 *  cannot open at all (no webview dialog plugin, an unusual desktop) is the
 *  same answer: the field is still typable, so nothing is lost. */
export async function pickDirectory(from?: string | null): Promise<string | null> {
  try {
    const picked = await open({
      directory: true,
      multiple: false,
      defaultPath: from?.trim() || undefined,
    });
    return typeof picked === "string" ? picked : null;
  } catch {
    return null;
  }
}

/** Files to hand a session, for the terminal panel's attach button. Empty
 *  when the picker was dismissed or cannot open at all — the same answer, and
 *  the same nothing-happens for the caller. */
export async function pickFiles(from?: string | null): Promise<string[]> {
  try {
    const picked = await open({
      multiple: true,
      defaultPath: from?.trim() || undefined,
    });
    if (typeof picked === "string") return [picked];
    return Array.isArray(picked) ? picked.filter((p) => typeof p === "string") : [];
  } catch {
    return [];
  }
}
