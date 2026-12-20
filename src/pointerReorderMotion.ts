type Axis = "x" | "y";
type Slot = { start: number; end: number };

// Measure original slots once; a visually displaced row must not become a new
// hit target and make the gap jitter under a stationary pointer.
export function reorderDestination(slots: readonly Slot[], from: number, point: number): number {
  let to = from;
  for (let index = 0; index < slots.length; index++) {
    const { start, end } = slots[index];
    const middle = (start + end) / 2;
    if (index < from && point < middle) return index;
    if (index > from && point >= middle) to = index;
  }
  return to;
}

export function startPointerReorder(container: HTMLElement, item: HTMLElement, selector: string, axis: Axis, down: number) {
  const items = Array.from(container.children).filter((child): child is HTMLElement => child instanceof HTMLElement && child.matches(selector));
  const from = items.indexOf(item);
  if (from < 0) return null;
  const lead = (rect: DOMRect) => axis === "x" ? rect.left : rect.top;
  const trail = (rect: DOMRect) => axis === "x" ? rect.right : rect.bottom;
  const scroll = () => axis === "x" ? container.scrollLeft : container.scrollTop;
  const scrollAtStart = scroll();
  const start = lead(container.getBoundingClientRect());
  const slots = items.map(element => {
    const rect = element.getBoundingClientRect();
    return { start: lead(rect) - start, end: trail(rect) - start };
  });
  const source = slots[from];
  const shift = (value: number) => axis === "x" ? `${value}px 0` : `0 ${value}px`;
  const grab = down - start - source.start;
  item.dataset.pointerReorderSource = "";
  for (const element of items) {
    if (element !== item) element.dataset.pointerReorderNeighbor = "";
  }
  let placed = from;
  function destination(x: number, y: number) {
    const target = document.elementFromPoint(x, y);
    if (!target || !container.contains(target) || container.closest("[inert]")) return from;
    const point = (axis === "x" ? x : y) - lead(container.getBoundingClientRect()) + scroll() - scrollAtStart;
    return reorderDestination(slots, from, point);
  }
  return {
    move(x: number, y: number) {
      const bounds = container.getBoundingClientRect();
      const current = lead(bounds);
      const scrollDelta = scroll() - scrollAtStart;
      const size = source.end - source.start;
      const viewport = trail(bounds) - current;
      const offset = (axis === "x" ? x : y) - current - grab;
      const within = Math.max(0, Math.min(Math.max(0, viewport - size), offset));
      item.style.translate = shift(within + scrollDelta - source.start);
      const to = destination(x, y);
      if (placed === to) return;
      placed = to;
      const forward = to > from;
      const backward = to < from;
      // Use the source's original size plus its adjacent gap, not the
      // displaced sibling's size (the list can contain different row sizes).
      const distance = forward ? slots[from + 1].start - source.start
        : backward ? source.end - slots[from - 1].end : 0;
      items.forEach((element, index) => {
        if (index === from) return;
        const moves = forward ? index > from && index <= to : backward && index >= to && index < from;
        element.style.translate = moves ? shift(forward ? -distance : distance) : "";
      });
    },
    target(x: number, y: number) {
      const to = destination(x, y);
      return to === from ? null : { item: items[to], after: to > from };
    },
    clear() {
      for (const element of items) {
        element.style.removeProperty("translate");
        delete element.dataset.pointerReorderSource;
        delete element.dataset.pointerReorderNeighbor;
      }
    },
  };
}
export type PointerReorderMotion = NonNullable<ReturnType<typeof startPointerReorder>>;
