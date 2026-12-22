# Proposed fixed native label names

The namespaced roster adapter, Linux name-only scanner, verified Linux
snapshot reader, and Linux enrollment and append prototypes are dormant. None
has a normal profile caller or UI. The previous dormant subdirectory
prototype is separate and is not opened by any of these namespaced routes.

## Name discovery

The reserved v1 prefix is the raw ASCII byte sequence `tag-labels-v1-`.
Its only valid leaves are `tag-labels-v1-commit.lock` and contiguous
`tag-labels-v1-00000001.json` through at most `tag-labels-v1-00000256.json`.
Alternate ASCII case for this prefix is reserved but invalid. All other names,
including the old `tag-labels` directory, are opaque siblings. The roster reports
only names: an unverified lock name with zero revisions is not proof of enrollment.
The ASCII check does not detect every filesystem normalization or casefold alias.
A future reader must require the exact raw discovered leaf and exact final
spelling from its held descriptor. A publisher must use kernel no-replace and
verify the attached identity and spelling, even if a name alias escaped parsing.

The Linux scanner binds the exact existing native profile through checked
no-follow directories, verifies current-user ownership and exact mode
`0700`, and enumerates raw names from that held directory without opening or
statting any leaf. It bounds the **whole enumeration**, including ignored
siblings (2,048 entries and 512 KiB of raw name bytes), and requires complete
EOF. I/O errors, capacity overflow or a changed directory stamp/ancestor
binding refuse rather than return a partial roster. A valid lexical lock or
slot can still name a link or FIFO: the scanner grants no access to it.
Unrelated setting changes may invalidate one scan without authorizing any
record. Future transactions must compare checked ledger witnesses and directory
identity, not a shared profile's old mtime alone. A series of fixed filename
lookups would miss malformed leaves within the reserved prefix.

## Verified read-only snapshots

The explicit private reader can report uninitialized only after stable scans
find no reserved names in the exact bound profile. For a named lock it binds
a same-mount, owned, single-link, zero-byte 0600 regular file, holding its
shared nonblocking flock through record validation. A checked sole lock is
empty; a valid first record with no labels is still a revision. Only exact
reserved records from the valid roster can be opened: the same existing
bounded revision Index validates the entire contiguous chain. The reader
compares exact current names, held file identities and all snapshot bytes
again before returning a detached result.

Each roster pass must be complete and stable, including one short final
directory witness spanning record/byte rechecks through the last roster and
ancestor rebind. An unrelated preference name might make a strict scan refuse
while it is changing; a settled unrelated change between passes does not
count as a ledger change. A busy, replaced,
misbound, oversized or malformed store is not a partial snapshot. Shared
flock coordinates a future cooperating writer; it is not a claim of
authenticity, rollback prevention or protection against arbitrary
lock-ignoring same-UID actions. No parallel preference file or old-store
contents are checked as part of this read.

## Existing-store append prototype

A separate explicit proposal may use a single-use, short-lived receipt taken
from the same full checked snapshot with its exact held profile, lock, and
record witnesses. A detached snapshot or token alone cannot write. No
uninitialized store is enrolled implicitly. No lock is held across review.
At publication the same checked lock is exclusively reacquired, the exact
history and fresh stable roster are rechecked, and the next typed revision is
staged anonymously, file-synced and linked once without replacement. The
pre-link scan reserves room for that one name within the unchanged entry and
raw-byte budgets; an incompatible full profile refuses. No ordinary sibling's
data is used. Parent sync and exact held/bound publication checks follow while
the lock remains held. A reported successful link with failed proof is
uncertain, never a silent retry, cleanup, or rebase.

## Enrollment prerequisites

The isolated single-use operation may publish only the fixed zero-byte lock
in that already-held profile. It requires no reserved names and room for only
that fixed lock name within the unchanged entry and raw-byte budgets at review
and both stable pre-link checks. The reservation is not proof of enrollment
and does not include a revision. It stages an anonymous regular file on the same
mount, verifies private `0600`, ownership, zero bytes and zero links, then
exclusively flocks and syncs it **before** one no-replace link exposes its final
name. The
same lock is held through directory sync and complete recheck of binding,
identity, one link, zero size/mode and sole-lock roster. There is no named staging
or other fallback. After successful linking, later proof/sync failure reports
that enrollment may have initialized; this includes a sibling racing the last
stable scan and leaving the linked profile over capacity. There is no implicit
retry, removal, or repair.

A missing or non-`0700` profile (including ordinary older `0755` profiles) is
unavailable. Do not create the profile, silently chmod it, or read or migrate
the previous dormant store. No UI, discovery, onboarding, or storage is
enabled by this prototype. Enrollment itself does not append any revision.
The format allows up to 256 records, each at most 48 KiB; there is no compaction
or rollback/authenticity guarantee.
