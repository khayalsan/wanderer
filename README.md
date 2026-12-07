<p align="center">
  <img src="assets/wanderer-icon.png" alt="" width="88" height="88">
</p>

<h1 align="center">Wanderer</h1>

<p align="center">A desktop file manager with tabs, a folder tree, and a terminal and text editor built in.</p>

<p align="center">
  <a href="https://github.com/khayalsan/wanderer/releases/latest"><strong>Download for Windows x64</strong></a>
  · <a href="CHANGELOG.md">Changelog</a>
  · <a href="docs/development.md">Build from source</a>
</p>

![Wanderer in light mode with two tabs, an expanded folder tree, and a selected file in Details](artifacts/wanderer-1-0-light.png)

*Screenshots show Wanderer’s sample workspace.*

## What you can do

- **Browse the way you like.** Open tabs, restore your session, pin folders, and jump to paths with autocomplete. Switch between list and grid, or open Tree alongside Places and Details.
- **Manage files.** Create folders, copy, duplicate, rename inline, and move items with keyboard shortcuts, context menus, or drag and drop. On Windows, work on local drives beyond Home and drop files or folders from Explorer to copy them into Wanderer.
- **Work with text and ZIPs.** Preview a text excerpt or edit plain text without opening another app. Browse ZIP contents, compress files, extract individual entries, or extract a whole ZIP on Windows.
- **Keep a terminal close.** Use PowerShell on Windows or Bash on Linux. Hide the dock without stopping the shell, clear its display, or end the session.
- **Make it yours.** Choose a theme, turn on Islands for separated panes, or follow your system’s reduced-motion setting.

<details>
  <summary>See Islands in Lagoon</summary>

  <img src="artifacts/wanderer-1-0-lagoon.png" alt="Wanderer in the Lagoon theme with Islands, two tabs, and a selected file in grid view">
</details>

## Install

The 1.1.0 source is available on `main`. The published installer below is still 1.0.0.

Download [`Wanderer_1.0.0_x64-setup.exe`](https://github.com/khayalsan/wanderer/releases/download/v1.0.0/Wanderer_1.0.0_x64-setup.exe) from the [1.0.0 release](https://github.com/khayalsan/wanderer/releases/tag/v1.0.0). The Windows installer is unsigned. Linux development builds can be run from source; there is no Linux or macOS installer for 1.0.0.

## Scope and limits

On Windows, Home is the starting folder, not a browsing or writing boundary. Wanderer doesn’t bypass Windows permissions, and its file actions won’t silently replace an existing item. The editor can update the file you opened, but refuses if it changed outside Wanderer. Cross-drive moves, the Windows Recycle Bin, and dragging out to Explorer are not supported yet.

No account or cloud sync is required. Themes, pins, and session preferences stay on your device.

## Build from source

Wanderer uses Tauri, Rust, React, and TypeScript. The [development guide](docs/development.md) covers prerequisites, keyboard controls, and how to build the [Windows installer](docs/development.md#build-a-windows-installer-locally).
