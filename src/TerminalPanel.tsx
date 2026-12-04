import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type Started = { id: number; shell: string; cwd: string };
type Chunk = {
  bytes: number[]; dropped: boolean; ended: boolean; processExited?: boolean;
  exitCode?: number | null; inputOpen?: boolean; outputOpen?: boolean;
};
type ShellChoice = "auto" | "git-bash" | "windows-power-shell";
const windowsDock = typeof navigator !== "undefined" && /\bWindows\b/i.test(navigator.userAgent);
// A new panel waits for the previous explicit open to finish closing, including a late start.
let terminalTurn: Promise<void> = Promise.resolve();

export function TerminalPanel({ onClose, palette, inactive }: { onClose: () => void; palette: string; inactive: boolean }) {
  const mount = useRef<HTMLDivElement>(null);
  const instance = useRef<Terminal | null>(null);
  const drag = useRef<{ pointer: number; y: number; height: number } | null>(null);
  const [height, setHeight] = useState(300);
  const [message, setMessage] = useState("Opening terminal…");
  const [shellName, setShellName] = useState("Terminal");
  const [location, setLocation] = useState<string | null>(null);
  const [shellChoice, setShellChoice] = useState<ShellChoice>("auto");
  const [request, setRequest] = useState<{ preference: ShellChoice }>({ preference: "auto" });
  const [starting, setStarting] = useState(true);

  useEffect(() => {
    const host = mount.current;
    if (!host) return;
    const colors = getComputedStyle(host);
    setStarting(true);
    setShellName("Terminal");
    setLocation(null);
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
    instance.current = terminal;
    fit.fit();
    terminal.focus();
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
    const startupWatch = window.setTimeout(() => {
      if (!closed && !session) setMessage("Terminal startup has not responded yet.");
    }, 4000);
    const fittedSize = () => ({
      cols: Math.max(20, Math.min(300, terminal.cols)),
      rows: Math.max(5, Math.min(100, terminal.rows)),
    });
    const initial = fittedSize();
    let sent = windowsDock ? initial : { cols: 0, rows: 0 };
    const resizeSession = () => {
      if (!session || closed || ended || processExited || (windowsDock && !hasOutput)) return;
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
    const input = terminal.onData(value => {
      if (!session || closed || ended || processExited || !inputOpen) return;
      void invoke("terminal_input", { id: session.id, bytes: Array.from(new TextEncoder().encode(value)) }).catch(reason => {
        if (!closed && !ended && !processExited) { window.clearTimeout(waiting); setMessage(String(reason || "Terminal input failed.")); }
      });
    });
    const resize = new ResizeObserver(() => {
      if (closed) return;
      fit.fit();
      resizeSession();
    });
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
        if (chunk.bytes.length) {
          hasOutput = true;
          terminal.write(new Uint8Array(chunk.bytes), () => {
            if (closed || ended || processExited || !inputOpen || !outputOpen || hasText || chunk.dropped) return;
            const screen = terminal.buffer.active;
            for (let row = 0; row < terminal.rows; row++) {
              if (screen.getLine(screen.viewportY + row)?.translateToString(true).trim()) {
                hasText = true;
                window.clearTimeout(waiting);
                setMessage("Commands run as you, with your OS permissions.");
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
          setMessage(!inputOpen ? "The shell closed its input pipe. Restart or choose another shell." : "The shell closed its output pipe. Restart or choose another shell.");
        } else if (chunk.dropped) {
          window.clearTimeout(waiting);
          setMessage("Some output was skipped because the terminal was busy.");
        }
        if (firstOutput && !processExited && inputOpen && outputOpen) resizeSession();
      }).catch(reason => { if (!closed) { ended = true; window.clearTimeout(waiting); setMessage(String(reason || "Terminal output is unavailable.")); if (session) void closeSession(session.id); } }).finally(() => { busy = false; pollStarted = undefined; });
    }, 40);
    let releaseClose!: () => void;
    const closedSignal = new Promise<void>(resolve => { releaseClose = resolve; });
    const start = terminalTurn.then(() => closed ? null : invoke<Started>("terminal_start", windowsDock ? {
      preference: request.preference, initialCols: initial.cols, initialRows: initial.rows,
    } : undefined));
    terminalTurn = start.then(async started => {
      await closedSignal;
      if (started) await closeSession(started.id);
    }, async () => { await closedSignal; }).catch(() => {});
    void start.then(started => {
      if (!started || closed) return;
      window.clearTimeout(startupWatch);
      setStarting(false);
      session = started;
      setShellName(started.shell);
      setLocation(started.cwd);
      setMessage("Waiting for shell output…");
      waiting = window.setTimeout(() => {
        if (!closed && !ended && !processExited && !hasText && inputOpen && outputOpen) {
          setMessage(hasOutput ? `${started.shell} connected, but has not shown a prompt yet.`
            : `${started.shell} has not sent output. Restart or choose another shell.`);
        }
      }, 3000);
      resizeSession();
      terminal.focus();
    }).catch(reason => {
      if (!closed) { window.clearTimeout(startupWatch); setStarting(false); setMessage(String(reason)); }
    });
    return () => {
      closed = true;
      window.clearInterval(timer);
      window.clearTimeout(startupWatch);
      window.clearTimeout(waiting);
      resize.disconnect();
      input.dispose();
      instance.current = null;
      terminal.dispose();
      releaseClose();
    };
  }, [request]);

  useLayoutEffect(() => {
    const host = mount.current;
    const terminal = instance.current;
    if (!host || !terminal) return;
    const colors = getComputedStyle(host);
    terminal.options.theme = { background: colors.getPropertyValue("--canvas").trim(), foreground: colors.getPropertyValue("--ink").trim(), cursor: colors.getPropertyValue("--accent").trim() };
  }, [palette]);

  return <section id="terminal-dock" className="terminal-dock" role="region" inert={inactive} aria-labelledby="terminal-title" style={{ height: Math.min(height, Math.max(180, window.innerHeight - 190)) }} onKeyDown={event => { if (event.key === "Escape" && event.target instanceof HTMLButtonElement) { event.stopPropagation(); onClose(); } }}>
      <div className="terminal-resize" role="separator" aria-label="Resize terminal" aria-orientation="horizontal" aria-valuemin={180} aria-valuemax={Math.max(180, window.innerHeight - 190)} aria-valuenow={height} tabIndex={0}
        onPointerDown={event => { drag.current = { pointer: event.pointerId, y: event.clientY, height }; event.currentTarget.setPointerCapture(event.pointerId); }}
        onPointerMove={event => { const from = drag.current; if (from?.pointer === event.pointerId) setHeight(Math.max(180, Math.min(window.innerHeight - 190, from.height + from.y - event.clientY))); }}
        onPointerUp={event => { if (drag.current?.pointer === event.pointerId) drag.current = null; if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId); }}
        onPointerCancel={() => { drag.current = null; }}
        onKeyDown={event => { if (event.key === "ArrowUp" || event.key === "ArrowDown") { event.preventDefault(); setHeight(current => Math.max(180, Math.min(window.innerHeight - 190, current + (event.key === "ArrowUp" ? 24 : -24)))); } }}/>
      <div className="terminal-heading">
        <div><h2 id="terminal-title">{shellName}</h2><span title={location || undefined}>{location || "Home"}</span></div>
        <div role="group" aria-label="Terminal controls" style={{ display: "flex", alignItems: "center", justifyContent: "flex-end", gap: 6, flexWrap: "wrap" }}>
          {windowsDock && <>
            <select aria-label="Shell for next session" value={shellChoice} onChange={event => {
              const value = event.currentTarget.value;
              if (value === "auto" || value === "git-bash" || value === "windows-power-shell") setShellChoice(value);
            }} style={{ color: "var(--ink)", background: "var(--control)", border: "1px solid var(--control-border)", borderRadius: 6, padding: "5px 6px" }}>
              <option value="auto">Automatic</option>
              <option value="git-bash">Git Bash</option>
              <option value="windows-power-shell">Windows PowerShell</option>
            </select>
            <button type="button" disabled={starting} onClick={() => setRequest({ preference: shellChoice })}>{shellChoice === request.preference ? "Restart shell" : "Switch shell"}</button>
          </>}
          <button type="button" onClick={onClose}>Close terminal</button>
        </div>
      </div>
      <div className="terminal-screen" ref={mount} aria-label={`${shellName} terminal`} onClick={() => instance.current?.focus()}/>
      <p className="terminal-status" role="status">{message}</p>
  </section>;
}
