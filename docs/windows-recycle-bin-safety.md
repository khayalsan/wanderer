# Windows Recycle Bin safety decision

Wanderer 0.4 keeps Windows Trash unavailable. The supported file actions require a
recoverable-only outcome; a permanent-delete fallback is unacceptable. Microsoft
[documents `FOFX_RECYCLEONDELETE`](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-setoperationflags)
as a request to send a file to the Recycle Bin, while `FOF_ALLOWUNDO` preserves
undo information only **if possible**. The same API exposes
`FOF_WANTNUKEWARNING` because a delete may destroy an item instead of recycling
it. A warning or user cancellation is not a recovery guarantee.

[`PostDeleteItem`](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperationprogresssink-postdeleteitem)
can report a null newly created item when deletion was final, and
[`GetAnyOperationsAborted`](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-getanyoperationsaborted)
can report an aborted operation. Both are observed after the operation.
Neither can prevent an irreversible outcome. A successful disposable fixture
proves only that one configuration recycled once; a preflight cannot guarantee
the state remains available through deletion. The older
[`SHFileOperationW`](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shfileoperationw)
adds cancellation ambiguity.

Until a fail-closed, documented recovery-only mechanism can be verified for
supported Windows configurations, the Windows UI and command continue to deny
Trash. Linux uses its existing same-volume FreeDesktop Trash path with a restore
record and no permanent-delete fallback. No machine settings or personal files
were changed to reach this decision.
