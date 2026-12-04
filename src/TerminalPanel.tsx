import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type Started = { id: number; shell: string; cwd: string };
type Chunk = { bytes: number[]; dropped: boolean; ended: boolean; processExited?: boolean; exitCode?: number | null };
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

  useEffect(() => {
    const host = mount.current;
    if (!host) return;
    const colors = getComputedStyle(host);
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
    let waiting: number | undefined;
    let closing: Promise<void> | undefined;
    const closeSession = (id: number) => closing ??= invoke<void>("terminal_close", { id }).catch(() => {
      if (!closed) setMessage("Could not finish closing the terminal.");
    });
    const input = terminal.onData(value => {
      if (!session || closed || ended || processExited) return;
      void invoke("terminal_input", { id: session.id, bytes: Array.from(new TextEncoder().encode(value)) }).catch(() => {
        if (!closed && !ended && !processExited) { window.clearTimeout(waiting); setMessage("Terminal input failed."); }
      });
    });
    const resize = new ResizeObserver(() => {
      fit.fit();
      if (session && !closed && !processExited && !ended) void invoke("terminal_resize", { id: session.id, cols: terminal.cols, rows: terminal.rows }).catch(() => {});
    });
    resize.observe(host);
    const timer = window.setInterval(() => {
      if (!session || closed || ended || busy) return;
      busy = true;
      void invoke<Chunk>("terminal_take_output", { id: session.id }).then(chunk => {
        if (closed) return;
        if (chunk.bytes.length) terminal.write(new Uint8Array(chunk.bytes));
        if (chunk.ended || chunk.processExited) {
          window.clearTimeout(waiting);
          if (!processExited) {
            processExited = true;
            const code = typeof chunk.exitCode === "number" ? ` with code ${chunk.exitCode}` : "";
            setMessage(`${session?.shell || "Terminal"} exited${code}.`);
          }
          if (chunk.ended) { ended = true; if (session) void closeSession(session.id); }
        } else if (chunk.dropped) {
          hasOutput = true;
          window.clearTimeout(waiting);
          setMessage("Some output was skipped because the terminal was busy.");
        } else if (!hasOutput && chunk.bytes.length) {
          hasOutput = true;
          window.clearTimeout(waiting);
          setMessage("Commands run as you, with your OS permissions.");
        }
      }).catch(() => { if (!closed) { ended = true; window.clearTimeout(waiting); setMessage("Terminal output is unavailable."); if (session) void closeSession(session.id); } }).finally(() => { busy = false; });
    }, 40);
    let releaseClose!: () => void;
    const closedSignal = new Promise<void>(resolve => { releaseClose = resolve; });
    const start = terminalTurn.then(() => closed ? null : invoke<Started>("terminal_start"));
    terminalTurn = start.then(async started => {
      await closedSignal;
      if (started) await closeSession(started.id);
    }, async () => { await closedSignal; }).catch(() => {});
    void start.then(started => {
      if (!started || closed) return;
      session = started;
      setShellName(started.shell);
      setLocation(started.cwd);
      setMessage("Waiting for shell output…");
      waiting = window.setTimeout(() => {
        if (!closed && !ended && !processExited && !hasOutput) {
          setMessage(`${started.shell} has not produced output. Close and reopen the terminal to retry.`);
        }
      }, 3000);
      void invoke("terminal_resize", { id: started.id, cols: terminal.cols, rows: terminal.rows }).catch(() => {});
      terminal.focus();
    }).catch(reason => { if (!closed) setMessage(String(reason)); });
    return () => {
      closed = true;
      window.clearInterval(timer);
      window.clearTimeout(waiting);
      resize.disconnect();
      input.dispose();
      instance.current = null;
      terminal.dispose();
      releaseClose();
    };
  }, []);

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
      <div className="terminal-heading"><div><h2 id="terminal-title">{shellName}</h2><span title={location || undefined}>{location || "Home"}</span></div><button type="button" onClick={onClose}>Close terminal</button></div>
      <div className="terminal-screen" ref={mount} aria-label={`${shellName} terminal`}/>
      <p className="terminal-status" role="status">{message}</p>
  </section>;
}
