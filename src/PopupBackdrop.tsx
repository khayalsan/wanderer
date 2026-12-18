import { useRef, type MouseEvent, type PointerEvent, type ReactNode, type RefObject } from "react";

type PanelRef = RefObject<HTMLElement | null>;
const edgeGap = 12;
const clickSlop = 8;

function pastPanel(event: MouseEvent<HTMLElement>, panel: PanelRef, gap = edgeGap): boolean {
  const element = panel.current;
  if (!element?.isConnected || event.target !== event.currentTarget) return false;
  const rect = element.getBoundingClientRect();
  return event.clientX < rect.left - gap || event.clientX > rect.right + gap
    || event.clientY < rect.top - gap || event.clientY > rect.bottom + gap;
}

/** Require a complete click on the backdrop, away from the panel edge. */
export function useBackdropDismiss(panel: PanelRef, dismiss: () => void) {
  const start = useRef<{ id: number; x: number; y: number } | null>(null);
  const released = useRef(false);
  return {
    onPointerDownCapture(event: PointerEvent<HTMLElement>) {
      released.current = false;
      start.current = event.isPrimary && event.button === 0 && pastPanel(event, panel)
        ? { id: event.pointerId, x: event.clientX, y: event.clientY } : null;
    },
    onPointerMoveCapture(event: PointerEvent<HTMLElement>) {
      const down = start.current;
      if (down && event.pointerId === down.id && Math.hypot(event.clientX - down.x, event.clientY - down.y) > clickSlop) {
        start.current = null;
      }
    },
    onPointerUpCapture(event: PointerEvent<HTMLElement>) {
      const down = start.current;
      start.current = null;
      released.current = Boolean(down && event.pointerId === down.id && pastPanel(event, panel)
        && Math.hypot(event.clientX - down.x, event.clientY - down.y) <= clickSlop);
    },
    onPointerCancelCapture() { start.current = null; released.current = false; },
    onMouseDown(event: MouseEvent<HTMLElement>) {
      // A near miss must not move keyboard focus out of the open popup.
      if (pastPanel(event, panel, 0)) event.preventDefault();
    },
    onClick(event: MouseEvent<HTMLElement>) {
      const clicked = released.current;
      released.current = false;
      if (clicked && event.detail > 0 && pastPanel(event, panel)) dismiss();
    },
  };
}

export function PopupBackdrop({ className, panel, dismiss, children }: {
  className: string; panel: PanelRef; dismiss: () => void; children: ReactNode;
}) {
  const backdrop = useBackdropDismiss(panel, dismiss);
  return <div className={className} {...backdrop}>{children}</div>;
}
