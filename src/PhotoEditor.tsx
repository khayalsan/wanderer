import { useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { boundedCrop, original, paintPhoto, photoSize, transformPhoto, type Crop, type PhotoTransform } from "./photoEdit";
import "./PhotoEditor.css";

type Draft = { transform: PhotoTransform; crop: Crop };
type Grip = { id: number; x: number; y: number; start: Crop; mode: "draw" | "move" | "resize" };
type Props = { path: string; name: string; src: string; onCancel: () => void; onBusy: (busy: boolean) => void };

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
  const size = photoSize(width, height, transform);
  const pixelFields: [keyof Crop, string, number][] = crop ? [
    ["x", "Left", size.width - crop.w], ["y", "Top", size.height - crop.h],
    ["w", "Width", size.width], ["h", "Height", size.height],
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
    setDraft({ transform: original, crop: { x: 0, y: 0, w: width, h: height } });
  }
  function adjust(action: Parameters<typeof transformPhoto>[0]) {
    if (!draft) return;
    setStatus(null);
    setDraft(transformPhoto(action, draft.transform, draft.crop, size.width, size.height));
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
    const mode = target?.closest(".photo-crop-grip") ? "resize" : target?.closest(".photo-crop-frame") &&
      (crop.w < size.width || crop.h < size.height) ? "move" : "draw";
    try { event.currentTarget.setPointerCapture(event.pointerId); } catch { return; }
    grip.current = { id: event.pointerId, x, y, start: crop, mode };
    event.preventDefault();
  }
  function moveCrop(event: PointerEvent<HTMLDivElement>) {
    const drag = grip.current;
    if (!drag || drag.id !== event.pointerId) return;
    const { x, y } = point(event), dx = x - drag.x, dy = y - drag.y;
    if (drag.mode === "move") {
      setCrop({ ...drag.start, x: drag.start.x + dx, y: drag.start.y + dy });
    } else if (drag.mode === "resize") {
      setCrop({ ...drag.start, w: Math.min(size.width - drag.start.x, drag.start.w + dx),
        h: Math.min(size.height - drag.start.y, drag.start.h + dy) });
    } else if (Math.abs(dx) > 0 || Math.abs(dy) > 0) {
      setCrop({ x: Math.min(drag.x, x), y: Math.min(drag.y, y), w: Math.abs(dx), h: Math.abs(dy) });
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
      if (w && h) setDraft({ transform: original, crop: { x: 0, y: 0, w, h } });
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
        <div className="photo-crop-frame" aria-hidden="true" style={{
          left: `${crop.x * 100 / size.width}%`, top: `${crop.y * 100 / size.height}%`,
          width: `${crop.w * 100 / size.width}%`, height: `${crop.h * 100 / size.height}%`,
        }}><span className="photo-crop-grip"/></div>
      </div>}
    </div>
    <fieldset className="photo-fields" disabled={!draft || busy} aria-label="Crop in pixels">
      {crop && pixelFields.map(([key, label, max]) => <label key={key}>{label}
        <input type="number" step="1" min={key === "x" || key === "y" ? 0 : 1} max={max} value={crop[key]}
          onChange={event => {
            const value = event.currentTarget.valueAsNumber;
            if (Number.isFinite(value)) setCrop({ ...crop, [key]: value });
          }}/>
      </label>)}
    </fieldset>
    <div className="photo-footer">
      <label>Copy name <span><input value={filename} onChange={event => { setFilename(event.target.value); setStatus(null); }} disabled={busy}/>.png</span></label>
      <button type="button" onClick={onCancel} disabled={busy}>Back</button>
      <button type="button" className="photo-save" onClick={() => void save()} aria-disabled={!draft || busy || !filename.trim()}>{busy ? "Saving" : "Save copy"}</button>
    </div>
    {status && <div role={status.error ? "alert" : "status"} className={status.error ? "photo-error" : "photo-status"}>{status.text}</div>}
  </section>;
}
