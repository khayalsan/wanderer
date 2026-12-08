<p align="center">
  <img src="assets/wanderer-icon.png" alt="" width="88" height="88">
</p>

<h1 align="center">Wanderer</h1>

<p align="center">A desktop file manager with tabs, a folder tree, and a terminal and text editor built in.</p>

<p align="center">
  <a href="https://github.com/khayalsan/wanderer/releases/latest"><strong>Download</strong></a>
  · <a href="CHANGELOG.md">Changelog</a>
  · <a href="docs/development.md">Build from source</a>
</p>

![Wanderer in light mode with two tabs, an expanded folder tree, and a selected file in Details](artifacts/wanderer-1-0-light.png)

*Screenshots show Wanderer’s sample workspace. See the [1.1.0 release notes](https://github.com/khayalsan/wanderer/releases/tag/v1.1.0) for what’s new.*

## What you can do

- **Browse your files.** Open tabs, restore your session, pin folders, and jump to paths with autocomplete. Switch between a list and a grid.
- **Arrange your workspace.** Resize and move Places, Tree, Details, and Terminal with Islands on or off. Make a custom theme and preview your colors as you edit.
- **Find and select.** Filter the current folder, drag from empty space to select, or restrict selection to specific file types. On Windows, search indexed locations from the toolbar and preview PNG and JPEG files.
- **Manage files.** Rename inline, copy, duplicate, and move files and folders. Send items to the Windows Recycle Bin or Linux Trash where supported. On Windows, organize by extension, merge folders, undo eligible batch moves, and browse tagged items.
- **Keep tools close.** Preview or edit plain text, browse ZIP contents, and open the built-in terminal with PowerShell on Windows or Bash on Linux.

<details>
  <summary>See Islands in Lagoon</summary>

  <img src="artifacts/wanderer-1-0-lagoon.png" alt="Wanderer in the Lagoon theme with Islands, two tabs, and a selected file in grid view">
</details>

## Install

[Wanderer 1.1.0](https://github.com/khayalsan/wanderer/releases/tag/v1.1.0) is the first release with a Linux download.

- **Windows x64:** [Download the installer](https://github.com/khayalsan/wanderer/releases/download/v1.1.0/Wanderer_1.1.0_x64-setup.exe). It is unsigned.
- **Linux x86-64:** [Download the AppImage](https://github.com/khayalsan/wanderer/releases/download/v1.1.0/Wanderer_1.1.0_amd64.AppImage), make it executable, and run it.

Check **Settings** for updates, or visit the [latest GitHub release](https://github.com/khayalsan/wanderer/releases/latest).

## Platform notes

On Windows, Home is the starting folder, not a browsing or writing boundary. Wanderer can copy files and folders dropped in from Explorer, but dragging items out to Explorer is not supported. Moving between supported Windows drives works for one regular file at a time and keeps a recoverable original on the source drive.

No account or cloud sync is required. Themes, pins, and session preferences stay on your device.

## Build from source

Wanderer uses Tauri, Rust, React, and TypeScript. The [development guide](docs/development.md) covers prerequisites, keyboard controls, and how to build the [Windows installer](docs/development.md#build-a-windows-installer-locally).
