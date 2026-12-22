# Linux checked Copy review and private staging

This module is not wired to the UI or to single-file Copy. Preparation is
read-only. It produces a
short-lived, in-memory review of 2–8 explicitly nominated regular files in
one checked local folder and their original names in one distinct checked
local folder. Its display rows are not operation requests. It does not read
file contents, create a staging file, reserve a destination, publish anything,
or change permissions, associations, clipboard, history, or recovery.
Dropping a review simply closes its held file descriptors.

Source leaves are opened beneath the held folder without following links
and verified as regular files before a readable descriptor is opened from
the held object. Both folders and each source retain their checked
identities. Revalidation compares the held source and the current visible
leaf against the recorded identity and revision, verifies the visible folder
mappings, and checks each exact output name against the held destination
without following links. It refuses multiply linked files, special
permission bits, another owner, listed extended metadata or an unavailable
attribute check, system or recovery/staging paths, and collisions.
Review limits are 1 GiB per file and 4 GiB per set. Empty files are eligible.

## Staging only

An explicit worker call may consume a review into private staging of at most
256 MiB total per receipt, held only as long as its staged value is retained.
The full review, owner-readable/non-executable source mode, and every private
inode (including same group, verified ownership/mount, 0600 mode and no
extended metadata) must pass before content is read. Unsupported anonymous
staging or inherited extended metadata is refused without a named fallback.
Only checked source descriptors supply content. The worker streams in
bounded chunks, checks exact length and EOF, syncs and rereads each anonymous
file to verify its bytes, and rechecks source revisions and destination
vacancy. Any refusal or cooperative cancellation drops the entire partial
stage; it does not interrupt an in-flight syscall.

The anonymous inodes are opened with `O_TMPFILE | O_EXCL`: this stage deliberately
cannot be linked. No stage path, fd access, chmod, metadata finalization,
publication, path cleanup or retry API is present. Staged means verified
private bytes, **not** copied or visible. Dropping the staged value releases
all descriptors. Expired/stale reviews are ineligible to revalidate, and a
caller should discard rather than retain them.

Successful review or staging is not final metadata-preservation or
publication-compatibility proof. An empty extended-attribute listing does not
prove absence of attributes the caller cannot inspect. Staging reads may also
update source access times under the local filesystem policy. Neither point
is silently treated as preservation or publication authority. Revalidation is read-only and not a
filesystem lock. Linux names and case folding may differ by filesystem;
the review's duplicate check is conservative and cannot replace atomic
no-replace publication. A future Apply must separately consume the exact
held receipt once, privately stage from held source descriptors, prove
eligible metadata can be preserved, recheck before no-replace publication
and report verified, refused, uncertain and not-attempted rows distinctly.
Do not loop the path-based single-file API or add retries or rollback.

Native Linux synthetic tests:
`cargo test --offline --locked --manifest-path gpui/Cargo.toml --lib copy_review -- --test-threads=1`.
