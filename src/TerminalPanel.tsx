import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

type Started = { id: number; shell: string; cwd: string };
type Chunk = { bytes: number[]; dropped: boolean; ended: boolean };
// A new panel waits for the previous explicit open to finish closing, including a late start.
let terminalTurn: Promise<void> = Promise.resolve();

export function TerminalPanel({ onClose }: { onClose: () => void }) {
  const mount = useRef<HTMLDivElement>(null);
  const [message, setMessage] = useState("Opening Bash…");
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
    fit.fit();
    terminal.focus();
    let closed = false;
    let ended = false;
    let session: Started | null = null;
    let busy = false;
    const input = terminal.onData(value => {
      if (!session || closed || ended) return;
      void invoke("terminal_input", { id: session.id, bytes: Array.from(new TextEncoder().encode(value)) }).catch(() => setMessage("Terminal input failed"));
    });
    const resize = new ResizeObserver(() => {
      fit.fit();
      if (session && !closed) void invoke("terminal_resize", { id: session.id, cols: terminal.cols, rows: terminal.rows });
    });
    resize.observe(host);
    const timer = window.setInterval(() => {
      if (!session || closed || ended || busy) return;
      busy = true;
      void invoke<Chunk>("terminal_take_output", { id: session.id }).then(chunk => {
        if (closed) return;
        if (chunk.bytes.length) terminal.write(new Uint8Array(chunk.bytes));
        if (chunk.dropped) setMessage("Some output was skipped because the terminal was busy.");
        if (chunk.ended) { ended = true; setMessage("Bash exited."); if (session) void invoke("terminal_close", { id: session.id }); }
      }).catch(() => { if (!closed) { ended = true; setMessage("Terminal output is unavailable."); if (session) void invoke("terminal_close", { id: session.id }); } }).finally(() => { busy = false; });
    }, 40);
    let releaseClose!: () => void;
    const closedSignal = new Promise<void>(resolve => { releaseClose = resolve; });
    const start = terminalTurn.then(() => closed ? null : invoke<Started>("terminal_start"));
    terminalTurn = start.then(async started => {
      await closedSignal;
      if (started) await invoke("terminal_close", { id: started.id });
    }, async () => { await closedSignal; }).catch(() => {});
    void start.then(started => {
      if (!started || closed) return;
      session = started;
      setLocation(started.cwd);
      setMessage("Commands run as you, with your OS permissions.");
      void invoke("terminal_resize", { id: started.id, cols: terminal.cols, rows: terminal.rows });
      terminal.focus();
    }).catch(reason => { if (!closed) setMessage(String(reason)); });
    return () => {
      closed = true;
      window.clearInterval(timer);
      resize.disconnect();
      input.dispose();
      terminal.dispose();
      releaseClose();
    };
  }, []);

  return <div className="terminal-backdrop">
    <section className="terminal-dialog" role="dialog" aria-modal="true" aria-labelledby="terminal-title" onKeyDown={event => { if (event.key === "Escape" && event.target instanceof HTMLButtonElement) { event.stopPropagation(); onClose(); } }}>
      <div className="terminal-heading"><div><h2 id="terminal-title">Bash terminal</h2><span title={location || undefined}>{location || "Home"}</span></div><button type="button" onClick={onClose}>Close terminal</button></div>
      <div className="terminal-screen" ref={mount} aria-label="Bash terminal"/>
      <p className="terminal-status" role="status">{message}</p>
    </section>
  </div>;
}
