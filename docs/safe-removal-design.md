# Wanderer 1.5: safe removal design and acceptance

**Decision:** In 1.5, keep Drives and Shares read-only and give users the OS safe-removal route. Do not ship a native Eject action yet. Wanderer’s current inventory identifies browsing locations, not an ejectable physical device or its full removal scope. This is a design and future acceptance plan, not a claim that either native route was tested.

## Safe 1.5 step

Add **Safe removal help** to Drives (not Shares) as an optional info disclosure, with OS-specific copy:

- **Windows:** Finish transfers and close files on the drive. Use **Safely Remove Hardware and Eject Media** in the Windows notification area. Wait for Windows to say it is safe to unplug.
- **Linux:** Finish transfers and close files on the drive. Use **Eject** or **Safely Remove** in your desktop file manager if offered. If the desktop says it is busy, close the app using it and retry. Don’t force removal. An **Unmount** result alone doesn’t mean a multi-volume device is safe to unplug.

The help entry must not run a command, open a device, request credentials, or infer removability or success from the listing. Preserve Drives refresh and navigation.

## Native design gate

Use a distinct **Safely remove device** action, not an action on a share, drive letter, path, or partition alone. A short-lived, single-use native review identifies the device, visible volumes, and exact removal scope. Bind the review to the current device generation and recompute scope immediately before the request. Reject changed, expired, incomplete, or ambiguous reviews. Never auto-retry.

| Platform | Identity and scope | OS action and result |
| --- | --- | --- |
| Windows | Start with the checked local volume GUID and drive-mapping verifier in `workspace_paths_windows.rs`. Map the GUID’s disk extents to one current disk interface and PnP device instance. Disk number, drive letter and device description alone are not stable identity. Reconcile all partitions and mountpoints, including unlettered/hidden volumes and storage descendants of the removal node. Require verified removability and no other partition or device in scope. Don't choose a broader USB parent because its child isn't ejectable. | Use the OS PnP safe-removal path, `CM_Request_Device_EjectW`, and its return/veto codes (`CONFIGRET`, `PNP_VETO_TYPE`). Release Wanderer’s inspection handles before the request so they don’t veto it. No escalation or raw eject/dismount substitute. |
| Linux | Match the exact checked mount ID and device major:minor to UDisks2 `Block.DeviceNumber`, backing `Drive`, and `Filesystem.MountPoints`. Bind the result to the current service owner/device generation. Recheck partitions, other mounts, system/encrypted/multi-device mappings, and `SiblingId`/shared hardware. Require one proven removable device and one unambiguous local filesystem. A directory under `/media` or `/run/media` proves nothing by itself. | UDisks2 `Drive.Eject` is for ejectable media; `Drive.PowerOff` is whole-device safe removal and can affect a sibling reader. Use neither where scope cannot be proved. A future **Unmount** action must be separate, target only the reviewed filesystem, never force, and not report safe unplug. If authorization would require interaction, decline and direct users to the OS UI. |

Exclude shares/UNC/remote letters, root/system volumes, unclassified targets, and devices whose sibling scope can’t be enumerated. No network discovery, reconnect, mount, credential collection, forced unmount, or raw eject IOCTLs.

## Interlock, veto, and state

1. Direct eject first needs a **native** operation interlock. All file transfer/write entry points must participate: same/cross-volume moves, paste/drop, batch/Undo, archive work, editor saves, and async cleanup/publication. Hold the eject reservation through the OS decision and inventory reconciliation. Start with a conservative global transfer guard if per-device ownership cannot be proved. The web UI is not the authority.
2. Refuse while a relevant terminal, unfinished editor operation, or preview/background read is using the target if it can’t safely quiesce. Do not kill a terminal, discard work, silently close tabs, or cancel transfers. Prevent new app work on the reserved scope. Let the OS veto external busy handles; don’t override it.
3. On veto or denial, leave tabs/layout/history unchanged, release the reservation, and explain what to close or where to use the OS UI. On explicit success, refresh inventory and mark tabs for the removed identity unavailable; don’t silently open a new device at the reused path. If the result is ambiguous or partly complete, don’t say “safe to unplug.” Show what can be confirmed and hand off to the OS. No remount, hardware rollback, or automatic second attempt.

## Foundation in source

`src-tauri/src/safe_removal.rs` defines an internal activity lease, an exclusive reservation, and a single-use native review that rejects incomplete topology, changed identity, and active work. It has no device adapter or IPC entry point. File mutation commands, batch/Undo, cross-volume work, native drag/import, archive work, editor saves, and the embedded terminal now hold activity leases through their actual work or session cleanup. An IPC waiter ending does not release a lease that a worker still owns.

Do not enable direct removal from this foundation alone. Both platform adapters still need to collect and independently prove the native observations above; `drive_places.rs` remains only passive browse inventory. Audit long-running previews/readers, pending native reviews with held file descriptors, and unsaved UI work before exposing a reservation. Prove native post-request identity reconciliation separately. External processes and other Wanderer instances require the OS busy veto. Until then **Safe removal help** remains the only removal UI.

## Acceptance before enabling an action

Use mocked Windows PnP and Linux UDisks adapters first. Future native smoke checks need authorization and disposable, backed-up media. Never use a system disk or live share.

- **Eligible:** One identified removable device and one filesystem. The adapter receives one request only after explicit confirmation. Success reconciles the same device, not just its letter or path.
- **Collateral/unsupported:** Two partitions (one unlettered or unmounted), sibling reader slots, multiple mounts, ambiguous devnode, multi-disk extent, system volume, and a mapped/UNC/network share. None reaches the eject adapter.
- **Stale:** Reuse the drive letter, mount path, device number, or service owner after review; also change the partition inventory. Reject without sending a request or replacing the tabs.
- **Busy and race:** Race a transfer start and removal reservation in both orders; cover paste/drop, archive work, editor save, and a held terminal/preview. Only one may reserve the scope. An external handle returns busy/veto without force.
- **Denial and disconnect:** Authorization denial, timeout, adapter loss or removal during confirmation leaves a recoverable UI. No retry, remount, new target, or false safe-unplug message.
- **Fallback:** Keyboard users can reach and dismiss help. It performs no device action and remains useful with no UDisks service or no uniquely identifiable device.

References: [Windows safe-removal instructions](https://support.microsoft.com/en-us/windows/hardware/safely-remove-hardware-in-windows), [PnP safe removal and veto](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_request_device_ejectw), [Windows volume disk extents](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_volume_get_volume_disk_extents), [GNOME safe removal](https://help.gnome.org/gnome-help/files-removedrive.html), [UDisks drive operations](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Drive.html), [UDisks block properties](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Block.html), [UDisks filesystem operations](https://storaged.org/doc/udisks2-api/latest/gdbus-org.freedesktop.UDisks2.Filesystem.html).
