# Terminal folder follow

A new terminal starts in the folder shown in the main file pane. An open or
reopened PowerShell or Bash session follows the latest confirmed folder while
retaining its process and scrollback. Command Prompt starts in the current
folder and does not follow later navigation. A hidden terminal is left alone. If a command is
running or the input is occupied, the move waits for a fresh primary prompt.

Wanderer uses a session-specific prompt signal and observes terminal input.
If it can't confirm an idle prompt, it leaves the shell alone. Changing the
shell's prompt integration or losing terminal output can suspend automatic
following; manual commands still work.

## Native review (Windows and Linux)

- Open the dock from folder A, then browse to B while the shell prompt is
  idle, without typing Enter. Verify its current directory is B and earlier
  output remains. Click back into the terminal and then another folder to
  cover focus reports. On Windows the visible command should be
  `cd -LiteralPath`.
- Hide the dock in B, browse to C, and reopen. Verify it goes to C without
  restarting. Repeat after manually changing the shell directory.
- Enter part of a command without pressing Enter, then navigate using the
  sidebar. The incomplete command must remain intact. Repeat with a slow
  command, navigation A → B → C, and an input-reading or nested program.
  No bytes should be sent into the running program. Where the tracker can
  confirm a new idle prompt, only C should be applied.
- Verify an actual function key, a paste, and an IME composition still defer
  following until a fresh empty prompt. Terminal-generated cursor and focus
  reports should not defer it.
- Include a folder with brackets, apostrophes or non-ASCII characters, rapid switches
  between tabs, and a folder still loading when the dock is opened.
- If the shell cannot signal a fresh prompt, confirm normal typing still
  works and nothing is injected. Check both Windows PowerShell with ConPTY
  and the Linux Bash PTY.

## Copy and Windows command lookup

Select text, then press **Ctrl+C** or **Ctrl+Shift+C** to copy. Without a
selection, **Ctrl+C** still interrupts the current command. The shortcut
copies selected text only; programs cannot ask Wanderer to write the clipboard.

On Windows, choose **Windows PowerShell** (default) or **Command Prompt**
under **Settings → System → Terminal**. The choice applies to the next new
session. Hiding the dock keeps the current shell and scrollback. End the
session before switching shells.

New Windows sessions use local absolute folders from Wanderer's Windows PATH,
after the fixed system tool directories. Relative and network paths are skipped. They do not run PowerShell profiles or Command Prompt AutoRun
scripts. If you install a tool while Wanderer is open, fully reopen Wanderer so
it can pick up the changed PATH. A path added only inside a separate CMD
session is not visible to Wanderer. If PowerShell can see npm but blocks
`npm.ps1` under its script policy, use `npm.cmd` or choose Command Prompt.

When checking a native build, verify that both shortcuts copy a multi-line
selection without interrupting the command. Verify that **Ctrl+C** without a
selection still interrupts and that **Ctrl+Shift+C** without a selection does
not. Resize the dock and scroll to the latest prompt: the last line should
have space above the bottom edge.

On Windows also open a folder with spaces, start both configured shells, and
check `node --version` and `npm.cmd --version` when Node is installed. Compare
a new session launched after restarting Wanderer with one opened before a
PATH change. Confirm changing the setting does not replace a live shell,
Command Prompt stays in its working directory on navigation, and PowerShell
still follows at an idle prompt.
