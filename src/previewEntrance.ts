type PreviewOrigin = { x: number; y: number; width: number; height: number };

/** Capture before the preview makes the underlying folder inert. */
export function capturePreviewOrigin(canvas: HTMLElement | null, path: string): PreviewOrigin | null {
  if (!canvas?.isConnected || canvas.closest("[inert]")) return null;
  const row = Array.from(canvas.querySelectorAll<HTMLElement>(".file-item[data-path]"))
    .find(item => item.dataset.path === path);
  if (!row) return null;
  const symbol = row.querySelector<HTMLElement>(".file-symbol") ?? row;
  const item = symbol.getBoundingClientRect();
  const area = canvas.getBoundingClientRect();
  const left = Math.max(0, item.left, area.left);
  const right = Math.min(window.innerWidth, item.right, area.right);
  const top = Math.max(0, item.top, area.top);
  const bottom = Math.min(window.innerHeight, item.bottom, area.bottom);
  if (right - left < 8 || bottom - top < 8) return null;
  return { x: (right + left) / 2, y: (top + bottom) / 2, width: right - left, height: bottom - top };
}

export function animatePreviewEntrance(panel: HTMLElement, origin: PreviewOrigin | null) {
  const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  if (!origin || motion.matches || typeof panel.animate !== "function") return;

  // Disable the centered fallback before measuring the final dialog position.
  panel.dataset.previewEntrance = "from-file";
  const target = panel.getBoundingClientRect();
  if (!target.width || !target.height) {
    delete panel.dataset.previewEntrance;
    return;
  }
  const x = origin.x - (target.left + target.width / 2);
  const y = origin.y - (target.top + target.height / 2);
  const scale = Math.min(0.42, Math.max(0.10, Math.min(origin.width / target.width, origin.height / target.height)));
  const animation = panel.animate([
    { transform: `translate(${x}px, ${y}px) scale(${scale})`, opacity: 0.18 },
    { transform: "translate(0, 0) scale(1)", opacity: 1 },
  ], { duration: 240, easing: "cubic-bezier(.2, .78, .22, 1)" });

  const stop = () => animation.cancel();
  const onPreference = () => { if (motion.matches) stop(); };
  motion.addEventListener("change", onPreference);
  return () => {
    stop();
    motion.removeEventListener("change", onPreference);
  };
}
