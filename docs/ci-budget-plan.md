# CI budget plan

This local patch changes **when** the existing native checks run. It does not
change their test commands, runner types, installer contents, release version,
or branch protection. Routine checks run locally while hosted compute is
limited. No workflow in this patch runs without an explicit dispatch.

| Event | Before | With this patch |
| --- | --- | --- |
| Draft PR opened or synchronized | Ubuntu desktop check and Windows installer build/install; legacy Windows UIA on its matching paths | No hosted job |
| PR marked ready or reopened | Ubuntu desktop and Windows installer again | No hosted job |
| Ordinary merge to main | No native job unless `CHANGELOG.md` changed | No hosted job |
| Merge to main changing `CHANGELOG.md` | Windows installer build/install and automatic release publication | No hosted job |
| Tag or release event | No workflow trigger | No workflow trigger |
| Manual candidate verification | Windows preview already available; Ubuntu ran automatically | Explicit Ubuntu or Windows workflow, checked against a full 40-character commit SHA |
| Manual release publication | Rebuilt Windows installer in the publishing run | Can reuse a successful exact-main-SHA installer artifact from the same workflow, or build and test in the publishing run |

Run routine checks from a candidate checkout, as appropriate to its changes:

```bash
npm ci
npm run build
node --test scripts/verify_tab_navigation.mjs scripts/verify_sort_entries.mjs
python3 scripts/verify_ci_events.py
```

For deliberate native verification, dispatch `native-pr.yml` or
`windows-preview.yml` at the candidate ref with `expected_sha` equal to that
ref's full checked-out commit. The jobs reject a mismatch before building.
The Ubuntu job retains its Tauri, WebDriver, Rust, and native window checks.
The Windows job retains the Rust tests, NSIS build, installed app checks, and
private checksum artifact. `windows-installed-uia.yml` is also manual and
continues to check the published v0.3.0 installer with its pinned checksum.

Publication requires an explicit `windows-preview.yml` dispatch on `main`
with `publish_release=true` and the exact main SHA. To reuse an unchanged
installer, provide `reuse_installer_run_id` from a successful preview run of
the **same SHA on main**. The publisher checks the prior run's repository,
workflow ID, branch, completed success result, and commit, then downloads the commit-named
artifact. It independently checks the version, tag, installer filename,
`SHA256SUMS.txt`, asset bytes, and changelog before and after publishing.
Without a reuse ID, the publication run builds, installs, tests, and checksums
the installer itself. It will not reuse an artifact from a feature branch or
a different commit. The existing release job's narrow write permissions
remain confined to publication.

Local validation: `python3 scripts/verify_ci_events.py` parses every workflow
and asserts the trigger matrix, exact-SHA input, and release guard. It also
rejects synthetic stale and malicious run metadata (wrong repository, SHA,
branch, event, status, result, or workflow ID). It cannot
execute GitHub expressions or prove a Windows/Ubuntu runner will pass; the
first deliberate hosted run remains the native verification gate. No hosted
run is part of this patch preparation.
