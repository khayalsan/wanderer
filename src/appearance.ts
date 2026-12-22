import { themePresets } from "./themePresets.ts";

export const themes = ["system", "light", "dark", "linen", "lagoon", ...themePresets.map(preset => preset.id), "custom"] as const;
export type Theme = (typeof themes)[number];
export type CustomColors = { workspace: string; panels: string; text: string; accent: string };
export type Appearance = { theme: Theme; islands: boolean; thumbnails: boolean; automaticFolderSizes: boolean; custom: CustomColors };

export const defaultCustomColors: CustomColors = {
  workspace: "#f8fafc", panels: "#e9eff5", text: "#202733", accent: "#34678b",
};

const storageKey = "wanderer.appearance.v1";
const defaults: Appearance = { theme: "system", islands: false, thumbnails: true, automaticFolderSizes: false, custom: defaultCustomColors };

export function parseHexColor(value: unknown): string | null {
  return typeof value === "string" && value.length === (value.startsWith("#") ? 7 : 6) && /^#?[\da-f]{6}$/i.test(value)
    ? `#${value.replace(/^#/, "").toLowerCase()}` : null;
}

function readCustomColors(value: unknown): CustomColors {
  if (!value || typeof value !== "object") return defaultCustomColors;
  const saved = value as Record<string, unknown>;
  return {
    workspace: parseHexColor(saved.workspace) ?? defaultCustomColors.workspace,
    panels: parseHexColor(saved.panels) ?? defaultCustomColors.panels,
    text: parseHexColor(saved.text) ?? defaultCustomColors.text,
    accent: parseHexColor(saved.accent) ?? defaultCustomColors.accent,
  };
}

export function readAppearance(): Appearance {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storageKey) || "null");
    if (!saved || typeof saved !== "object") return defaults;
    const record = saved as Record<string, unknown>;
    return {
      theme: themes.includes(record.theme as Theme) ? record.theme as Theme : defaults.theme,
      islands: typeof record.islands === "boolean" ? record.islands : defaults.islands,
      thumbnails: typeof record.thumbnails === "boolean" ? record.thumbnails : defaults.thumbnails,
      automaticFolderSizes: record.automaticFolderSizes === true,
      custom: readCustomColors(record.custom),
    };
  } catch {
    return defaults;
  }
}

export function saveAppearance(value: Appearance): void {
  try {
    localStorage.setItem(storageKey, JSON.stringify(value));
  } catch {
    // Storage can be disabled; keep the current in-memory choice usable.
  }
}
