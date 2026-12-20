# Drives in Places

**Drives** lists recognized, already-mounted local volumes. It refreshes when the app regains focus, when Places reopens, or when you click **Refresh drives and shares**. Selecting a drive opens its root in the current tab through the same checked folder navigation as other folders. The inventory doesn't grant file-action permissions, mount or eject anything, or open a network connection.

- **Windows:** Drive letters must have a local volume identity. Windows classifies each displayed entry as local, removable, optical, or RAM. Redirected/network letters, UNC paths, unlettered volumes, and folder-mounted volumes aren't opened by this feature. Not every removable device reports itself as removable.
- **Linux:** Wanderer reads the running process's mount table without scanning the listed folders. Regular local block-device mounts and ZFS appear when recognized; read-only mounts have a separate label. Network and auto mounts aren't promoted to Drives. Existing Places entries for other mount types, including already-mounted shares where previously listed, and existing pins are unchanged. **File System** remains the entry point for the root. The list doesn't test accessibility or support every filesystem.
- **Compatibility:** Opening an unavailable or recently removed volume uses the normal folder error. Refreshing doesn't close a tab already showing that volume. Use the system file manager to mount/unmount volumes or manage network connections. **Safe removal help** beside Drives explains where to eject a drive in the operating system; the help itself never touches a device.

## Shares

Already-mounted SMB, NFS, and SSHFS folders on Linux can appear under **Shares**. These rows open the existing mount point through normal folder navigation. The inventory does not open the folder, probe the server, mount it, or prompt for credentials. Existing Places shortcuts remain available. Virtual share collections that would require directory enumeration (such as GVfs), automount placeholders, and other unrecognized types aren't discovered here.

On Windows, an OS-advertised mapped drive letter is informational and labeled **File Explorer only**. No UNC address is requested or displayed. Windows still uses local-volume checks when opening folders, so there is no button to open a mapped drive. Unreported or disconnected mappings may not appear. Use File Explorer to browse them or reconnect.


Planned native work: [safe removal](safe-removal-design.md) and [read-only Windows mapped share browsing](windows-mapped-shares-design.md).

Inventory reference: [Windows drive mask](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getlogicaldrives), [Windows drive types](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getdrivetypew), [Linux mount table](https://man7.org/linux/man-pages/man5/proc_pid_mountinfo.5.html).

## Native review

- On Windows check a fixed drive, removable media, and mapped shares. A mapped drive must not appear under Drives or have a clickable row under Shares. Remove a test drive, refresh, and verify the tab still exists and ordinary navigation reports removal rather than granting access elsewhere.
- On Linux try an already-mounted removable test volume (including a mount path with spaces), an existing read-only mount, and a pre-existing unsupported or network mount. Drive refresh must not reach the network or replace Home, File System, pins, and existing mount shortcuts. An explicitly selected already-mounted Linux share still uses ordinary checked navigation.
- Verify keyboard navigation, the Refresh drives button, entry labels at narrow widths, and focus-return refresh. Verify transfer, edit, and delete decisions still go through the existing checked paths.
