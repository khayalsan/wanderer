<p align="center">
  <img src="assets/wanderer-icon.png" alt="" width="88" height="88">
</p>
<h1 align="center">Wanderer</h1>
<p align="center">A quiet desktop file manager with a compact toolbar, a clean file canvas, and details where you need them.</p>
<p align="center">
  <a href="https://github.com/khayalsan/wanderer/releases"><strong>Download for Windows x64</strong></a>
  · <a href="CHANGELOG.md">Changelog</a>
  · <a href="docs/development.md">Development</a>
</p>

![Wanderer in light mode, showing the Places sidebar, a folder in list view, and the Details pane](artifacts/wanderer-light-list.png)

## A closer look

- **Browse your way.** Jump between Places and breadcrumbs, switch between list and grid, and search the current folder. Current source also has independent tabs, typed paths, Pins, sorting, and faster large-folder navigation; these await a new installer.
- **Preview without leaving the folder.** Select a file to see its details. Press Space to preview supported plain text, or open a supported document or image in its default app.
- **Make it yours.** Choose System, Light, Dark, Linen, or Lagoon. Turn on Islands to give the sidebar, file canvas, and inspector more separation.
- **Manage files safely.** On Linux, rename and move regular files without replacing an existing file, or send them to the system Trash. On Windows, rename and move regular files inside your home folder; Recycle Bin remains unavailable. Select multiple regular files for batch Move on both systems, or batch Trash on Linux, with individual results. File actions remain disabled on macOS.

<details>
  <summary>See Islands in Lagoon</summary>

  <img src="artifacts/appearance-islands-lagoon-grid.png" alt="Wanderer in the Lagoon theme with Islands on and files displayed in a grid">
</details>

## Install the preview

1. Open [GitHub Releases](https://github.com/khayalsan/wanderer/releases) and choose a prerelease.
2. Download `Wanderer-<version>-windows-x64-setup.exe`. The release includes its SHA-256 checksum in `SHA256SUMS.txt` and a changelog. Compare the checksum before running the installer.

The Windows installer is unsigned. Windows CI tests file actions against synthetic fixtures and checks installation and startup; it verifies installed Rename, Move, and batch Move through Windows UI Automation when WebView2 debugging is unavailable. Ubuntu CI exercises the native app, including browsing, preview, Settings, and Linux file actions. There’s no automatic updater yet.

The downloadable **v0.4.0** preview includes multi-selection and batch file actions. Features added to the source since v0.4.0, including tabs, Path Bar and Pins, sorting, and large-folder improvements, are not in that installer yet.

## What Wanderer can access

The downloadable v0.4.0 preview browses your home folder. The 1.0.0 source can also browse checked local Windows drives, with Home as the starting point. Supported file actions use the checked local drive, including outside Home. Wanderer reads file names and metadata when you browse and a bounded text excerpt when you request Quick Preview. There’s no indexing, sync, telemetry, or permanent delete. Appearance preferences stay on your device.

Built with Tauri, Rust, React, and TypeScript. The [development guide](docs/development.md#build-a-windows-installer-locally) shows how to build a Windows installer from source.
