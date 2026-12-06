# Cross-drive Move (Windows design gate)

Same-drive Move uses the existing atomic, no-replace directory-entry rename.
Cross-drive Move is not an atomic rename. A verified copy is not yet a Move:
the original remains, and the UI must explicitly say both copies exist. Never
report copy-only success as a completed Move or transfer a tag based only on a
matching string path.

`cross_drive_move_windows.rs` is an **unregistered draft**, not available in
the app. It only stages, verifies, flushes and publishes a no-replace regular
file copy. It deliberately leaves the source in place. Folder trees, links,
special file attributes, nonmatching metadata, and files over 1 GiB are
rejected. A failed copy may leave a partial staging file; the error must name
that path so it can be reviewed, not silently removed.

Before wiring this to Move, add a current-user-only, durable operation journal
whose intent records the exact source identity, source and destination parent
identities, destination identity after publication, and a unique recovery
location. Create an exclusive recovery directory under the held source parent,
with restrictive ACL and a fresh no-replace name. Flush the journal intent
*before* the checked same-volume no-replace rename of the exact held source
handle into that directory. Append and flush the completed receipt afterward.
On any failure, preserve the recovery copy and report its path. Never fall
back to permanent deletion. The recovery copy must survive process exit and
make Undo/reconciliation possible. A source→destination tag transfer requires
this exact native receipt; existing same-volume ID matching cannot prove a
cross-volume identity transition. Do not claim tags follow across drives yet.

Native Windows verification is deferred with the project's testing hold.
