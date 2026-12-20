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

*Screenshots show Wanderer’s sample workspace. See the [1.4.0 release notes](https://github.com/khayalsan/wanderer/releases/tag/v1.4.0) for what’s new.*

## What you can do

- **Browse your files.** Open tabs, restore your session, pin folders, and jump to paths with autocomplete. Switch between a list and a grid.
- **Arrange your workspace.** Browse two folders in independently dockable panes. Drag files between them or from the Tree, and resize or redock panels with Islands on or off.
- **Find your files.** Filter the current view by extension or folders, search names in subfolders, or open a subfolder directly from the breadcrumb menu.
- **Manage files.** Rename inline, copy, duplicate, and move files and folders. Send items to the Windows Recycle Bin or Linux Trash where supported. On Windows, organize by extension, merge folders, undo eligible batch moves, and browse tagged items.
- **Keep tools close.** Zoom and pan in Quick Preview, crop or rotate photos and save a PNG copy, edit plain text, or browse ZIP files. The built-in terminal follows the current folder at an idle prompt.

<details>
  <summary>See Islands in Lagoon</summary>

  <img src="artifacts/wanderer-1-0-lagoon.png" alt="Wanderer in the Lagoon theme with Islands, two tabs, and a selected file in grid view">
</details>

## Install

- **Windows x64:** [Download the unsigned 1.4.0 installer](https://github.com/khayalsan/wanderer/releases/download/v1.4.0/Wanderer_1.4.0_x64-setup.exe).
- **Linux x86-64:** Check the [1.4.0 release assets](https://github.com/khayalsan/wanderer/releases/tag/v1.4.0#assets) for an AppImage. Until it’s available, use the [1.1.0 AppImage](https://github.com/khayalsan/wanderer/releases/download/v1.1.0/Wanderer_1.1.0_amd64.AppImage) or build 1.4.0 from source below. Make the AppImage executable before running it.

Check **Settings** for updates, or visit the [latest GitHub release](https://github.com/khayalsan/wanderer/releases/latest).

## Platform notes

Home is the starting folder, not a browsing or writing boundary. In 1.4.0, dragging files or folders out to your system file manager copies them. Moves between supported drives handle files, folders, and mixed selections while keeping a recoverable original on the source drive.

No account or cloud sync is required. Themes, pins, and session preferences stay on your device.

## Build from source

Install Git, Node.js 24, Rust, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. Then check out the source for your platform and install the JavaScript dependencies.

**Windows:** Use the published `v1.4.0` tag.

```sh
git clone --branch v1.4.0 --depth 1 https://github.com/khayalsan/wanderer.git
cd wanderer
npm ci
```

**Linux:** Use the [1.4.0 source with the Linux build fix](https://github.com/khayalsan/wanderer/commit/93e4368072048a94f93bc7082e619655fe320b49). The published `v1.4.0` tag predates that fix.

```sh
git clone https://github.com/khayalsan/wanderer.git
cd wanderer
git switch --detach 93e4368072048a94f93bc7082e619655fe320b49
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
