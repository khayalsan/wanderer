export type Crop = { x: number; y: number; w: number; h: number };
export type PhotoTransform = { turn: number; flipX: boolean; flipY: boolean };
export const original: PhotoTransform = { turn: 0, flipX: false, flipY: false };

export function photoSize(width: number, height: number, transform: PhotoTransform) {
  return transform.turn % 2 ? { width: height, height: width } : { width, height };
}

export function boundedCrop(rect: Crop, width: number, height: number): Crop {
  const w = Math.min(width, Math.max(1, Math.round(rect.w)));
  const h = Math.min(height, Math.max(1, Math.round(rect.h)));
  return { x: Math.min(width - w, Math.max(0, Math.round(rect.x))),
    y: Math.min(height - h, Math.max(0, Math.round(rect.y))), w, h };
}

export function transformPhoto(action: "rotate" | "horizontal" | "vertical", transform: PhotoTransform,
  crop: Crop, width: number, height: number): { transform: PhotoTransform; crop: Crop } {
  if (action === "rotate") return {
    transform: { turn: (transform.turn + 1) % 4, flipX: transform.flipY, flipY: transform.flipX },
    crop: { x: height - crop.y - crop.h, y: crop.x, w: crop.h, h: crop.w },
  };
  if (action === "horizontal") return {
    transform: { ...transform, flipX: !transform.flipX }, crop: { ...crop, x: width - crop.x - crop.w },
  };
  return { transform: { ...transform, flipY: !transform.flipY }, crop: { ...crop, y: height - crop.y - crop.h } };
}

export function paintPhoto(canvas: HTMLCanvasElement, image: HTMLImageElement, transform: PhotoTransform, crop: Crop, scale = 1) {
  const size = photoSize(image.naturalWidth, image.naturalHeight, transform);
  canvas.width = Math.max(1, Math.round(crop.w * scale));
  canvas.height = Math.max(1, Math.round(crop.h * scale));
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Photo editing is unavailable in this window.");
  ctx.scale(canvas.width / crop.w, canvas.height / crop.h);
  ctx.translate(size.width / 2 - crop.x, size.height / 2 - crop.y);
  ctx.scale(transform.flipX ? -1 : 1, transform.flipY ? -1 : 1);
  ctx.rotate(transform.turn * Math.PI / 2);
  ctx.drawImage(image, -image.naturalWidth / 2, -image.naturalHeight / 2);
}
