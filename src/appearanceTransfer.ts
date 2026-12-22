// Pure bridge from two explicit Wanderer 1.5 values. Deliberately never calls
// readAppearance/readLogoColor: their defaults are not the user's saved choices.
import { themes, type Theme } from "./appearance.ts";
import palettes from "../assets/logo-colors.json" with { type: "json" };

export const MAX_LEGACY_APPEARANCE_BYTES = 4 * 1024;

type Layout = "joined" | "islands";
type Logo = keyof typeof palettes;
type AppearanceSelection = {
  theme?: Theme;
  layout?: Layout;
  logo?: Logo;
};

export type AppearanceTransferResult =
  | { kind: "ready"; json: string }
  | { kind: "no-explicit-choices" }
  | { kind: "unsupported-platform" };

function hasOwn(record: object, name: string) {
  return Object.prototype.hasOwnProperty.call(record, name);
}

function knownTheme(value: unknown): value is Theme {
  return typeof value === "string" && themes.some(theme => theme === value);
}

function knownLogo(value: unknown): value is Logo {
  return typeof value === "string" && value.length <= 32 && hasOwn(palettes, value);
}

// The browser's ordinary JSON parser accepts repeated keys. The old app
// writes a single object with JSON.stringify, so a repeated *top-level* key
// is ambiguous, even when the two spellings differ by JSON escapes. This
// scanner only runs after JSON.parse validated an object, and never interprets
// nested settings. It recognizes key tokens, not their values.
function hasUniqueRootKeys(raw: string) {
  const seen = new Set<string>();
  let depth = 0;
  for (let at = 0; at < raw.length; at++) {
    switch (raw[at]) {
      case "{":
      case "[":
        depth++;
        break;
      case "}":
      case "]":
        depth--;
        break;
      case '"': {
        const begin = at++;
        while (at < raw.length && raw[at] !== '"') {
          at += raw[at] === "\\" ? 2 : 1;
        }
        if (at >= raw.length) return false;
        if (depth !== 1) break;
        let after = at + 1;
        while (raw[after] === " " || raw[after] === "\t" || raw[after] === "\n" || raw[after] === "\r") {
          after++;
        }
        if (raw[after] === ":") {
          const key = JSON.parse(raw.slice(begin, at + 1)) as string;
          if (seen.has(key)) return false;
          seen.add(key);
        }
        break;
      }
    }
  }
  return true;
}

function explicitAppearance(raw: unknown): Record<string, unknown> | null {
  if (
    typeof raw !== "string"
    || raw.length > MAX_LEGACY_APPEARANCE_BYTES
    || new TextEncoder().encode(raw).length > MAX_LEGACY_APPEARANCE_BYTES
  ) {
    return null;
  }
  try {
    const value: unknown = JSON.parse(raw);
    if (value !== null && typeof value === "object" && !Array.isArray(value) && hasUniqueRootKeys(raw)) {
      return value as Record<string, unknown>;
    }
    return null;
  } catch {
    return null;
  }
}

/**
 * Serialize the selected platform and raw values of ONLY
 * wanderer.appearance.v1 and wanderer.logoColor. Empty/malformed values
 * are not interpreted as defaults and unrelated fields cannot reach output.
 */
export function serializeAppearanceTransfer(
  platform: unknown,
  rawAppearance: unknown,
  rawLogoColor: unknown,
): AppearanceTransferResult {
  if (platform !== "linux" && platform !== "windows") {
    return { kind: "unsupported-platform" };
  }
  const source = explicitAppearance(rawAppearance);
  const appearance: AppearanceSelection = {};
  if (source !== null) {
    if (hasOwn(source, "theme") && knownTheme(source.theme)) {
      // A Custom selection is meaningful, but its colors are out of scope.
      appearance.theme = source.theme;
    }
    if (hasOwn(source, "islands") && typeof source.islands === "boolean") {
      appearance.layout = source.islands ? "islands" : "joined";
    }
  }
  if (knownLogo(rawLogoColor)) {
    appearance.logo = rawLogoColor;
  }
  if (Object.keys(appearance).length === 0) {
    return { kind: "no-explicit-choices" };
  }
  return {
    kind: "ready",
    json: JSON.stringify({
      format: "wanderer-transfer",
      version: 1,
      source: "1.5.0",
      platform,
      appearance,
    }, null, 2) + "\n",
  };
}
