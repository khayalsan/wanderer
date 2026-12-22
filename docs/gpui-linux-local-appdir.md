# Local Linux GPUI AppDir smoke

This is a developer check of the unpacked application and launcher metadata.
It does not build an AppImage, install a package, register desktop files,
publish anything, or change the Tauri build. The directory contains one locally
built native binary, a relative launcher, and the stock application icon. It
depends on the host's runtime; do not distribute it as a portable bundle.

## Stage from a trusted local build

From the repository root in Bash, with the locked Rust dependencies already
cached and the local GPUI build prerequisites in place:

```bash
cargo build --offline --locked --manifest-path gpui/Cargo.toml --features ui --bin wanderer-gpui
binary="$(realpath -e "${CARGO_TARGET_DIR:-gpui/target}/debug/wanderer-gpui")"
private="$(mktemp -d)"
appdir="$private/Wanderer-GPUI.AppDir"
bash scripts/stage-gpui-linux-appdir.sh "$binary" "$appdir"
```

If your Cargo configuration sets a target directory, use that build's exact
binary path. For a release-profile **local** smoke, build with `--release`
and point to the corresponding `release/wanderer-gpui`; this is still not a
public release. Use the named binary you just built, not an arbitrary download.
The script verifies canonical paths, ELF64 GNU/Linux x86-64, and the copied
bytes. This is not a provenance/signature check. It requires an existing
caller-owned mode-0700 parent; supply a new absolute `.AppDir` destination.
It does not claim aArch64 or cross-built support and won't replace an existing
destination. On failure, any partial staging stays under that private parent.

The staged `dev.khayal.wanderer.gpui.desktop` matches the GPUI application ID,
with `Exec=wanderer-gpui`, no file/URL fields or associations, and
`Terminal=false`. It reuses the checked-in 256 px
`src-tauri/icons/128x128@2x.png` by copying it into the standard hicolor path.
`AppRun` resolves its own directory and runs the bundled binary directly;
neither launcher sets a profile or a library search path.

## Run in a disposable native session

Use an existing isolated X11 display and graphics stack. Point the launched
process at synthetic home and XDG directories; do not register this entry in a
real desktop session or double-click an unrelated application. In Bash:

```bash
mkdir -m 700 "$private"/{home,config,data,cache,runtime}
mkdir -p "$private/home/Smoke Folder"
printf 'synthetic fixture\n' > "$private/home/Smoke Folder/sample.txt"
export HOME="$private/home" XDG_CONFIG_HOME="$private/config" XDG_DATA_HOME="$private/data"
export XDG_CACHE_HOME="$private/cache" XDG_RUNTIME_DIR="$private/runtime"

desktop-file-validate "$appdir/dev.khayal.wanderer.gpui.desktop"
"$appdir/AppRun" "$HOME/Smoke Folder"
```

Close that window before the second launch. To check the same static desktop
file through GIO, prepend the staging binary directory for this command alone
(no menu registration or install):

```bash
PATH="$appdir/usr/bin:$PATH" gio launch "$appdir/dev.khayal.wanderer.gpui.desktop"
```

Verify the actual window title and X11 `WM_CLASS` via `xprop` on the test display,
`/proc/<pid>/exe` resolving to the staged binary, and navigation/preview of the
synthetic folder. Check that startup, any optional smoke settings, and clean
close remain in the disposable profile. Move the whole unpacked directory to
another path and repeat the direct launcher; the file references are relative.

## What this does not establish

- Inspect the exact staged ELF (`readelf -d`, `readelf -V`, and local dependency
  resolution). The development x86-64 ELF checked on Debian 13/glibc 2.41
  has strong version references through `GLIBC_2.35`, weak optional
  `GLIBC_2.39` references, and links
  `libxcb`, `libxkbcommon`, `libxkbcommon-x11`, and GNU runtime libraries.
  That is one build, not a guaranteed compatibility floor for a future build.
  The loader list misses dynamically supplied graphics (e.g. Vulkan and its
  ICD), compositor/keyboard/font services and optional desktop integration.
  A test software Vulkan driver is a harness dependency, not a bundled driver.
- Linux Open With/default associations intentionally use trusted host GIO
  libraries, and a desktop terminal or desktop search provider can be absent.
  Do not copy a GIO substitute or set a bundle-wide library path to circumvent
  those checks. An unpacked launcher smoke does not verify shell menu icon
  resolution, installed launcher integration, Wayland, portable/glibc
  compatibility, GPU variation, AppImage extraction or mount/FUSE behavior.
  Those require separate native/distro smoke with a real packaging runtime.
- Do not run the 1.5 Tauri bundler, updater helpers, signing, feed/manifest
  tools, GitHub Actions, or release uploads for this recipe. The old Tauri
  `.AppImage`, `.sig`, and `latest.json` are a separate release contract.
