# Named workspace storage

The separate GPUI workspaces file accepts explicitly named snapshots of tab
paths, folder views, the active pane, split sizes, and dock placement. Names
are bounded and case-insensitive for duplicate detection. Saving cannot
replace an existing name implicitly. Conflicting or corrupt/future writes
are refused using the checked atomic profile writer.

This is a storage-only slice. Opening a workspace must first retire
outstanding navigation, pinned and search requests from the old view. Do not
replace the live `Panes` with a rehydrated value without a window-wide
generation check: pane and tab identifiers can repeat across snapshots.
Open saved paths with the normal checked reader; unavailable paths remain
references. Never copy the session file over or replay a stored operation.

The Linux tests cover valid round trips, resting session preservation,
unavailable paths, and refusal of corrupt, future, and stale writes. The
Windows core cross-compiles; native workspace UI does not exist yet.
