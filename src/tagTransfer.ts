// Developer-only 1.5 reference bridge. Accepts only already supplied tag
// labels/IDs. No profile/storage access, file references, export UI, or Apply.
const MAX_TAGS = 64;
const MAX_V1_UNITS = 1_000_000;
const MAX_TRANSFER_UNITS = MAX_V1_UNITS + 512;
const MAX_TRANSFER_BYTES = MAX_TRANSFER_UNITS * 3;

type Tag = { id: string; name: string };

export type TagTransferResult =
  | { kind: "ready"; json: string }
  | {
      kind:
        | "unsupported-platform"
        | "unsupported-version"
        | "invalid-catalog"
        | "references-not-supported"
        | "too-large";
    };

// Inspect only known own data properties. Accessors, inherited fields, extra
// metadata and toJSON hooks on supplied objects are not part of V1.
function fields(value: unknown, names: readonly string[]): unknown[] | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) return null;
  if (Reflect.ownKeys(value).length !== names.length) return null;
  const result: unknown[] = [];
  for (const name of names) {
    const entry = Object.getOwnPropertyDescriptor(value, name);
    if (!entry?.enumerable || !("value" in entry)) return null;
    result.push(entry.value);
  }
  return result;
}

function arrayLength(value: unknown): number | null {
  if (!Array.isArray(value) || Object.getPrototypeOf(value) !== Array.prototype) return null;
  const length = Object.getOwnPropertyDescriptor(value, "length")?.value;
  return typeof length === "number" ? length : null;
}

/** Pure serializer for an explicitly supplied catalog. Platform is a caller
 * declaration, not authentication. It deliberately refuses to serialize
 * nonempty assignments rather than producing a lossy tag-only transfer. */
export function serializeTagTransfer(platform: unknown, value: unknown): TagTransferResult {
  if (platform !== "linux" && platform !== "windows") return { kind: "unsupported-platform" };
  try {
    const data = fields(value, ["version", "tags", "assignments"]);
    if (!data) return { kind: "invalid-catalog" };
    const [version, tags, assignments] = data;
    if (typeof version !== "number" || !Number.isInteger(version)) return { kind: "invalid-catalog" };
    if (version !== 1) return { kind: "unsupported-version" };

    const assignmentCount = arrayLength(assignments);
    if (assignmentCount === null) return { kind: "invalid-catalog" };
    // Do not enumerate or read even one assignment element.
    if (assignmentCount !== 0) return { kind: "references-not-supported" };
    if (Reflect.ownKeys(assignments as object).length !== 1) return { kind: "invalid-catalog" };

    const tagCount = arrayLength(tags);
    if (tagCount === null) return { kind: "invalid-catalog" };
    if (tagCount > MAX_TAGS) return { kind: "too-large" };
    const source = tags as object;
    if (Reflect.ownKeys(source).length !== tagCount + 1) return { kind: "invalid-catalog" };

    const projected: Tag[] = [];
    const ids = new Set<string>();
    const labels = new Set<string>();
    // Bound even the supplied spelling, before trim can erase long padding.
    let legacyUnits = '{"version":1,"tags":[],"assignments":[]}'.length;
    for (let index = 0; index < tagCount; index++) {
      const entry = Object.getOwnPropertyDescriptor(source, String(index));
      if (!entry?.enumerable || !("value" in entry)) return { kind: "invalid-catalog" };
      const members = fields(entry.value, ["id", "name"]);
      if (!members) return { kind: "invalid-catalog" };
      const [id, raw] = members;
      if (typeof id !== "string" || id.length !== 32 || !/^[a-f0-9]+$/.test(id) || typeof raw !== "string") {
        return { kind: "invalid-catalog" };
      }
      if (raw.length + id.length > MAX_V1_UNITS - legacyUnits) return { kind: "too-large" };
      const name = raw.trim();
      // A Unicode regex sees valid surrogate pairs as scalars. Lone UTF-16
      // surrogates cannot round-trip through the Rust UTF-8 decoder.
      if (!name || name.length > 32 || /[\u0000-\u001f\ud800-\udfff]/u.test(name)) {
        return { kind: "invalid-catalog" };
      }
      legacyUnits += JSON.stringify({ id, name: raw }).length + Number(index !== 0);
      if (legacyUnits > MAX_V1_UNITS) return { kind: "too-large" };
      const key = name.toLowerCase();
      if (ids.has(id) || labels.has(key)) return { kind: "invalid-catalog" };
      ids.add(id);
      labels.add(key);
      projected.push({ id, name });
    }

    const catalog = { version: 1, tags: projected, assignments: [] };
    const json = JSON.stringify({
      format: "wanderer-tags-transfer",
      version: 1,
      source: "1.5.0",
      platform,
      catalog,
    });
    if (
      JSON.stringify(catalog).length > MAX_V1_UNITS ||
      json.length > MAX_TRANSFER_UNITS ||
      new TextEncoder().encode(json).length > MAX_TRANSFER_BYTES
    ) {
      return { kind: "too-large" };
    }
    return { kind: "ready", json };
  } catch {
    return { kind: "invalid-catalog" };
  }
}
