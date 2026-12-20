import { Fragment, type ReactNode, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BrandIcon, type LogoColor } from "./BrandIcon";
import "./WindowChrome.css";

type CaptionAction = "minimize" | "maximize" | "close";
const icons = {
  minimize: "M3 8h10",
  maximize: "M3.5 3.5h9v9h-9z",
  restore: "M5.5 5.5h7v7h-7z M3.5 10V3.5H10",
  close: "m4 4 8 8m0-8-8 8",
};

// Serialize decoration changes across remounts (including a dev hot reload).
let decorationChange = Promise.resolve();
function changeDecorations(callback: () => Promise<void>) {
  decorationChange = decorationChange.then(callback);
  decorationChange = decorationChange.catch(() => {});
}

export function WindowChrome({ enabled, toolbar, tabs, logo }: { enabled: boolean; toolbar: ReactNode; tabs: ReactNode; logo: LogoColor }) {
  const [custom, setCustom] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const disableCustom = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!enabled) return;
    const windowApi = getCurrentWindow();
    const forcedColors = window.matchMedia("(forced-colors: active)");
    let active = true;
    let keepNative = false;
    let resizeFrame = 0;

    const refreshMaximized = () => {
      window.cancelAnimationFrame(resizeFrame);
      resizeFrame = window.requestAnimationFrame(() => {
        void windowApi.isMaximized().then(value => { if (active) setMaximized(value); }).catch(() => {});
      });
    };
    const sync = () => changeDecorations(async () => {
      if (!active) return;
      const native = forcedColors.matches || keepNative;
      if (!native) {
        const value = await windowApi.isMaximized();
        if (!active) return;
        setMaximized(value);
      }
      await windowApi.setDecorations(native);
      if (active) setCustom(!native);
    });
    // Keep Windows chrome until React has rendered and the caption APIs answer.
    const initial = window.requestAnimationFrame(sync);
    disableCustom.current = () => { keepNative = true; sync(); };
    forcedColors.addEventListener("change", sync);
    window.addEventListener("resize", refreshMaximized);
    return () => {
      active = false;
      disableCustom.current = null;
      window.cancelAnimationFrame(initial);
      window.cancelAnimationFrame(resizeFrame);
      forcedColors.removeEventListener("change", sync);
      window.removeEventListener("resize", refreshMaximized);
      changeDecorations(() => windowApi.setDecorations(true));
    };
  }, [enabled]);

  const run = async (action: CaptionAction) => {
    try {
      const windowApi = getCurrentWindow();
      if (action === "close") await windowApi.close();
      else if (action === "minimize") await windowApi.minimize();
      else {
        await windowApi.toggleMaximize();
        setMaximized(await windowApi.isMaximized());
      }
    } catch { disableCustom.current?.(); }
  };
  const maximizeLabel = maximized ? "Restore window" : "Maximize window";
  const controls = ([
    ["minimize", "Minimize window", icons.minimize],
    ["maximize", maximizeLabel, maximized ? icons.restore : icons.maximize],
    ["close", "Close window", icons.close],
  ] as const).map(([action, label, path]) =>
    <button key={action} className={"window-caption-button window-caption-" + action} type="button"
      aria-label={label} title={label} onClick={() => void run(action)}>
      <svg viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.2"
        strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d={path}/></svg>
    </button>,
  );

  return <>
    {custom && <div key="titlebar" className="wanderer-titlebar">
      <span className="window-brand" title="Wanderer" data-tauri-drag-region><BrandIcon color={logo} size={21}/></span>
      {tabs}
      <div className="window-drag-space" data-tauri-drag-region aria-hidden="true"/>
      <div className="window-caption-controls" role="group" aria-label="Window controls">{controls}</div>
    </div>}
    <Fragment key="toolbar">{toolbar}</Fragment>
    {!custom && <Fragment key="fallback-tabs">{tabs}</Fragment>}
  </>;
}
