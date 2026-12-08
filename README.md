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

Install Git, Node.js 24, Rust, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. Then clone the 1.1.0 source and install the JavaScript dependencies:

```sh
git clone --branch v1.1.0 --depth 1 https://github.com/khayalsan/wanderer.git
cd wanderer
npm ci
```

To run the desktop app locally: `npm run tauri dev`.

To build a package, run the command for your OS from the repository root:

**Windows x64** (PowerShell, NSIS installer):

```powershell
npm run tauri -- build --target x86_64-pc-windows-msvc --bundles nsis --no-sign -- --locked
```

Find the unsigned `*-setup.exe` in `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

**Linux x86-64** (Linux shell, AppImage):

```sh
npm run tauri -- build --bundles appimage -- --locked
```

Find the `.AppImage` in `src-tauri/target/release/bundle/appimage/`. See the [development guide](docs/development.md#run-locally) for more detail.

## License

Wanderer is licensed under the [MIT License](LICENSE).
