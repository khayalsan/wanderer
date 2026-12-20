import { useLayoutEffect, useRef, type KeyboardEvent, type MouseEvent } from "react";

export type SidebarFolderTarget = { kind: "place" | "pin" | "drive" | "share"; path: string; label: string };
export type SidebarFolderRequest = {
  target: SidebarFolderTarget;
  opener: HTMLButtonElement;
  x: number;
  y: number;
};
export type SidebarFolderAction = "open" | "new-tab" | "file-manager" | "terminal" | "pin" | "unpin";
type Action = { key: SidebarFolderAction; label: string; separator?: boolean; disabled?: boolean };

export function sidebarFolderActions(target: SidebarFolderTarget, options: {
  available: boolean; pinned: boolean; atPinLimit: boolean; fileManagerLabel: string | null; terminal: boolean;
}): Action[] {
  const actions: Action[] = [{ key: "open", label: options.available ? "Open folder" : "Try opening folder" }];
  if (options.available) {
    actions.push({ key: "new-tab", label: "Open in new tab" });
    if (target.kind !== "share") {
      if (options.fileManagerLabel) actions.push({ key: "file-manager", label: options.fileManagerLabel });
      if (options.terminal) actions.push({ key: "terminal", label: "Open in Terminal" });
    }
  }
  if (options.pinned) actions.push({ key: "unpin", label: "Unpin folder", separator: true });
  else if (options.available && target.kind !== "share") {
    actions.push({ key: "pin", label: "Pin folder", separator: true, disabled: options.atPinLimit });
  }
  return actions;
}

export function sidebarFolderTargetStillPresent({ opener, target }: SidebarFolderRequest) {
  return opener.isConnected && !opener.closest("[inert]") && opener.dataset.sidebarFolderPath === target.path
    && opener.dataset.sidebarFolderKind === target.kind;
}

export function sidebarFolderMenuTrigger(target: SidebarFolderTarget, open: (request: SidebarFolderRequest) => void) {
  const atButton = (opener: HTMLButtonElement) => {
    const rect = opener.getBoundingClientRect();
    open({ target, opener, x: rect.left + Math.min(24, rect.width / 2), y: rect.top + rect.height / 2 });
  };
  return {
    "aria-haspopup": "menu" as const,
    "aria-keyshortcuts": "Shift+F10",
    "data-sidebar-folder-kind": target.kind,
    "data-sidebar-folder-path": target.path,
    onContextMenu(event: MouseEvent<HTMLButtonElement>) {
      event.preventDefault(); event.stopPropagation();
      const { currentTarget: opener, clientX: x, clientY: y } = event;
      if (x || y) open({ target, opener, x, y });
      else atButton(opener);
    },
    onKeyDown(event: KeyboardEvent<HTMLButtonElement>) {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault(); event.stopPropagation();
      if (!event.repeat) atButton(event.currentTarget);
    },
  };
}

export function SidebarFolderMenu({ request, actions, onChoose, onClose }: {
  request: SidebarFolderRequest;
  actions: readonly Action[];
  onChoose: (action: SidebarFolderAction) => void;
  onClose: (restoreFocus: boolean) => void;
}) {
  const menu = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    const node = menu.current;
    if (!node) return;
    if (!sidebarFolderTargetStillPresent(request)) { close.current(false); return; }
    node.style.left = `${Math.max(8, Math.min(request.x, window.innerWidth - node.offsetWidth - 8))}px`;
    node.style.top = `${Math.max(8, Math.min(request.y, window.innerHeight - node.offsetHeight - 8))}px`;
    node.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
    const outside = (event: Event) => {
      if (event.target instanceof Node && !node.contains(event.target)) close.current(false);
    };
    const scroll = (event: Event) => {
      if (event.target !== node) close.current(true);
    };
    const resize = () => close.current(true);
    const blur = () => close.current(false);
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    window.addEventListener("scroll", scroll, true);
    window.addEventListener("resize", resize);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("resize", resize);
      window.removeEventListener("blur", blur);
    };
  }, [request]);

  return <div ref={menu} className="file-context-menu sidebar-folder-menu" role="menu"
    aria-label={`Actions for ${request.target.label}`} onContextMenu={event => { event.preventDefault(); event.stopPropagation(); }}
    onKeyDown={event => {
      event.stopPropagation();
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault(); onClose(true); return;
      }
      if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
      event.preventDefault();
      const choices = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]:not(:disabled)'));
      if (!choices.length) return;
      const at = choices.indexOf(document.activeElement as HTMLButtonElement);
      const next = event.key === "Home" || at < 0 ? 0 : event.key === "End" ? choices.length - 1
        : (at + (event.key === "ArrowDown" ? 1 : -1) + choices.length) % choices.length;
      choices[next]?.focus({ preventScroll: true });
    }}>
    <div className="file-context-label" title={request.target.label}>{request.target.label}</div>
    {actions.map(({ key, label, separator, disabled }) => <div key={key} role="presentation">
      {separator && <div className="file-context-rule" role="separator"/>}
      <button type="button" role="menuitem" tabIndex={-1} disabled={disabled} onClick={() => onChoose(key)}>{label}</button>
    </div>)}
  </div>;
}
