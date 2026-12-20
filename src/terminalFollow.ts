type XtermInputCore = {
  _core?: { coreService?: { onUserInput?: (listener: () => void) => { dispose(): void } } };
};

/** xterm 6.0.0 tags keyboard, paste and IME data before emitting public
 * onData. Focus/cursor reports share onData but aren't shell line edits.
 * If the pinned hook changes, fall back to tracking every byte as input. */
export function watchTerminalUserInput(terminal: unknown) {
  const core = (terminal as XtermInputCore)._core?.coreService;
  let user = false;
  const subscription = typeof core?.onUserInput === "function"
    ? core.onUserInput(() => { user = true; }) : undefined;
  return {
    take() {
      const fromUser = !subscription || user;
      user = false;
      return fromUser;
    },
    dispose() { subscription?.dispose(); },
  };
}

/** A prompt is not sufficient on its own: the user may already be typing or
 * have submitted another line before the PTY output reaches the renderer. */
export class TerminalPromptState {
  private sawFirstPrompt = false;
  private submitted = 0;
  private partial = false;
  private outputUncertain = false;

  get ready() {
    return this.sawFirstPrompt && !this.outputUncertain && !this.partial && this.submitted === 0;
  }

  input(value: string) {
    if (value === "\r" || value === "\n") {
      this.submitted++;
      this.partial = false;
    } else if (value === "\x03") { // A user-issued Ctrl+C asks the shell to clear the line.
      this.submitted = Math.max(1, this.submitted);
      this.partial = false;
    } else if (value) {
      // Treat pasted text, partial lines, and unrecognized editing keys as
      // occupied. Never assume the visible cursor means the edit line is empty.
      this.partial = true;
    }
  }

  prompt() {
    if (!this.sawFirstPrompt) this.sawFirstPrompt = true;
    else if (this.submitted > 0) this.submitted--;
  }

  expectPrompt() { this.submitted++; }

  loseOutput() { this.outputUncertain = true; }
}

export function folderFollowInput(path: string, windows: boolean): Uint8Array | null {
  if (!path || path.includes("\0") || path.length > 4096) return null;
  const utf8 = new TextEncoder();
  let command: string;
  if (windows) {
    // Use the ordinary DOS spelling like the initial shell, except for long
    // paths that require the extended prefix. Encode as data, not PS source.
    const plain = path.startsWith("\\\\?\\") ? path.slice(4) : path;
    const target = /^[A-Za-z]:\\/.test(plain) && plain.length < 260 ? plain : path;
    const encoded = btoa(Array.from(utf8.encode(target), byte => String.fromCharCode(byte)).join(""));
    const argument = /^[\x20-\x7e]+$/.test(target) ? `'${target.replace(/'/g, "''")}'`
      : `([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${encoded}')))`;
    command = `cd -LiteralPath ${argument}\r`;
  } else {
    // Bash ANSI-C quoting keeps apostrophes and ASCII controls inside one
    // literal without writing those characters into Readline.
    const literal = path.replace(/[\\'\x01-\x1f\x7f]/g, char => `\\x${char.charCodeAt(0).toString(16).padStart(2, "0")}`);
    command = `builtin cd -- $'${literal}'\r`;
  }
  const bytes = utf8.encode(command);
  return bytes.length <= 4096 ? bytes : null;
}
