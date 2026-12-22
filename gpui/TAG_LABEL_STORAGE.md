# Proposed fixed native label names

The pure namespaced roster adapter and Linux name-only scanner are dormant.
Neither is an active profile route. The previous dormant subdirectory prototype
is separate and is not opened by the scanner.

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

## Enrollment prerequisites

A future explicit, single-use operation may publish only the fixed zero-byte
lock in that already-held profile. Require no reserved names at review and
again before publication. Stage an anonymous regular file on that same mount,
verify private `0600`, ownership, zero bytes and zero links, then exclusively
flock and sync it **before** one no-replace link exposes its final name. Keep
the same lock held through directory sync and complete recheck of binding,
identity, one link, bytes/mode and sole-lock roster. Never publish an unlocked
lock or attempt a named staging or other fallback. After successful linking,
later proof/sync failure means the lock was linked but enrollment needs
verification; never implicitly retry, remove, or repair it.

A missing or non-`0700` profile (including ordinary older `0755` profiles) is
unavailable. Do not create the profile, silently chmod it, or read or migrate
the previous dormant store. No UI, discovery, onboarding, or storage is
enabled by these notes. Revision retention stays at 256 records, each at
most 48 KiB; there is no compaction or rollback/authenticity guarantee.
