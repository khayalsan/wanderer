import { StyledSelect } from "./StyledSelect";
import { useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { boundedCrop, cropHandles, cropRatios, drawCrop, fitCropRatio, original, paintPhoto, photoSize, resizeCrop,
  setCropDimension, transformPhoto, type Crop, type CropHandle, type CropRatio, type PhotoTransform } from "./photoEdit";
import "./PhotoEditor.css";

type Draft = { transform: PhotoTransform; crop: Crop; ratio: CropRatio | null };
type Grip = { id: number; x: number; y: number; start: Crop; mode: "draw" | "move" | "resize"; handle?: CropHandle; ratio: CropRatio | null };
type Props = { path: string; name: string; src: string; onCancel: () => void; onBusy: (busy: boolean) => void };

type PixelFieldProps = { label: string; value: number; min: number; max: number; step: number; onEdit: (value: number) => void };

function PixelField({ label, value, min, max, step, onEdit }: PixelFieldProps) {
  // Keep the typed string until blur so a preset can snap the crop without
  // rewriting a number before the user finishes typing it.
  const [text, setText] = useState<string | null>(null);
  return <label>{label}
    <input type="number" min={min} max={max} step={step} value={text ?? value}
      onChange={event => { setText(event.currentTarget.value); onEdit(event.currentTarget.valueAsNumber); }}
      onBlur={() => setText(null)}
      onKeyDown={event => { if (event.key === "Enter") event.currentTarget.blur(); }}/>
  </label>;
}

export function PhotoEditor({ path, name, src, onCancel, onBusy }: Props) {
  const image = useRef<HTMLImageElement>(null);
  const preview = useRef<HTMLCanvasElement>(null);
  const grip = useRef<Grip | null>(null);
  const writing = useRef(false);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [filename, setFilename] = useState(() => name.replace(/\.[^.]+$/, "") + " edited");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ error: boolean; text: string } | null>(null);
  const width = image.current?.naturalWidth || 0, height = image.current?.naturalHeight || 0;
  const transform = draft?.transform ?? original;
  const crop = draft?.crop;
  const ratio = draft?.ratio ?? null;
  const size = photoSize(width, height, transform);
  const ratioMax = ratio ? Math.floor(Math.min(size.width / ratio[0], size.height / ratio[1])) : 0;
  const pixelFields: [keyof Crop, string, number, number, number][] = crop ? [
    ["x", "Left", 0, size.width - crop.w, 1], ["y", "Top", 0, size.height - crop.h, 1],
    ["w", "Width", ratio?.[0] ?? 1, ratio ? ratio[0] * ratioMax : size.width, ratio?.[0] ?? 1],
    ["h", "Height", ratio?.[1] ?? 1, ratio ? ratio[1] * ratioMax : size.height, ratio?.[1] ?? 1],
  ] : [];

  useLayoutEffect(() => {
    if (!preview.current || !image.current || !size.width || !size.height) return;
    try {
      paintPhoto(preview.current, image.current, transform, { x: 0, y: 0, w: size.width, h: size.height },
        Math.min(1, 960 / Math.max(size.width, size.height)));
    } catch (cause) {
      setStatus({ error: true, text: String(cause) });
    }
  }, [size.width, size.height, transform]);

  const setCrop = (next: Crop) => {
    setStatus(null);
    setDraft(value => value && { ...value, crop: boundedCrop(next, size.width, size.height) });
  };
  function reset() {
    setStatus(null);
    setDraft({ transform: original, crop: { x: 0, y: 0, w: width, h: height }, ratio: null });
  }
  function adjust(action: Parameters<typeof transformPhoto>[0]) {
    if (!draft) return;
    setStatus(null);
    const next = transformPhoto(action, draft.transform, draft.crop, size.width, size.height);
    const nextRatio: CropRatio | null = action === "rotate" && ratio ? [ratio[1], ratio[0]] : ratio;
    setDraft({ ...next, ratio: nextRatio });
  }
  function chooseRatio(value: string) {
    if (!draft) return;
    const next = cropRatios.find(item => item.join(":") === value) ?? null;
    setStatus(null);
    setDraft({ ...draft, ratio: next, crop: next ? fitCropRatio(draft.crop, next, size.width, size.height) : draft.crop });
  }
  function editPixel(key: keyof Crop, value: number) {
    if (!crop || !Number.isFinite(value)) return;
    setCrop(key === "w" || key === "h" ? setCropDimension(crop, key, value, size.width, size.height, ratio)
      : { ...crop, [key]: value });
  }
  function point(event: PointerEvent<HTMLDivElement>) {
    const bounds = event.currentTarget.getBoundingClientRect();
    const x = Math.round((event.clientX - bounds.left) * size.width / bounds.width);
    const y = Math.round((event.clientY - bounds.top) * size.height / bounds.height);
    return { x: Math.max(0, Math.min(size.width, x)), y: Math.max(0, Math.min(size.height, y)) };
  }
  function startCrop(event: PointerEvent<HTMLDivElement>) {
    if (!crop || busy || event.button !== 0 || !event.isPrimary || grip.current) return;
    const { x, y } = point(event);
    const target = event.target instanceof HTMLElement ? event.target : null;
    const edge = target?.closest<HTMLElement>(".photo-crop-grip")?.dataset.handle;
    const handle = cropHandles.find(item => item === edge);
    const mode = handle ? "resize" : target?.closest(".photo-crop-frame") &&
      (crop.w < size.width || crop.h < size.height) ? "move" : "draw";
    try { event.currentTarget.setPointerCapture(event.pointerId); } catch { return; }
    if (document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
    grip.current = { id: event.pointerId, x, y, start: crop, mode, handle, ratio };
    event.preventDefault();
  }
  function moveCrop(event: PointerEvent<HTMLDivElement>) {
    const drag = grip.current;
    if (!drag || drag.id !== event.pointerId) return;
    const { x, y } = point(event), dx = x - drag.x, dy = y - drag.y;
    const constraint = drag.ratio ? { ratio: drag.ratio, exact: true }
      : event.shiftKey ? { ratio: [drag.start.w, drag.start.h] as const, exact: false } : null;
    if (drag.mode === "move") {
      setCrop({ ...drag.start, x: drag.start.x + dx, y: drag.start.y + dy });
    } else if (drag.mode === "resize" && drag.handle) {
      setCrop(resizeCrop(drag.start, drag.handle, dx, dy, size.width, size.height, constraint));
    } else if (Math.abs(dx) > 0 || Math.abs(dy) > 0) {
      const next = drawCrop(drag.x, drag.y, dx, dy, size.width, size.height, constraint);
      if (next) setCrop(next);
    }
  }
  function endCrop(event: PointerEvent<HTMLDivElement>) {
    if (grip.current?.id !== event.pointerId) return;
    grip.current = null;
  }

  async function save() {
    if (!draft || !image.current || !filename.trim() || writing.current) return;
    const newName = filename.trim() + ".png";
    writing.current = true;
    onBusy(true);
    setBusy(true);
    setStatus(null);
    const result = document.createElement("canvas");
    try {
      paintPhoto(result, image.current, transform, draft.crop);
      const png = await new Promise<Blob>((resolve, reject) => result.toBlob(
        blob => blob && blob.type === "image/png" ? resolve(blob) : reject(new Error("The photo could not be encoded.")), "image/png"));
      result.width = result.height = 0;
      const payload = await new Blob([JSON.stringify({ path, newName }), "\n", png]).arrayBuffer();
      await invoke<string>("save_image_copy", payload);
      setStatus({ error: false, text: `Saved ${newName}` });
    } catch (cause) {
      setStatus({ error: true, text: String(cause) });
    } finally {
      result.width = result.height = 0;
      writing.current = false;
      setBusy(false);
      onBusy(false);
    }
  }

  return <section className="photo-editor" aria-label="Edit photo" aria-busy={busy}>
    <img ref={image} src={src} alt="" hidden onLoad={event => {
      const { naturalWidth: w, naturalHeight: h } = event.currentTarget;
      if (w && h) setDraft({ transform: original, crop: { x: 0, y: 0, w, h }, ratio: null });
    }} onError={() => setStatus({ error: true, text: "The photo could not be opened." })}/>
    <fieldset className="photo-tools" disabled={!draft || busy} aria-label="Transform photo">
      <button type="button" onClick={() => adjust("rotate")}>Rotate 90°</button>
      <button type="button" onClick={() => adjust("horizontal")}>Flip horizontal</button>
      <button type="button" onClick={() => adjust("vertical")}>Flip vertical</button>
      <button type="button" onClick={reset}>Reset</button>
    </fieldset>
    <div className="photo-stage">
      {crop && <div className="photo-crop" style={{ "--photo-ratio": size.width / size.height } as CSSProperties}
        onPointerDown={startCrop} onPointerMove={moveCrop}
        onPointerUp={event => { moveCrop(event); endCrop(event); }} onPointerCancel={endCrop} onLostPointerCapture={endCrop}>
        <canvas ref={preview} aria-label={name}/>
        <svg className="photo-crop-mask" aria-hidden="true" viewBox={`0 0 ${size.width} ${size.height}`} preserveAspectRatio="none">
          <path fillRule="evenodd" d={`M0 0H${size.width}V${size.height}H0Z M${crop.x} ${crop.y}h${crop.w}v${crop.h}h-${crop.w}Z`}/>
        </svg>
        <div className="photo-crop-frame" aria-hidden="true" style={{
          left: `${crop.x * 100 / size.width}%`, top: `${crop.y * 100 / size.height}%`,
          width: `${crop.w * 100 / size.width}%`, height: `${crop.h * 100 / size.height}%`,
        }}>{cropHandles.map(handle => <span className="photo-crop-grip" key={handle} data-handle={handle}/>)}</div>
      </div>}
    </div>
    <fieldset className="photo-fields" disabled={!draft || busy} aria-label="Crop in pixels">
      <StyledSelect label="Aspect ratio" prefix="Ratio" value={ratio?.join(":") ?? "free"}
        disabled={!draft || busy} onChange={chooseRatio}
        options={[{ value: "free", label: "Free" }, ...cropRatios.map(([w, h]) => ({
          value: `${w}:${h}`, label: `${w}:${h}`, disabled: w > size.width || h > size.height,
        }))]}/>
      {crop && pixelFields.map(([key, label, min, max, step]) => <PixelField key={key} label={label} value={crop[key]}
        min={min} max={max} step={step} onEdit={value => editPixel(key, value)}/>)}
    </fieldset>
    <div className="photo-footer">
      <label>Copy name <span><input value={filename} onChange={event => { setFilename(event.target.value); setStatus(null); }} disabled={busy}/>.png</span></label>
      <button type="button" onClick={onCancel} disabled={busy}>Back</button>
      <button type="button" className="photo-save" onClick={() => void save()} aria-disabled={!draft || busy || !filename.trim()}>{busy ? "Saving" : "Save copy"}</button>
    </div>
    {status && <div role={status.error ? "alert" : "status"} className={status.error ? "photo-error" : "photo-status"}>{status.text}</div>}
  </section>;
}
