import { useEffect, useRef } from "react";
import { defaultWindowIcon } from "@tauri-apps/api/app";
import { Image as TauriImage } from "@tauri-apps/api/image";
import { getCurrentWindow } from "@tauri-apps/api/window";
import artwork from "../assets/wanderer-icon.svg?raw";

export const logoColors = [
  { id: "blue", label: "Original blue", colors: ["#d9e5f6", "#91addb", "#7192c8"] },
  { id: "emerald", label: "Emerald", colors: ["#d2efe1", "#4c9c7e", "#2b725b"] },
  { id: "amber", label: "Amber", colors: ["#f5e3bc", "#b78a45", "#8b6028"] },
  { id: "violet", label: "Violet", colors: ["#e5daf5", "#8a6cbb", "#694a9a"] },
  { id: "rose", label: "Rose", colors: ["#f0d4dd", "#b56985", "#914863"] },
  { id: "slate", label: "Slate", colors: ["#dce3ec", "#72839a", "#506176"] },
] as const;
export type LogoColor = (typeof logoColors)[number]["id"];
const key = "wanderer.logoColor";

export function readLogoColor(): LogoColor {
  try { return logoColors.find(item => item.id === localStorage.getItem(key))?.id ?? "blue"; }
  catch { return "blue"; }
}

export function saveLogoColor(color: LogoColor) {
  try { localStorage.setItem(key, color); } catch { /* The choice still applies to this session. */ }
}

function iconSource(color: LogoColor) {
  const [tab, top, bottom] = logoColors.find(item => item.id === color)!.colors;
  const svg = artwork.replace("#d9e5f6", tab).replace("#91addb", top).replace("#7192c8", bottom);
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

export function BrandIcon({ color, size }: { color: LogoColor; size: number }) {
  return <img src={iconSource(color)} width={size} height={size} alt="" draggable={false}/>;
}

let iconChange = Promise.resolve();
export function useNativeLogoColor(enabled: boolean, color: LogoColor) {
  const changed = useRef(false);
  useEffect(() => {
    if (!enabled || (color === "blue" && !changed.current)) return;
    let active = true;
    iconChange = iconChange.then(async () => {
      if (!active) return;
      let icon: TauriImage | null;
      if (color === "blue") {
        icon = await defaultWindowIcon();
      } else {
        const image = new window.Image();
        image.src = iconSource(color);
        await image.decode();
        if (!active) return;
        const size = 48;
        const canvas = document.createElement("canvas");
        canvas.width = canvas.height = size;
        const context = canvas.getContext("2d");
        if (!context) return;
        context.drawImage(image, 0, 0, size, size);
        icon = await TauriImage.new(new Uint8Array(context.getImageData(0, 0, size, size).data), size, size);
      }
      if (!icon) return;
      try {
        if (!active) return;
        // The OS window icon is independent of the packaged installer/shortcut icon.
        changed.current = true;
        await getCurrentWindow().setIcon(icon);
      } finally {
        await icon.close();
      }
    }).catch(() => { /* Keep the in-app color if the compositor doesn't accept a window icon. */ });
    return () => { active = false; };
  }, [enabled, color]);
}
