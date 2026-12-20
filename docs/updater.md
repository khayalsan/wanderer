# Signed in-app updates

Wanderer 1.5.0 is the first updater-capable release. Earlier installations must
install it once manually. Official Windows x64 NSIS and Linux x86-64 AppImage
builds use the same Tauri updater key and a stable GitHub Releases feed. An
unconfigured source build still has the manual release checker; it cannot
install from the feed. This does not add support for package-managed Linux
installs.

Configured builds check after startup and every six hours while the app is
open. Users can turn that off in Settings. **Update and restart** downloads,
verifies, and installs the package without opening a browser or asking the
user to locate an installer. A foreground restart is never automatic just
because a new version was found. Close the terminal and finish editing or
transfers before installing.

## Create the key once

Run this from the repository root after `npm ci`. Choose a password and keep a
secure backup of both files. The same key must be retained for later releases:
installed apps trust the public key built into them.

```sh
npm run tauri -- signer generate -w "$HOME/.tauri/wanderer.key"
node scripts/prepare-updater.mjs config "$HOME/.tauri/wanderer.key.pub" .update-build.json
```

PowerShell can use the same commands with `$HOME/.tauri/...` in quotes. Copy
only the public key to shared docs or discussions. Never commit, upload as a
release asset, or paste the private key or password. Transfer it between build
machines only through your own secure secret-management process. The generated
build config contains only the public key and public feed URL.

## Build and publish locally (no GitHub Actions)

On each build machine, set `TAURI_SIGNING_PRIVATE_KEY` to the path of the same
private key and set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in the session if the
key is encrypted. For example, in PowerShell the path variable is
`$env:TAURI_SIGNING_PRIVATE_KEY = "$HOME/.tauri/wanderer.key"`; in an Arch shell
use `export TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/wanderer.key"`. Avoid typing
or storing the password in shell history. Unset both variables after building.

Windows PowerShell:

```powershell
npm ci
npm run tauri -- build --config .update-build.json --target x86_64-pc-windows-msvc --bundles nsis -- --locked
```

Arch Linux:

```sh
npm ci
npm run tauri -- build --config .update-build.json --bundles appimage -- --locked
```

Use the same source revision for both packages. Confirm that each binary has an
adjacent Tauri `.sig` file. This signature authorizes an update in Wanderer; it
is separate from Windows Authenticode and does not remove SmartScreen warnings.
Do not use an unsigned configuration for the updater-enabled release.

Copy the two signature files into the same local folder and run from the repo
root (use the full paths if they aren't in your current folder):

```sh
node scripts/prepare-updater.mjs manifest Wanderer_1.5.0_x64-setup.exe.sig Wanderer_1.5.0_amd64.AppImage.sig latest.json
```

Attach both binaries, both signatures, and `latest.json` to the same stable
GitHub release. Prepare all five assets before making the release latest. The
manifest links to those exact versioned filenames; don't swap binaries after
generating their signatures. Don't publish a development manifest or a
prerelease as the stable feed. A future version must use the same signing key
and a higher version.

## Native release check

Use a disposable, writable AppImage and a disposable Windows install. Rehearse
on an authorized separate HTTPS endpoint before publishing. Use a disposable
keypair, not the release key, and two scratch source versions on each platform
(for example 1.5.0 followed by 1.5.1). Keep the version files consistent within
each checkout; do not tag or publish those rehearsal versions in Wanderer's
public releases.

Generate the build override using the **test** public key and the staging
manifest URL. Set the Tauri signing environment variables to the test key on
each build machine and pass `--config .update-preview.json` instead of the
stable override for both versions:

```sh
node scripts/prepare-updater.mjs preview-config "$HOME/.tauri/wanderer-preview.key.pub" .update-preview.json https://staging.example.test/wanderer/latest.json
```

From the higher-version checkout, generate the manifest with that version's
test signatures and the staging directory that will contain both binaries:

```sh
node scripts/prepare-updater.mjs preview-manifest Wanderer_1.5.1_x64-setup.exe.sig Wanderer_1.5.1_amd64.AppImage.sig latest.preview.json https://staging.example.test/wanderer/v1.5.1/
```

Replace the example host with a reachable, trusted staging endpoint. Stage both
binaries before putting the manifest at the URL embedded in the override. If
there is no authorized endpoint, defer the native rehearsal. Do not substitute
the stable feed or relax TLS checks. Before a public build, confirm the build
override contains the stable GitHub URL and the production public key.

Confirm a same-version check says current, a newer version installs only after
**Update and restart**, and the app reopens at the new version. Verify tabs,
preferences, and an existing **File activity** entry survive the upgrade. Confirm a
missing platform, an unavailable feed, and an artifact with a mismatched
signature cannot install. Test that an open terminal, edits, and active file
operations prevent installing; test turning automatic checks off as well.
Check both executables natively. Publishing a feed or building binaries does
not by itself verify the upgrade path. The updater requires Tauri’s signature to bind the exact advertised version.
