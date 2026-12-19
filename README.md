<p align="center">
  <img src="docs/icon.png" alt="" width="96">
</p>

<h1 align="center">RustUninstall</h1>

<p align="center"><b>Remove Windows programs cleanly, leftovers included.</b></p>

<p align="center">
  <a href="../../releases/latest">Download</a> ·
  <a href="#what-you-can-do">Features</a> ·
  <a href="#questions">Questions</a>
  <br>
  <strong>English</strong> · <a href="README.zh-TW.md">繁體中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
    <img src="docs/screenshot.png" alt="RustUninstall listing installed Windows applications with search, size, and install date" width="820">
  </picture>
</p>

Windows uninstallers rarely clean up after themselves. Folders linger in `Program Files` and `AppData`, dead shortcuts stay on the desktop, and old registry entries pile up. RustUninstall runs the program's own uninstaller, waits until it really finishes, and then shows you what was left behind so you can clear it out safely.

## Get started

1. [Download the installer](../../releases/latest) and run it. You need 64-bit Windows 10 or 11.
2. SmartScreen may warn you, because RustUninstall isn't code-signed yet. Click **More info**, then **Run anyway**.
3. Open RustUninstall, find a program, and right-click or press **Delete** to uninstall it.

## What you can do

### Find what is installed

- **Instant search.** Type to filter by name or publisher. Sort by name, publisher, size, or install date.
- **Stay out of the noise.** System components and Windows updates are hidden by default; switch to **All** when you want to see everything.
- **Jump straight to the source.** Open a program's install folder in File Explorer or its key in Registry Editor from the right-click menu.

### Clear out the leftovers

<p align="center">
  <img src="docs/leftovers.png" alt="The Leftovers review screen grouping remaining folders, dead shortcuts, and registry keys by confidence" width="820">
</p>

- **Real uninstaller tracking.** RustUninstall follows child uninstaller processes and waits until the program is actually removed before scanning.
- **Confidence tiers.** Remaining install folders, dead shortcuts, and the app's own Uninstall key are checked by default. Broader `AppData` and `Software` matches are listed unchecked so you can inspect them first.
- **Force Removal.** When an app's own uninstaller is missing or broken, skip straight to leftover scanning and registry cleanup.
- **Change your mind.** Files go to the Recycle Bin by default, and registry keys are backed up to a `.reg` file before deletion.
- **Leave Windows and sibling apps alone.** Protected system paths and shared runtimes are blocked, and a publisher's shared folder or registry key is never offered if another app from the same publisher is still installed.

### Make it yours

Light or dark, in English or Traditional Chinese. RustUninstall remembers how you left it.

## Your data stays yours

RustUninstall has no account, no ads, no background service, and no telemetry, and it never goes online. Everything stays on your PC.

## Questions

**Why does it ask for administrator rights?**
Removing programs in `Program Files` and cleaning `HKEY_LOCAL_MACHINE` entries require administrator rights. You can say no: it still opens, and a small warning sign in the corner lets you switch later.

**Where are registry backups saved?**
Before deleting any registry item, RustUninstall writes a standard `.reg` file to `%LOCALAPPDATA%\RustUninstall\backups\`. Double-click it if you ever need to restore a key.

**I removed leftovers, why is my drive still full?**
Files are moved to the Recycle Bin by default. Empty it to get the space back, or check **Permanent delete** in the review footer when you want to skip the Recycle Bin.

## Build it yourself

You need [Rust](https://rustup.rs).

```sh
cargo run --release -p rustuninstall-app
```

To make the installer, get [NSIS](https://nsis.sourceforge.io) and run `packaging/build-installer.ps1` in PowerShell 7.

## License

[Apache 2.0](LICENSE)
