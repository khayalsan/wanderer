# Linux checked Copy review (read-only)

This module is not wired to the UI or to single-file Copy. It prepares a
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
Limits are 1 GiB per file and 4 GiB per set. Empty files are eligible.

A successful review is not permissions-, metadata-preservation-, or
publication-compatibility proof. Revalidation is read-only and not a
filesystem lock. Linux names and case folding may differ by filesystem;
the review's duplicate check is conservative and cannot replace atomic
no-replace publication. A future Apply must separately consume the exact
held receipt once, privately stage from held source descriptors, prove
eligible metadata can be preserved, recheck before no-replace publication
and report verified, refused, uncertain and not-attempted rows distinctly.
Do not loop the path-based single-file API or add retries or rollback.

Native Linux synthetic tests:
`cargo test --offline --locked --manifest-path gpui/Cargo.toml --lib copy_review -- --test-threads=1`.
