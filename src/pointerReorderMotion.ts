type Axis = "x" | "y";
type Slot = { start: number; end: number };

const settling = new WeakMap<HTMLElement, Animation>();

function stopSettling(element: HTMLElement) {
  const previous = settling.get(element);
  if (!previous) return;
  settling.delete(element);
  delete element.dataset.pointerReorderSettling;
  previous.cancel();
}

function animateSettling(element: HTMLElement, from: string, lifted: boolean) {
  if (typeof element.animate !== "function") return;
  const animation = element.animate([{ translate: from }, { translate: "0px 0px" }], {
    duration: lifted ? 205 : 185,
    easing: "cubic-bezier(.18, .78, .26, 1)",
    fill: "backwards",
  });
  settling.set(element, animation);
  if (lifted) element.dataset.pointerReorderSettling = "";
  const finish = () => {
    if (settling.get(element) !== animation) return;
    settling.delete(element);
    delete element.dataset.pointerReorderSettling;
  };
  animation.onfinish = finish;
  animation.oncancel = finish;
}

// Snapshot before a removal so rapid closes continue from the painted
// position of each survivor instead of snapping to an earlier target slot.
export function prepareRemovalReflow(container: HTMLElement, selector: string, axis: Axis) {
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  const unavailable = () => reducedMotion.matches || !container.isConnected || container.closest("[inert]")
    || container.querySelector("[data-pointer-reorder-source]");
  if (unavailable()) return;
  const lead = (rect: DOMRect) => axis === "x" ? rect.left : rect.top;
  const start = lead(container.getBoundingClientRect());
  const before = new Map(
    [...container.querySelectorAll<HTMLElement>(selector)]
      .filter(element => element.getClientRects().length)
      .map(element => [element, lead(element.getBoundingClientRect()) - start] as const),
  );
  return () => {
    if (unavailable() || ![...before.keys()].some(element => !container.contains(element))) return;
    const remaining = [...before.keys()].filter(element => container.contains(element) && element.getClientRects().length);
    remaining.forEach(stopSettling);
    const end = lead(container.getBoundingClientRect());
    const shifts = new Map(remaining.map(element =>
      [element, before.get(element)! - (lead(element.getBoundingClientRect()) - end)] as const));
    for (const [element, total] of shifts) {
      // Sidebar sections can move together with their rows. Subtract the
      // nearest animated ancestor's movement so offsets don't stack.
      let parent = element.parentElement;
      while (parent && parent !== container && !shifts.has(parent)) parent = parent.parentElement;
      const delta = total - (parent === null ? 0 : shifts.get(parent) ?? 0);
      if (Math.abs(delta) >= .5) animateSettling(element, axis === "x" ? `${delta}px 0` : `0 ${delta}px`, false);
    }
  };
}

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
  items.forEach(stopSettling);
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
  const sourceSize = source.end - source.start;
  item.dataset.pointerReorderSource = "";
  for (const element of items) {
    if (element !== item) element.dataset.pointerReorderNeighbor = "";
  }
  let placed = from;
  function destination(x: number, y: number) {
    const target = document.elementFromPoint(x, y);
    if (!target || !container.contains(target) || container.closest("[inert]")) return from;
    // Cross a slot with the center of the dragged item, independent of
    // whether the user grabbed it at the left/top edge or in the middle.
    const point = (axis === "x" ? x : y) - lead(container.getBoundingClientRect())
      + scroll() - scrollAtStart - grab + sourceSize / 2;
    return reorderDestination(slots, from, point);
  }
  return {
    move(x: number, y: number) {
      const bounds = container.getBoundingClientRect();
      const current = lead(bounds);
      const scrollDelta = scroll() - scrollAtStart;
      const viewport = trail(bounds) - current;
      const offset = (axis === "x" ? x : y) - current - grab;
      const within = Math.max(0, Math.min(Math.max(0, viewport - sourceSize), offset));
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
    prepareSettle() {
      const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
      if (reducedMotion.matches) return;
      // The siblings may still be sliding. Use their painted positions, not
      // the offsets we asked them to animate to.
      const first = items.map(element => lead(element.getBoundingClientRect()));
      return () => {
        if (reducedMotion.matches || !container.isConnected || container.closest("[inert]")) return;
        const last = items.map(element => element.parentElement === container ? lead(element.getBoundingClientRect()) : null);
        items.forEach((element, index) => {
          const end = last[index];
          if (end === null) return;
          const delta = first[index] - end;
          if (Math.abs(delta) < .5) return;
          stopSettling(element);
          animateSettling(element, shift(delta), element === item);
        });
      };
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
