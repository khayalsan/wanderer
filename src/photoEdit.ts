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

export const cropHandles = ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as const;
export type CropHandle = typeof cropHandles[number];
export const cropRatios = [[1, 1], [1, 2], [2, 1], [2, 3], [3, 2], [3, 4], [4, 3], [9, 16], [16, 9]] as const;
export type CropRatio = readonly [number, number];

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

function scaledRatio(
  ratio: CropRatio, scale: number, maxW: number, maxH: number, exact: boolean,
): Pick<Crop, "w" | "h"> | null {
  const [rw, rh] = ratio;
  const maxScale = Math.min(maxW / rw, maxH / rh);
  if (maxW < 1 || maxH < 1) return null;
  if (exact) {
    const units = Math.floor(maxScale);
    if (units < 1) return null;
    const steps = clamp(Math.round(scale), 1, units);
    return { w: steps * rw, h: steps * rh };
  }
  // Arbitrary Shift ratios are continuous during the gesture, then rounded
  // to whole pixels. Requiring exact multiples would freeze many rectangles.
  const fitted = Math.min(scale, maxScale);
  return {
    w: clamp(Math.round(fitted * rw), 1, maxW),
    h: clamp(Math.round(fitted * rh), 1, maxH),
  };
}

export function fitCropRatio(crop: Crop, ratio: CropRatio, width: number, height: number): Crop {
  const scale = Math.floor(Math.min(crop.w / ratio[0], crop.h / ratio[1]));
  const size = scaledRatio(ratio, scale, width, height, true);
  if (!size) return crop;
  return boundedCrop({
    x: crop.x + (crop.w - size.w) / 2,
    y: crop.y + (crop.h - size.h) / 2,
    ...size,
  }, width, height);
}

export function setCropDimension(crop: Crop, axis: "w" | "h", value: number, width: number, height: number, ratio: CropRatio | null): Crop {
  if (!ratio) return boundedCrop({ ...crop, [axis]: value }, width, height);
  const size = scaledRatio(ratio, value / ratio[axis === "w" ? 0 : 1], width, height, true);
  return size ? boundedCrop({ ...crop, ...size }, width, height) : crop;
}

type CropConstraint = { ratio: CropRatio; exact: boolean } | null;

export function drawCrop(
  x: number, y: number, dx: number, dy: number, width: number, height: number, constraint: CropConstraint,
): Crop | null {
  const toWest = dx < 0 || (dx === 0 && x === width);
  const toNorth = dy < 0 || (dy === 0 && y === height);
  const maxW = toWest ? x : width - x, maxH = toNorth ? y : height - y;
  if (maxW < 1 || maxH < 1) return null;
  const size = constraint ? projectedRatio(constraint, Math.abs(dx), Math.abs(dy), maxW, maxH, true, true)
    : { w: clamp(Math.abs(dx), 1, maxW), h: clamp(Math.abs(dy), 1, maxH) };
  if (!size) return null;
  return { x: toWest ? x - size.w : x, y: toNorth ? y - size.h : y, ...size };
}

function projectedRatio(constraint: NonNullable<CropConstraint>, w: number, h: number, maxW: number, maxH: number,
  horizontal: boolean, vertical: boolean) {
  const { ratio, exact } = constraint;
  const [rw, rh] = ratio;
  // Project a corner drag onto the ratio diagonal; an edge drag follows
  // only its own axis and grows/shrinks the other one around its center.
  const scale = horizontal && vertical ? (w * rw + h * rh) / (rw * rw + rh * rh)
    : horizontal ? w / rw : h / rh;
  return scaledRatio(ratio, Math.max(0, scale), maxW, maxH, exact);
}

export function resizeCrop(
  crop: Crop, handle: CropHandle, dx: number, dy: number, width: number, height: number, constraint: CropConstraint,
): Crop {
  const west = handle.includes("w"), east = handle.includes("e");
  const north = handle.includes("n"), south = handle.includes("s");
  const horizontal = west || east, vertical = north || south;
  const right = crop.x + crop.w, bottom = crop.y + crop.h;
  const centerX = crop.x + crop.w / 2, centerY = crop.y + crop.h / 2;
  const maxW = west ? right : east ? width - crop.x : Math.floor(2 * Math.min(centerX, width - centerX));
  const maxH = north ? bottom : south ? height - crop.y : Math.floor(2 * Math.min(centerY, height - centerY));
  const w = crop.w + (west ? -dx : east ? dx : 0);
  const h = crop.h + (north ? -dy : south ? dy : 0);
  const size = constraint ? projectedRatio(constraint, w, h, maxW, maxH, horizontal, vertical)
    : { w: clamp(w, 1, maxW), h: clamp(h, 1, maxH) };
  if (!size) return crop;
  return boundedCrop({
    x: west ? right - size.w : east ? crop.x : centerX - size.w / 2,
    y: north ? bottom - size.h : south ? crop.y : centerY - size.h / 2,
    ...size,
  }, width, height);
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
