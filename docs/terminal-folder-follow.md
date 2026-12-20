# Terminal folder follow

A new terminal starts in the folder shown in the main file pane. An open or
reopened terminal follows the latest confirmed folder while retaining its
process and scrollback. A hidden terminal is left alone. If a command is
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
