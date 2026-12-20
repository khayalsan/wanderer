import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { TerminalPromptState, folderFollowInput, watchTerminalUserInput } from "./terminalFollow";

type Started = { id: number; shell: string };
export type WindowsTerminalShell = "powershell" | "cmd";
const shellStorageKey = "wanderer.terminal.windowsShell";

export function readWindowsTerminalShell(): WindowsTerminalShell {
  try { return localStorage.getItem(shellStorageKey) === "cmd" ? "cmd" : "powershell"; }
  catch { return "powershell"; }
}

export function saveWindowsTerminalShell(shell: WindowsTerminalShell) {
  try { localStorage.setItem(shellStorageKey, shell); }
  catch { /* The new preference still applies for this app session. */ }
}
const waitingForOutput = "Waiting for shell output…";
type Chunk = {
  bytes: number[]; dropped: boolean; ended: boolean; processExited?: boolean;
  exitCode?: number | null; inputOpen?: boolean; outputOpen?: boolean;
};
const windowsDock = typeof navigator !== "undefined" && /\bWindows\b/i.test(navigator.userAgent);
// A new panel waits for the previous explicit open to finish closing, including a late start.
let terminalTurn: Promise<void> = Promise.resolve();

const dockActions = {
  hide: { label: "Hide terminal", path: "M5 12h14" },
  clear: { label: "Clear terminal display", path: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 10v7m4-7v7" },
  end: { label: "End terminal session and discard scrollback", path: "m6 6 12 12M18 6 6 18" },
} as const;

function DockButton({ action, onClick }: { action: keyof typeof dockActions; onClick: () => void }) {
  const { label, path } = dockActions[action];
  return <button type="button" className={`terminal-control terminal-control-${action}`} aria-label={label} title={label} onClick={onClick}>
    <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={path}/></svg>
  </button>;
}

type DockProps = { folderPath?: string; windowsShell?: WindowsTerminalShell; linux: boolean; dividerResizing: boolean; visible: boolean; onHide: () => void; onEnd: () => void; palette: string; inactive: boolean; handle?: React.ReactNode };

export function TerminalDock({ sessionOpen, placement, ...props }: DockProps & { sessionOpen: boolean; placement: React.HTMLAttributes<HTMLDivElement> }) {
  const [height, setHeight] = useState(300);
  return <div {...placement} className="terminal-slot" data-open={props.visible} style={{ ...placement.style, "--terminal-height": `${height}px` } as React.CSSProperties}>
    <div className="terminal-slot-clip">
      <div className="terminal-slot-space">
        {sessionOpen && <TerminalPanel {...props} height={height} onHeightChange={setHeight}/>}
      </div>
    </div>
  </div>;
}

function TerminalPanel({ folderPath, windowsShell, linux, dividerResizing, visible, height, onHeightChange, onHide, onEnd, palette, inactive, handle }: DockProps & { height: number; onHeightChange: (height: number) => void }) {
  // Wait for a committed folder before starting a new session. Reopening a
  // live shell keeps its process and scrollback instead of launching another.
  const [startFolder, setStartFolder] = useState(visible ? folderPath : undefined);
  // Settings apply only to a new session, never to a hidden or running process.
  const [sessionShell] = useState(windowsShell);
  const desiredFolder = useRef<{ path: string } | null>(null);
  const followAtPrompt = useRef<(() => void) | null>(null);
  const [followMessage, setFollowMessage] = useState("");
  const [pendingFolder, setPendingFolder] = useState<{ path: string } | null>(null);

  useLayoutEffect(() => {
    const request = visible && folderPath ? { path: folderPath } : null;
    const follow = sessionShell === "cmd" ? null : request;
    desiredFolder.current = follow;
    setPendingFolder(follow);
    setFollowMessage("");
    if (request) setStartFolder(current => current ?? request.path);
    followAtPrompt.current?.();
  }, [visible, folderPath, sessionShell]);

  useEffect(() => {
    if (!pendingFolder) return;
    const timer = window.setTimeout(() => {
      if (desiredFolder.current === pendingFolder) setFollowMessage("Folder change pending at the next idle prompt.");
    }, 400);
    return () => window.clearTimeout(timer);
  }, [pendingFolder]);
  const mount = useRef<HTMLDivElement>(null);
  const instance = useRef<Terminal | null>(null);
  const fitVisible = useRef<(() => void) | null>(null);
  const drag = useRef<{ pointer: number; y: number; height: number } | null>(null);
  const [compactResizing, setCompactResizing] = useState(false);
  const deferResize = linux && (dividerResizing || compactResizing);
  const [message, setMessage] = useState("Opening terminal…");
  const [shellName, setShellName] = useState("Terminal");

  useEffect(() => {
    const host = mount.current;
    if (!host) return;
    if (!startFolder) { setMessage(""); return; }
    const colors = getComputedStyle(host);
    setShellName("Terminal");
    setMessage("Opening terminal…");
    const terminal = new Terminal({
      cursorBlink: false, scrollback: 1000, screenReaderMode: true, minimumContrastRatio: 7,
      theme: { background: colors.getPropertyValue("--canvas").trim(), foreground: colors.getPropertyValue("--ink").trim(), cursor: colors.getPropertyValue("--accent").trim() },
      // No OSC 8 link activation or web-links addon. Output is never inserted as HTML.
      linkHandler: { activate: () => {}, hover: () => {}, leave: () => {} },
      windowOptions: {},
    });
    terminal.parser.registerOscHandler(52, () => true); // Ignore clipboard-write requests from programs.
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(host);
    terminal.attachCustomKeyEventHandler(event => {
      if (event.type !== "keydown" || !event.isTrusted || event.isComposing ||
          !event.ctrlKey || event.altKey || event.metaKey || event.key.toLowerCase() !== "c") return true;
      // Plain Ctrl+C still interrupts the shell when there is no selection.
      const selected = terminal.getSelection();
      if (!selected && !event.shiftKey) return true;
      event.preventDefault();
      event.stopPropagation();
      if (!selected || event.repeat) return false;
      // xterm handles the WebView's copy event and writes the selection as plain text.
      // The Web Clipboard API isn't exposed by every desktop WebView.
      if (document.execCommand("copy")) return false;
      if (navigator.clipboard?.writeText) {
        void navigator.clipboard.writeText(selected).catch(() => {
          if (instance.current === terminal) setMessage("Could not copy terminal text. Try right-click → Copy.");
        });
      } else {
        setMessage("Could not copy terminal text. Try right-click → Copy.");
      }
      return false;
    });
    instance.current = terminal;
    fit.fit();
    if (!host.closest("[inert]")) terminal.focus();
    let closed = false;
    let ended = false;
    let session: Started | null = null;
    let busy = false;
    let processExited = false;
    let hasOutput = false;
    let hasText = false;
    let inputOpen = true;
    let outputOpen = true;
    let pollStarted: number | undefined;
    let waiting: number | undefined;
    let startupStatus = waitingForOutput;
    const startupWatch = window.setTimeout(() => {
      if (!closed && !session) setMessage("Terminal startup has not responded yet.");
    }, 4000);
    const fittedSize = () => ({
      cols: Math.max(20, Math.min(300, terminal.cols)),
      rows: Math.max(5, Math.min(100, terminal.rows)),
    });
    const initial = fittedSize();
    let sent = windowsDock ? initial : { cols: 0, rows: 0 };
    const dockIsHidden = () => Boolean(host.closest('.terminal-slot[data-open="false"]'));
    const waitingForDivider = () => Boolean(host.closest('.terminal-dock[data-defer-resize="true"]'));
    const resizeSession = () => {
      if (!session || closed || ended || processExited || dockIsHidden() || waitingForDivider() || !host.clientWidth || !host.clientHeight || (windowsDock && !hasOutput)) return;
      const next = fittedSize();
      if (sent.cols === next.cols && sent.rows === next.rows) return;
      sent = next;
      void invoke("terminal_resize", { id: session.id, ...next }).catch(() => {
        if (!closed && !ended && !processExited) setMessage("Terminal size could not be updated.");
      });
    };
    let closing: Promise<void> | undefined;
    const closeSession = (id: number) => closing ??= invoke<void>("terminal_close", { id }).catch(() => {
      if (!closed) setMessage("Could not finish closing the terminal.");
    });
    const promptToken = Array.from(crypto.getRandomValues(new Uint8Array(16)),
      byte => byte.toString(16).padStart(2, "0")).join("");
    const prompt = new TerminalPromptState();
    const initialRequest = desiredFolder.current;
    let inputQueue = Promise.resolve();
    const send = (bytes: Uint8Array) => {
      const id = session?.id;
      inputQueue = inputQueue.then(async () => {
        if (id === undefined || closed || ended || processExited || !inputOpen || session?.id !== id) return;
        await invoke("terminal_input", { id, bytes: Array.from(bytes) });
      }).catch(reason => {
        prompt.loseOutput();
        if (!closed && !ended && !processExited) { window.clearTimeout(waiting); setMessage(String(reason || "Terminal input failed.")); }
      });
    };
    const applyFollow = () => {
      const request = desiredFolder.current;
      if (!request || !session || closed || ended || processExited || !inputOpen || !outputOpen || dockIsHidden() || !prompt.ready) return;
      const bytes = folderFollowInput(request.path, windowsDock);
      desiredFolder.current = null;
      setPendingFolder(null);
      if (!bytes) { setFollowMessage("This folder path is too long for automatic terminal navigation."); return; }
      prompt.expectPrompt();
      setFollowMessage("");
      send(bytes);
    };
    followAtPrompt.current = applyFollow;
    const marker = terminal.parser.registerOscHandler(777, data => {
      if (data === `wanderer;${promptToken}`) {
        prompt.prompt();
        // A poll can include multiple terminal events. Don't issue a follow
        // command while xterm is still processing the current output chunk.
        queueMicrotask(applyFollow);
      }
      return true;
    });
    const userInput = watchTerminalUserInput(terminal);
    // An IME may have an unfinished line before it emits any PTY bytes.
    const onCompositionStart = () => prompt.input("composition");
    host.addEventListener("compositionstart", onCompositionStart, true);
    const input = terminal.onData(value => {
      const editedLine = userInput.take();
      if (!session || closed || ended || processExited || !inputOpen) return;
      if (editedLine) prompt.input(value);
      // Protocol replies still reach the PTY, just not the edit-line tracker.
      send(new TextEncoder().encode(value));
    });
    const fitAndResize = () => {
      if (closed || dockIsHidden() || waitingForDivider() || !host.clientWidth || !host.clientHeight) return;
      fit.fit();
      resizeSession();
    };
    fitVisible.current = fitAndResize;
    const resize = new ResizeObserver(fitAndResize);
    resize.observe(host);
    const timer = window.setInterval(() => {
      if (!session || closed || ended) return;
      if (busy) {
        if (pollStarted !== undefined && performance.now() - pollStarted >= 3000) {
          setMessage("The terminal connection is not responding.");
        }
        return;
      }
      busy = true;
      pollStarted = performance.now();
      void invoke<Chunk>("terminal_take_output", { id: session.id }).then(chunk => {
        if (closed) return;
        const firstOutput = chunk.bytes.length > 0 && !hasOutput;
        if (chunk.dropped) prompt.loseOutput();
        if (chunk.bytes.length) {
          hasOutput = true;
          terminal.write(new Uint8Array(chunk.bytes), () => {
            if (closed || ended || processExited || !inputOpen || !outputOpen || hasText || chunk.dropped) return;
            const screen = terminal.buffer.active;
            for (let row = 0; row < terminal.rows; row++) {
              if (screen.getLine(screen.viewportY + row)?.translateToString(true).trim()) {
                hasText = true;
                window.clearTimeout(waiting);
                setMessage(current => current === startupStatus ? "" : current);
                break;
              }
            }
          });
        }
        if (chunk.ended || chunk.processExited) {
          window.clearTimeout(waiting);
          if (!processExited) {
            processExited = true;
            const code = typeof chunk.exitCode === "number" ? ` with code ${chunk.exitCode}` : "";
            setMessage(`${session?.shell || "Terminal"} exited${code}.`);
          }
          if (chunk.ended) { ended = true; if (session) void closeSession(session.id); }
        } else if (chunk.inputOpen === false || chunk.outputOpen === false) {
          inputOpen = chunk.inputOpen !== false;
          outputOpen = chunk.outputOpen !== false;
          window.clearTimeout(waiting);
          setMessage(!inputOpen ? "The shell closed its input pipe. End the session and reopen the terminal." : "The shell closed its output pipe. End the session and reopen the terminal.");
        } else if (chunk.dropped) {
          window.clearTimeout(waiting);
          setMessage("Some output was skipped because the terminal was busy.");
        }
        if (firstOutput && !processExited && inputOpen && outputOpen) resizeSession();
      }).catch(reason => { if (!closed) { ended = true; window.clearTimeout(waiting); setMessage(String(reason || "Terminal output is unavailable.")); if (session) void closeSession(session.id); } }).finally(() => { busy = false; pollStarted = undefined; });
    }, 40);
    let releaseClose!: () => void;
    const closedSignal = new Promise<void>(resolve => { releaseClose = resolve; });
    const start = terminalTurn.then(() => closed ? null : invoke<Started>("terminal_start", {
      folderPath: startFolder,
      promptToken,
      ...(windowsDock ? { initialCols: initial.cols, initialRows: initial.rows, shell: sessionShell } : {}),
    }));
    terminalTurn = start.then(async started => {
      await closedSignal;
      if (started) await closeSession(started.id);
    }, async () => { await closedSignal; }).catch(() => {});
    void start.then(started => {
      if (!started || closed) return;
      window.clearTimeout(startupWatch);
      session = started;
      if (initialRequest?.path === startFolder && desiredFolder.current === initialRequest) {
        desiredFolder.current = null; setPendingFolder(null); setFollowMessage("");
      }
      setShellName(started.shell);
      setMessage(startupStatus);
      waiting = window.setTimeout(() => {
        if (!closed && !ended && !processExited && !hasText && inputOpen && outputOpen) {
          startupStatus = hasOutput ? `${started.shell} connected, but has not shown a prompt yet.`
            : `${started.shell} has not sent output. End the session and reopen the terminal.`;
          setMessage(startupStatus);
        }
      }, 3000);
      resizeSession();
    }).catch(reason => {
      if (!closed) { window.clearTimeout(startupWatch); setMessage(String(reason)); }
    });
    return () => {
      closed = true;
      window.clearInterval(timer);
      window.clearTimeout(startupWatch);
      window.clearTimeout(waiting);
      resize.disconnect();
      input.dispose();
      userInput.dispose();
      host.removeEventListener("compositionstart", onCompositionStart, true);
      marker.dispose();
      followAtPrompt.current = null;
      fitVisible.current = null;
      instance.current = null;
      terminal.dispose();
      releaseClose();
    };
  }, [startFolder, sessionShell]);

  useLayoutEffect(() => {
    const host = mount.current;
    const terminal = instance.current;
    if (!host || !terminal) return;
    const colors = getComputedStyle(host);
    terminal.options.theme = { background: colors.getPropertyValue("--canvas").trim(), foreground: colors.getPropertyValue("--ink").trim(), cursor: colors.getPropertyValue("--accent").trim() };
  }, [palette]);

  useLayoutEffect(() => {
    if (!visible) { drag.current = null; setCompactResizing(false); return; }
    fitVisible.current?.();
    if (!mount.current?.closest("[inert]")) instance.current?.focus();
  }, [visible]);

  useLayoutEffect(() => {
    if (!linux || deferResize || !visible) return;
    const frame = window.requestAnimationFrame(() => fitVisible.current?.());
    return () => window.cancelAnimationFrame(frame);
  }, [linux, deferResize, visible]);

  const finishResize = (pointer: number) => {
    if (drag.current?.pointer !== pointer) return;
    drag.current = null;
    if (linux) setCompactResizing(false);
  };

  const clearDisplay = () => {
    const terminal = instance.current;
    if (!terminal) return;
    terminal.clear(); // Keep the prompt line; do not send input to the shell.
    terminal.focus();
  };

  return <section id="terminal-dock" className="terminal-dock" data-defer-resize={deferResize} role="region" aria-hidden={!visible} inert={inactive || !visible} aria-labelledby="terminal-title" onKeyDown={event => { if (event.key === "Escape" && event.target instanceof HTMLButtonElement) { event.stopPropagation(); onHide(); } }}>
      <div className="terminal-resize" role="separator" aria-label="Resize terminal" aria-orientation="horizontal" aria-valuemin={180} aria-valuemax={Math.max(180, window.innerHeight - 190)} aria-valuenow={Math.min(height, Math.max(180, window.innerHeight - 190))} tabIndex={0}
        onPointerDown={event => { drag.current = { pointer: event.pointerId, y: event.clientY, height }; event.currentTarget.setPointerCapture(event.pointerId); if (linux) setCompactResizing(true); }}
        onPointerMove={event => { const from = drag.current; if (from?.pointer === event.pointerId) onHeightChange(Math.max(180, Math.min(window.innerHeight - 190, from.height + from.y - event.clientY))); }}
        onPointerUp={event => { finishResize(event.pointerId); if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId); }}
        onPointerCancel={event => finishResize(event.pointerId)}
        onLostPointerCapture={event => finishResize(event.pointerId)}
        onKeyDown={event => { if (event.key === "ArrowUp" || event.key === "ArrowDown") { event.preventDefault(); onHeightChange(Math.max(180, Math.min(window.innerHeight - 190, height + (event.key === "ArrowUp" ? 24 : -24)))); } }}/>
      <div className="terminal-heading">
        <h2 id="terminal-title">{shellName}</h2>
        <div role="group" aria-label="Terminal controls" className="terminal-controls">
          {handle}
          <DockButton action="clear" onClick={clearDisplay}/>
          <DockButton action="hide" onClick={onHide}/>
          <DockButton action="end" onClick={onEnd}/>
        </div>
      </div>
      <div className="terminal-screen" ref={mount} aria-label={`${shellName} terminal`} onClick={() => instance.current?.focus()}/>
      <p className="terminal-status" role="status">{message || followMessage}</p>
  </section>;
}
