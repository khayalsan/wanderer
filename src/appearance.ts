export const themes = ["system", "light", "dark", "linen", "lagoon"] as const;
export type Theme = (typeof themes)[number];
export type Appearance = { theme: Theme; islands: boolean };

const storageKey = "wanderer.appearance.v1";
const defaults: Appearance = { theme: "system", islands: false };

export function readAppearance(): Appearance {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storageKey) || "null");
    if (!saved || typeof saved !== "object") return defaults;
    const record = saved as Record<string, unknown>;
    return {
      theme: themes.includes(record.theme as Theme) ? record.theme as Theme : defaults.theme,
      islands: typeof record.islands === "boolean" ? record.islands : defaults.islands,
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
