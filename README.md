<p align="center">
  <img src="assets/wanderer-icon.png" alt="" width="88" height="88">
</p>

<h1 align="center">Wanderer</h1>

<p align="center">A desktop file manager with tabs, dockable split panes, and a built-in terminal and text editor.</p>

<p align="center">
  <a href="https://github.com/khayalsan/wanderer/releases/latest"><strong>Download</strong></a>
  · <a href="CHANGELOG.md">Changelog</a>
  · <a href="docs/development.md">Build from source</a>
</p>

> **GPUI migration branch:** This branch contains the native Wanderer 2.0 preview and keeps 1.x as the reference. [Run the preview and see the parity checklist](docs/gpui-migration.md). The downloads below are the stable 1.x release.

```sh
cargo run --locked --manifest-path gpui/Cargo.toml --features ui
```

![Wanderer 1.5 browsing two folders side by side in a sample workspace](artifacts/wanderer-1-5-workspace.png)

*Screenshots show the 1.5 interface with sample files. See the [1.5.0 release](https://github.com/khayalsan/wanderer/releases/tag/v1.5.0) for what’s new.*

## What you can do

- **Browse and arrange.** Open tabs, pin folders, and switch between list and grid views. Resize file items with Ctrl+scroll, compare two folders side by side, or save a named workspace to open later.
- **Find files.** Filter by type, extension, date, and size. Search names or text in subfolders, save searches for later, or use indexed search where supported.
- **Manage files.** Copy, move, and rename files and folders. Preview batch renames before applying them, and review recent operations in File Activity. Undo is available for eligible operations in the current session.
- **Keep tools close.** Preview images, PDFs, and supported audio and video. Edit plain text, browse ZIP files, or use the built-in terminal. Calculate folder sizes on demand or turn on automatic sizing.
- **Make it yours.** Choose a theme and a separate logo color, customize shortcuts, and rearrange the Places, Tree, Details, and Terminal panels.

<details>
  <summary>See themes and logo colors</summary>

  <img src="artifacts/wanderer-1-5-settings.png" alt="Wanderer 1.5 Settings showing theme choices and logo colors">
</details>

## Install

- **Windows x64:** [Download the 1.5.0 installer](https://github.com/khayalsan/wanderer/releases/download/v1.5.0/Wanderer_1.5.0_x64-setup.exe).
- **Linux x86-64:** [Download the 1.5.0 AppImage](https://github.com/khayalsan/wanderer/releases/download/v1.5.0/Wanderer_1.5.0_amd64.AppImage), make it executable, and run it.

Install 1.5 manually if you’re upgrading from 1.4 or earlier. On official 1.5 builds, check for signed in-app updates in **Settings**.

## Platform notes

Home is the starting folder, not a browsing or writing boundary. Dragging files or folders out to the system file manager copies them. Moves between supported drives keep a recoverable original on the source drive.

On Windows, the title bar follows your theme, the terminal can use PowerShell or Command Prompt, and the existing per-user Wanderer desktop shortcut can match your logo color.

No account or cloud sync is required. Themes, pins, and session preferences stay on your device.

## Build from source

Install Git, Node.js 24, Rust, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
git clone --branch v1.5.0 --depth 1 https://github.com/khayalsan/wanderer.git
cd wanderer
npm ci
```

To run the desktop app locally: `npm run tauri dev`.

To build a package without configuring in-app update signing:

**Windows x64** (PowerShell, NSIS installer):

```powershell
npm run tauri -- build --target x86_64-pc-windows-msvc --bundles nsis --no-sign -- --locked
```

Find the `*-setup.exe` in `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`.

**Linux x86-64** (Linux shell, AppImage):

```sh
npm run tauri -- build --bundles appimage -- --locked
```

Find the `.AppImage` in `src-tauri/target/release/bundle/appimage/`. See the [development guide](docs/development.md#run-locally) for details or the [updater guide](docs/updater.md) to build signed updater packages.

## License

Wanderer is licensed under the [MIT License](LICENSE).
