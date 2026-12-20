# Drives in Places

**Drives** lists recognized, already-mounted local volumes. It refreshes when the app regains focus, when Places reopens, or when you click **Refresh drives**. Selecting a drive opens its root in the current tab through the same checked folder navigation as other folders. The inventory doesn't grant file-action permissions, mount or eject anything, or open a network connection.

- **Windows:** Drive letters must have a local volume identity. Windows classifies each displayed entry as local, removable, optical, or RAM. Redirected/network letters, UNC paths, unlettered volumes, and folder-mounted volumes aren't opened by this feature. Not every removable device reports itself as removable.
- **Linux:** Wanderer reads the running process's mount table without scanning the listed folders. Regular local block-device mounts and ZFS appear when recognized; read-only mounts have a separate label. Network and auto mounts aren't promoted to Drives. Existing Places entries for other mount types, including already-mounted shares where previously listed, and existing pins are unchanged. **File System** remains the entry point for the root. The list doesn't test accessibility or support every filesystem.
- **Compatibility:** Opening an unavailable or recently removed volume uses the normal folder error. Refreshing doesn't close a tab already showing that volume. Use the system file manager to mount/unmount volumes or manage network connections.

Inventory reference: [Windows drive mask](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getlogicaldrives), [Windows drive types](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getdrivetypew), [Linux mount table](https://man7.org/linux/man-pages/man5/proc_pid_mountinfo.5.html).

## Native review

- On Windows check a fixed drive, removable media, and a disconnected mapped share. A share must not appear under Drives. Remove a test drive, refresh, and verify the tab still exists and ordinary navigation reports removal rather than granting access elsewhere.
- On Linux try an already-mounted removable test volume (including a mount path with spaces), an existing read-only mount, and a pre-existing unsupported or network mount. Drive refresh must not reach the network or replace Home, File System, and pins.
- Verify keyboard navigation, the Refresh drives button, entry labels at narrow widths, and focus-return refresh. Verify transfer, edit, and delete decisions still go through the existing checked paths.
