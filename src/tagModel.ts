// The saved path is a hint and label only. Native code revalidates the whole identity before revealing a reference.
export type Tag = { id: string; name: string };
type WindowsTagIdentity = {
  path: string; volumeGuid: string; volumeSerial: string; fileId: number[]; creationTime: string; isDirectory: boolean;
};
type LinuxTagIdentity = {
  path: string; filesystemId: string; objectId: string; birth: string; isDirectory: boolean;
};
export type TagIdentity = WindowsTagIdentity | LinuxTagIdentity;
export type TagRelocation = { source: TagIdentity; destination: TagIdentity };
export type TagPlatform = "windows" | "linux";
export type TagAssignment = { id: string; name: string; identity: TagIdentity; tagIds: string[] };
export type Catalog = { version: 1; tags: Tag[]; assignments: TagAssignment[] };
export const maxTags = 64;
const maxAssignments = 1024;
const maxSize = 1_000_000;
const maxTagsPerItem = 12;
const storageKey = (platform: TagPlatform) => `wanderer.tags.${platform}.v1`;

const empty = (): Catalog => ({ version: 1, tags: [], assignments: [] });
const validId = (id: unknown): id is string => typeof id === "string" && /^[a-f0-9]{32}$/.test(id);
export function newTagId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, "0")).join("");
}
export function validTagName(value: string): string | null {
  const name = value.trim();
  return name && name.length <= 32 && !/[\u0000-\u001f]/.test(name) ? name : null;
}
function validText(value: unknown, maxLength: number): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= maxLength && !/[\u0000-\u001f]/.test(value);
}
function validIdentity(value: unknown): value is TagIdentity {
  if (!value || typeof value !== "object") return false;
  if ("filesystemId" in value) {
    const id = value as Partial<LinuxTagIdentity>;
    return validText(id.path, 4096) && id.path.startsWith("/") && typeof id.isDirectory === "boolean" &&
      validText(id.filesystemId, 32) && /^[a-f0-9]{32}$/.test(id.filesystemId) && /[1-9a-f]/.test(id.filesystemId) &&
      validText(id.objectId, 274) && /^[a-f0-9]{8}:[a-f0-9]{8}:(?:[a-f0-9]{2}){1,128}$/.test(id.objectId) &&
      validText(id.birth, 39) && /^[1-9][0-9]*$/.test(id.birth);
  }
  const id = value as Partial<WindowsTagIdentity>;
  return validText(id.path, 4096) && /^(?:\\\\\?\\)?[A-Za-z]:\\/.test(id.path) &&
    validText(id.volumeGuid, 64) && validText(id.volumeSerial, 20) && /^\d+$/.test(id.volumeSerial) &&
    validText(id.creationTime, 20) && /^-?\d+$/.test(id.creationTime) && typeof id.isDirectory === "boolean" &&
    Array.isArray(id.fileId) && id.fileId.length === 16 && id.fileId.some(byte => byte !== 0) &&
    id.fileId.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255);
}
function sameTagObject(a: TagIdentity, b: TagIdentity) {
  if ("filesystemId" in a) {
    return "filesystemId" in b && a.filesystemId === b.filesystemId && a.objectId === b.objectId &&
      a.birth === b.birth && a.isDirectory === b.isDirectory;
  }
  if ("filesystemId" in b) return false;
  return a.volumeGuid.toLowerCase() === b.volumeGuid.toLowerCase() && a.volumeSerial === b.volumeSerial &&
    a.creationTime === b.creationTime && a.isDirectory === b.isDirectory && a.fileId.every((byte, index) => byte === b.fileId[index]);
}
export function sameTagIdentity(a: TagIdentity, b: TagIdentity) {
  return a.path === b.path && sameTagObject(a, b);
}

/** Only call after an in-app move has succeeded and the native identity at
 * its returned path has been captured. Never follow an unverified path. */
export function relocateTag(catalog: Catalog, source: string, destination: TagIdentity): Catalog {
  if (!validIdentity(destination) || source === destination.path) return catalog;
  const existing = catalog.assignments.find(ref => ref.identity.path === source && sameTagObject(ref.identity, destination));
  return replaceTagIdentity(catalog, existing, destination);
}

// This transfer is intentionally distinct from same-volume relocation: only an
// identity pair issued by a completed native cross-volume transaction is valid.
export function transferTag(catalog: Catalog, { source, destination }: TagRelocation): Catalog {
  if (!validIdentity(source) || !validIdentity(destination) || source.path === destination.path ||
      source.isDirectory !== destination.isDirectory ||
      ("filesystemId" in source) !== ("filesystemId" in destination)) return catalog;
  return replaceTagIdentity(catalog, catalog.assignments.find(ref => sameTagIdentity(ref.identity, source)), destination);
}

function replaceTagIdentity(catalog: Catalog, existing: TagAssignment | undefined, destination: TagIdentity): Catalog {
  if (!existing) return catalog;
  const name = destination.path.split("filesystemId" in destination ? "/" : "\\").pop();
  if (!validText(name, 255)) return catalog;
  const atDestination = catalog.assignments.find(ref => sameTagIdentity(ref.identity, destination));
  const tagIds = [...new Set([...existing.tagIds, ...(atDestination?.tagIds ?? [])])];
  if (tagIds.length > maxTagsPerItem) return catalog;
  return { ...catalog, assignments: catalog.assignments
    .filter(ref => ref !== atDestination)
    .map(ref => ref === existing ? { ...ref, name, identity: destination, tagIds } : ref) };
}

export function readTags(platform: TagPlatform): Catalog {
  try {
    const raw = localStorage.getItem(storageKey(platform));
    if (!raw || raw.length > maxSize) return empty();
    const data = JSON.parse(raw) as Partial<Catalog> | null;
    if (!data || data.version !== 1 || !Array.isArray(data.tags) || !Array.isArray(data.assignments)) return empty();
    const tags: Tag[] = [];
    for (const tag of data.tags.slice(0, maxTags)) {
      const name = typeof tag?.name === "string" ? validTagName(tag.name) : null;
      if (!name || !validId(tag?.id) || tags.some(item => item.id === tag.id || item.name.toLowerCase() === name.toLowerCase())) continue;
      tags.push({ id: tag.id, name });
    }
    const assignments: TagAssignment[] = [];
    for (const item of data.assignments.slice(0, maxAssignments)) {
      if (!validId(item?.id) || !validText(item.name, 255) || !validIdentity(item.identity) || !Array.isArray(item.tagIds)
        || ("filesystemId" in item.identity) !== (platform === "linux")
        || assignments.some(old => old.id === item.id || sameTagIdentity(old.identity, item.identity))) continue;
      const tagIds = [...new Set(item.tagIds.filter(id => tags.some(tag => tag.id === id)))].slice(0, maxTagsPerItem);
      if (tagIds.length) assignments.push({ id: item.id, name: item.name, identity: item.identity, tagIds });
    }
    return { version: 1, tags, assignments };
  } catch { return empty(); }
}
export function saveTags(catalog: Catalog, platform: TagPlatform): void {
  const raw = JSON.stringify(catalog);
  if (raw.length > maxSize) throw new Error("Tag storage is full.");
  localStorage.setItem(storageKey(platform), raw);
}
export function createTag(catalog: Catalog, input: string): Catalog {
  const name = validTagName(input);
  if (!name || catalog.tags.length >= maxTags || catalog.tags.some(tag => tag.name.toLowerCase() === name.toLowerCase())) {
    throw new Error("This tag could not be added.");
  }
  return { ...catalog, tags: [...catalog.tags, { id: newTagId(), name }] };
}
export function assignTag(catalog: Catalog, item: { name: string; identity: TagIdentity }, tagId: string, assigned: boolean): Catalog {
  if (!validIdentity(item.identity) || !catalog.tags.some(tag => tag.id === tagId)) throw new Error("The tag or file is not available.");
  const existing = catalog.assignments.find(ref => sameTagIdentity(ref.identity, item.identity));
  const tagIds = existing?.tagIds ?? [];
  if (tagIds.includes(tagId) === assigned) return catalog;
  if (assigned && (tagIds.length >= maxTagsPerItem || !existing && catalog.assignments.length >= maxAssignments)) {
    throw new Error("Tag limit reached.");
  }
  const nextIds = assigned ? [...tagIds, tagId] : tagIds.filter(id => id !== tagId);
  const updated = catalog.assignments.filter(ref => ref !== existing);
  if (nextIds.length) updated.push({ name: item.name, identity: item.identity, id: existing?.id ?? newTagId(), tagIds: nextIds });
  return { ...catalog, assignments: updated };
}
export function deleteTag(catalog: Catalog, id: string): Catalog {
  return { ...catalog, tags: catalog.tags.filter(tag => tag.id !== id),
    assignments: catalog.assignments.map(ref => ({ ...ref, tagIds: ref.tagIds.filter(tag => tag !== id) })).filter(ref => ref.tagIds.length > 0) };
}
export function removeReference(catalog: Catalog, referenceId: string, tagId: string): Catalog {
  const item = catalog.assignments.find(ref => ref.id === referenceId);
  return item && item.tagIds.includes(tagId) ? assignTag(catalog, item, tagId, false) : catalog;
}
