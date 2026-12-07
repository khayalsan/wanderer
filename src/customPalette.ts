import type { CSSProperties } from "react";
import type { CustomColors } from "./appearance";

function rgb(hex: string) {
  return [1, 3, 5].map(offset => Number.parseInt(hex.slice(offset, offset + 2), 16));
}

function mix(from: string, to: string, amount: number): string {
  const end = rgb(to);
  return "#" + rgb(from).map((value, index) =>
    Math.round(value + (end[index] - value) * amount).toString(16).padStart(2, "0")
  ).join("");
}

function luminance(color: string): number {
  const channels = rgb(color).map(value => {
    const c = value / 255;
    return c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4;
  });
  return channels[0] * .2126 + channels[1] * .7152 + channels[2] * .0722;
}

function contrast(a: string, b: string): number {
  const x = luminance(a), y = luminance(b);
  return (Math.max(x, y) + .05) / (Math.min(x, y) + .05);
}

// The endpoint already passes. Keep the nearest passing mix; evaluate rounded
// colors, not theoretical channels, because CSS gets the serialized hex.
function fit(start: string, endpoint: string, passes: (color: string) => boolean): string {
  if (passes(start)) return start;
  let low = 0, high = 1, best = endpoint;
  for (let i = 0; i < 9; i++) {
    const amount = (low + high) / 2;
    const color = mix(start, endpoint, amount);
    if (passes(color)) { high = amount; best = color; } else low = amount;
  }
  return best;
}

export function customPalette(colors: CustomColors) {
  const canvas = colors.workspace;
  const dark = contrast(canvas, "#ffffff") > contrast(canvas, "#000000");
  const foreground = dark ? "#ffffff" : "#000000";
  const opposite = dark ? "#000000" : "#ffffff";
  const panel = fit(colors.panels, canvas, color => contrast(color, foreground) >= 4.5);
  const surface = (base: string, tint: string, amount: number) =>
    fit(mix(base, tint, amount), base, color => contrast(color, foreground) >= 4.5);
  const backdrop = surface(panel, foreground, dark ? .03 : .075);
  const toolbar = surface(panel, canvas, .26);
  const inspector = surface(panel, canvas, .48);
  const control = surface(canvas, panel, .28);
  const hover = surface(control, foreground, .08);
  const fileHover = surface(canvas, foreground, .06);
  const preview = surface(panel, foreground, .10);
  const selection = surface(canvas, colors.accent, .24);
  const pressed = surface(control, colors.accent, .32);
  const surfaces = [canvas, panel, backdrop, toolbar, inspector, control, hover, fileHover, preview, selection, pressed];
  const readable = (color: string, ratio = 4.5) =>
    fit(color, foreground, candidate => surfaces.every(background => contrast(candidate, background) >= ratio));
  const ink = readable(colors.text);
  const accent = readable(colors.accent);
  const styles = {
    colorScheme: dark ? "dark" : "light",
    "--ink": ink, "--muted": readable(mix(ink, canvas, .3)), "--subtle": readable(mix(ink, canvas, .38)),
    "--custom-line": readable(mix(panel, ink, .18), 1.3),
    "--accent": accent, "--accent-soft": selection, "--accent-ink": accent,
    "--backdrop": backdrop, "--toolbar": toolbar, "--sidebar": panel, "--canvas": canvas,
    "--inspector": inspector, "--control": control, "--control-border": readable(mix(panel, ink, .35), 3),
    "--control-hover": hover, "--control-pressed": pressed, "--switch-bg": readable(mix(canvas, ink, .38), 3),
    "--file-hover": fileHover, "--preview": preview,
    "--symbol": readable(mix(accent, ink, .42), 3), "--folder": readable(mix(accent, dark ? "#91bfff" : "#245f9c", .65), 3),
    "--image": readable(mix(accent, dark ? "#a7dbce" : "#21736e", .6), 3),
    "--code": readable(mix(accent, ink, .5), 3),
    "--pdf": readable(dark ? "#ffb3ad" : "#983f39"), "--archive": readable(dark ? "#d6b8e8" : "#76569a", 3),
    "--danger": readable(dark ? "#ffb3ad" : "#983f39"),
    "--focus": readable(colors.accent, 3), "--scrim": `${dark ? opposite : "#182334"}88`,
    "--theme-sample-canvas": canvas, "--theme-sample-panel": panel, "--theme-sample-accent": accent,
  } as CSSProperties;
  return { styles, adjusted: panel !== colors.panels || ink !== colors.text || accent !== colors.accent };
}
