# The NSIS installer

`installer.nsi` and `reinstall.nsh` are Tauri's own installer template, copied
into this repository and changed in four places. `tauri.conf.json` points the
bundler at them with `bundle.windows.nsis.template`.

Forked from **tauri-cli v2.13.0**:

    crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi
    crates/tauri-bundler/src/bundle/windows/nsis/includes/pages/reinstall.nsh

Everything else the installer includes — `webview2.nsh`, `shortcuts.nsh`, the
language files — is still the bundler's, written next to the rendered template
at build time. Only `reinstall.nsh` is included from here, by absolute path
through `${TAURIDIR}`, because a page is not something a hook can replace.

## What was changed, and why

**Upgrading defaults to updating in place.** Upstream's upgrade page offers
"uninstall before installing" first and opens on it, so the ordinary path
through the installer throws away a working installation and writes the same
files back — settings, session history and all. The two options are reordered
here, updating in place is first, and a clean install is the one you have to
choose. Nothing about the same-version and downgrade cases moved.

**Cancel says what it does.** `MUI_ABORTWARNING` asks for confirmation, which
upstream leaves off.

**A cancelled first install is undone.** NSIS has no rollback: cancel while
files are being copied and what has been written stays, the uninstall registry
key included — which is the thing that makes Windows list the app as
installed, so cancelling looked exactly like installing. `.onInstFailed`
removes the binary, the uninstaller, the shortcuts and both registry keys.

Only a *first* install is undone, which is what `$PriorUninstallString` is read
in `.onInit` for. An interrupted update leaves the installation it was
replacing alone: a half-replaced app is bad, an app deleted out from under
someone is worse.

**Two language strings** (`updateInPlace`, `cleanInstall`, `updateOrReinstall`)
for the reordered page, defined in English for every language, as the app is.

`bundle.windows.allowDowngrades` is now `false`, which is not a template change
but belongs with them: it keeps a silent or `/UPDATE` run from installing an
older version over a newer one.

`bundle.targets` is `["nsis"]`, so this is the only installer the project
ships. The MSI was dropped after 0.3.1: Windows Installer gives every build a new
product code, which takes the Start menu shortcut and its cached icon with it
on each upgrade, and a taskbar pin made from that shortcut does not survive —
see **If what you have is the `.msi`** in the root README.

## Keeping it in step

The bundler renders this file; a Tauri CLI upgrade can change what it expects
of it. After bumping `@tauri-apps/cli`, diff this copy against the tag:

    curl -sfL -o /tmp/installer.nsi \
      https://raw.githubusercontent.com/tauri-apps/tauri/tauri-cli-vX.Y.Z/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi
    diff /tmp/installer.nsi src-tauri/nsis/installer.nsi

Everything that comes back should be one of the four changes above. Anything
else is upstream moving, and wants carrying over by hand.
