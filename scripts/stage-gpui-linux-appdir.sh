#!/usr/bin/env bash
# Local-only unpacked staging. Never executes the supplied program or installs it.
set -euo pipefail
export LC_ALL=C

fail() { printf 'AppDir staging: %s\n' "$*" >&2; exit 1; }
[[ $# == 2 ]] || fail 'Usage: bash scripts/stage-gpui-linux-appdir.sh /absolute/wanderer-gpui /private/new/Wanderer-GPUI.AppDir'
[[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] ||
  fail 'This smoke stages only a native x86-64 GNU/Linux executable; no arm or cross-arch claims.'
for tool in readelf realpath stat sha256sum desktop-file-validate install; do
  command -v "$tool" >/dev/null || fail "Required local tool missing: $tool"
done

binary=$1
dest=$2
[[ $binary == /* && $dest == /* && $binary != *[[:cntrl:]]* && $dest != *[[:cntrl:]]* ]] ||
  fail 'Choose two absolute paths without control characters.'
[[ ${binary##*/} == wanderer-gpui && -f "$binary" && ! -L "$binary" && -x "$binary" && -O "$binary" ]] ||
  fail 'Choose your own regular executable named wanderer-gpui from the native GPUI build.'
[[ $(realpath -e -- "$binary") == "$binary" ]] ||
  fail 'Use the canonical local executable path, without aliases or symbolic links.'
mode=$(stat -c '%a' -- "$binary")
(( (8#$mode & 07000) == 0 )) || fail 'Refusing a binary with special permission bits.'

parent=${dest%/*}
[[ -n $parent && ${dest##*/} == *.AppDir && ${dest##*/} != .AppDir && -d "$parent" ]] ||
  fail 'Choose a new named .AppDir in an existing private directory (use mktemp -d).'
[[ $(realpath -e -- "$parent") == "$parent" && -O "$parent" &&
   $(stat -c '%a' -- "$parent") == 700 ]] ||
  fail 'The destination parent must be canonical, caller-owned and mode 0700.'
[[ ! -e "$dest" && ! -L "$dest" ]] || fail 'The destination already exists; nothing was overwritten.'

check_elf() {
  local info
  info=$(readelf --file-header --program-headers -- "$1") || return 1
  [[ $info =~ Class:[[:space:]]+ELF64 &&
     $info =~ Machine:[[:space:]]+Advanced[[:space:]]Micro[[:space:]]Devices[[:space:]]X86-64 &&
     $info == *'Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]'* ]]
}
check_elf "$binary" || fail 'Expected an ELF64 x86-64 binary using the GNU/Linux loader.'
expected=$(sha256sum <"$binary")

root=$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
app_id=dev.khayal.wanderer.gpui
metadata="$root/gpui/packaging/linux"
icon="$root/src-tauri/icons/128x128@2x.png"
desktop-file-validate "$metadata/$app_id.desktop" ||
  fail 'Static desktop entry failed validation.'
[[ -f "$icon" ]] || fail 'Expected the checked-in 256 px source icon.'

# Plain mkdir is the no-replace claim on our requested leaf. A failed/partial
# stage is left inside this private parent, never merged, cleaned or retried.
mkdir -- "$dest" || fail 'Could not claim the new destination; nothing was overwritten.'
trap 'printf "AppDir staging did not finish. Partial directory (if any): %s\n" "$dest" >&2' ERR
install -d -- "$dest/usr/bin" "$dest/usr/share/applications" "$dest/usr/share/icons/hicolor/256x256/apps"
install -m 0755 -- "$binary" "$dest/usr/bin/wanderer-gpui"
check_elf "$dest/usr/bin/wanderer-gpui"
[[ $(sha256sum <"$dest/usr/bin/wanderer-gpui") == "$expected" &&
   $(sha256sum <"$binary") == "$expected" ]] ||
  fail 'The source or copy changed; the incomplete staging tree has no AppRun.'

install -m 0644 -- "$metadata/$app_id.desktop" "$dest/usr/share/applications/$app_id.desktop"
install -m 0644 -- "$icon" "$dest/usr/share/icons/hicolor/256x256/apps/$app_id.png"
ln -s -- "usr/share/applications/$app_id.desktop" "$dest/$app_id.desktop"
ln -s -- "usr/share/icons/hicolor/256x256/apps/$app_id.png" "$dest/$app_id.png"
ln -s -- "$app_id.png" "$dest/.DirIcon"
desktop-file-validate "$dest/$app_id.desktop"
install -m 0755 -- "$metadata/AppRun" "$dest/AppRun"
trap - ERR
printf 'Staged local AppDir (not an AppImage): %s\n' "$dest"
