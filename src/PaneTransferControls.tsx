import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import "./PaneTransferControls.css";

export type TransferPane = { path: string; name: string };
export type PaneTransferMode = "copy" | "move";

export function PaneTransferMenu({ host, x, y, close, transfer, createDesktopEntry }: {
  host: Element | null;
  x: number;
  y: number;
  close: (restore: boolean) => void;
  transfer?: (mode: PaneTransferMode) => void;
  createDesktopEntry?: () => void;
}) {
  const menu = useRef<HTMLDivElement>(null);
  const dismiss = useRef(close);
  dismiss.current = close;
  useEffect(() => {
    menu.current?.querySelector("button")?.focus({ preventScroll: true });
    const outside = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) dismiss.current(false);
    };
    const resize = () => dismiss.current(true);
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", resize);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", resize);
    };
  }, [host]);
  if (!host) return null;
  return createPortal(<div className="file-context-menu pane-transfer-menu" ref={menu}
    role="menu" aria-label={createDesktopEntry ? "File actions" : "Transfer to other pane"}
    style={{ left: Math.max(8, Math.min(x, window.innerWidth - 228)), top: Math.max(8, Math.min(y, window.innerHeight - (transfer && createDesktopEntry ? 148 : 112))) }}
    onContextMenu={event => event.preventDefault()}
    onKeyDown={event => {
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault(); event.stopPropagation(); close(true); return;
      }
      const controls = menu.current?.querySelectorAll("button");
      if (!controls?.length || !["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
      event.preventDefault(); event.stopPropagation();
      const at = Array.from(controls).indexOf(document.activeElement as HTMLButtonElement);
      controls[event.key === "Home" ? 0 : event.key === "End" ? controls.length - 1
        : (at + (event.key === "ArrowDown" ? 1 : -1) + controls.length) % controls.length]?.focus();
    }}>
    {transfer && <><button type="button" role="menuitem" onClick={() => transfer("copy")}>Copy to other pane</button>
    <button type="button" role="menuitem" onClick={() => transfer("move")}>Move to other pane</button></>}
    {createDesktopEntry && <button type="button" role="menuitem" onClick={createDesktopEntry}>Create .desktop file</button>}
  </div>, host);
}
