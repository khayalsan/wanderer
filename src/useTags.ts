import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Entry, Folder } from "./demo";
import { assignTag, createTag, deleteTag, newTagId, readTags, relocateTag, removeReference, sameTagIdentity, saveTags, transferTag, type Catalog, type TagIdentity, type TagPlatform, type TagRelocation } from "./tagModel";
import type { TagResult, TagResults } from "./TagsPane";

export const maxTagSelection = 32;
export const canTagSelection = (entries: readonly Entry[]) => entries.length > 0 &&
  entries.length <= maxTagSelection && entries.every(item => item.kind === "file" || item.kind === "folder");

type TagItem = { name: string; identity: TagIdentity };
type Selected = { sessionKey: string; items: TagItem[] };
type KnownMove = { source: string; destination: string; folder?: boolean };
export type TagReveal = { folder: Folder; selected: string | null };
export function useTags(browsing: boolean, editing: boolean, selected: readonly Entry[], tabId: number, platform: TagPlatform) {
  const [catalog, setCatalog] = useState(() => readTags(platform));
  const catalogRef = useRef(catalog);
  const moveQueue = useRef(Promise.resolve());
  const [tagId, setTagId] = useState<string | null>(null);
  const [checkRevision, setCheckRevision] = useState(0);
  const [results, setResults] = useState<TagResults | null>(null);
  const [target, setTarget] = useState<Selected | null>(null);
  const targetRef = useRef<Selected | null>(null);
  const [selectionError, setSelectionError] = useState("");
  useLayoutEffect(() => {
    let current = true;
    targetRef.current = null;
    setTarget(null);
    setSelectionError("");
    if (!editing || !canTagSelection(selected)) return;
    const timer = window.setTimeout(async () => {
      try {
        const items: TagItem[] = [];
        for (const item of selected) {
          if (!current) return;
          const identity = await invoke<TagIdentity>("capture_tag_item", { path: item.path });
          if (identity.path !== item.path || identity.isDirectory !== (item.kind === "folder")) {
            throw new Error("The selection changed.");
          }
          items.push({ name: item.name, identity });
        }
        if (!current) return;
        const checked = { sessionKey: newTagId(), items };
        targetRef.current = checked;
        setTarget(checked);
      } catch (cause) {
        const reason = platform === "linux" && typeof cause === "string" ? cause : "";
        if (current) setSelectionError(reason || "Some selected items can’t be tagged. Check that they’re still available.");
      }
    }, 120);
    return () => { current = false; window.clearTimeout(timer); targetRef.current = null; };
  }, [editing, selected, tabId, platform]);

  useEffect(() => {
    if (!browsing || !tagId) return;
    let current = true;
    setResults({ tagId, status: "loading" });
    const check = async () => {
      try {
        const items: TagResult[] = [];
        const refs = catalog.assignments.filter(ref => ref.tagIds.includes(tagId));
        for (let start = 0; start < refs.length && current; start += 32) {
          const batch = refs.slice(start, start + 32);
          const checks = await invoke<boolean[]>("check_tag_items", { items: batch.map(ref => ref.identity) });
          items.push(...batch.map((ref, index): TagResult => ({
            referenceId: ref.id, name: ref.name, identity: ref.identity, kind: ref.identity.isDirectory ? "folder" : "file",
            location: ref.identity.path.replace(/^\\\\\?\\/, ""), available: checks[index] === true,
          })));
        }
        if (current) setResults({ tagId, status: "ready", items });
      } catch { if (current) setResults({ tagId, status: "error" }); }
    };
    void check();
    return () => { current = false; };
  }, [browsing, tagId, catalog, tabId, checkRevision]);

  const persist = useCallback((next: Catalog) => {
    saveTags(next, platform);
    catalogRef.current = next;
    setCatalog(next);
  }, [platform]);
  const noteMoves = useCallback((moves: KnownMove[]) => {
    const apply = async () => {
      for (const { source, destination, folder } of moves) {
        const separator = platform === "linux" ? "/" : "\\";
        const childPrefix = source.endsWith(separator) ? source : source + separator;
        const destinationPrefix = destination.endsWith(separator) ? destination : destination + separator;
        // Only check paths already tagged. Do not list or traverse the moved tree.
        const mapped = new Map<string, string>();
        for (const { identity } of catalogRef.current.assignments) {
          if (identity.path === source) mapped.set(source, destination);
          else if (folder && identity.path.startsWith(childPrefix)) {
            mapped.set(identity.path, destinationPrefix + identity.path.slice(childPrefix.length));
          }
        }
        const verified: { original: string; identity: TagIdentity }[] = [];
        for (const [original, path] of mapped) {
          try {
            const identity = await invoke<TagIdentity>("capture_tag_item", { path });
            // Never follow an alias to a path other than the one just derived.
            if (identity.path === path) verified.push({ original, identity });
          } catch {
            // Leave unresolved references unchanged.
          }
        }
        const current = catalogRef.current;
        const next = verified.reduce((catalog, { original, identity }) => relocateTag(catalog, original, identity), current);
        if (next !== current) {
          try { persist(next); } catch { /* Tag storage failure must not change the move outcome. */ }
        }
      }
    };
    moveQueue.current = moveQueue.current.then(apply, apply);
    return moveQueue.current;
  }, [persist, platform]);
  const noteMove = useCallback((source: string, destination: string, folder: boolean) => noteMoves([{ source, destination, folder }]), [noteMoves]);

  const moveTagIdentities = useCallback((path: string, folder: boolean) => {
    const separator = platform === "linux" ? "/" : "\\";
    const prefix = path.endsWith(separator) ? path : path + separator;
    return catalogRef.current.assignments.map(ref => ref.identity)
      .filter(identity => identity.path === path || (folder && identity.path.startsWith(prefix)));
  }, [platform]);

  const noteCrossDriveTags = useCallback((relocations: TagRelocation[]) => {
    const apply = () => {
      const current = catalogRef.current;
      const next = relocations.reduce(transferTag, current);
      if (next !== current) persist(next);
    };
    // Keep the queue alive even if storage rejects an update. The caller can
    // report the failed tag write separately from the successful file move.
    const work = moveQueue.current.then(apply, apply);
    moveQueue.current = work.catch(() => undefined);
    return work;
  }, [persist]);

  const counts = new Map<string, number>();
  for (const selectedItem of target?.items ?? []) {
    const ref = catalog.assignments.find(item => sameTagIdentity(item.identity, selectedItem.identity));
    for (const id of ref?.tagIds ?? []) counts.set(id, (counts.get(id) ?? 0) + 1);
  }
  async function checkedSelection(sessionKey: string) {
    const checked = targetRef.current;
    if (!editing || checked?.sessionKey !== sessionKey) throw new Error("Select the items again.");
    const available = await invoke<boolean[]>("check_tag_items", { items: checked.items.map(item => item.identity) });
    if (targetRef.current !== checked || available.length !== checked.items.length || !available.every(Boolean)) {
      throw new Error("An item moved or changed. No tags were updated.");
    }
    return checked;
  }

  return {
    noteMove, noteMoves, moveTagIdentities, noteCrossDriveTags, tags: catalog.tags, tagId, setTagId: (id: string) => { setTagId(id); setCheckRevision(value => value + 1); }, results,
    target: target && { sessionKey: target.sessionKey, total: target.items.length, counts }, selectionError,
    add: async (input: string) => { persist(createTag(catalogRef.current, input)); },
    delete: async (id: string) => {
      persist(deleteTag(catalogRef.current, id));
      if (tagId === id) setTagId(null);
    },
    removeReference: async (selectedTagId: string, referenceId: string) => {
      persist(removeReference(catalogRef.current, referenceId, selectedTagId));
    },
    findMoved: platform === "linux" ? undefined : async (selectedTagId: string, referenceId: string) => {
      const reference = catalogRef.current.assignments.find(ref =>
        ref.id === referenceId && ref.tagIds.includes(selectedTagId));
      if (!browsing || !reference) throw new Error("This tag reference is unavailable.");
      const [present] = await invoke<boolean[]>("check_tag_items", { items: [reference.identity] });
      if (present) { setCheckRevision(value => value + 1); return; }
      const resolved = await invoke<TagIdentity | null>("relink_tag_item", { identity: reference.identity });
      if (!resolved) throw new Error("This item couldn't be found by ID on its original drive.");
      const current = catalogRef.current;
      const unchanged = current.assignments.find(ref => ref.id === referenceId &&
        ref.tagIds.includes(selectedTagId) && sameTagIdentity(ref.identity, reference.identity));
      if (!unchanged) throw new Error("The tag changed. Select it again.");
      const updated = relocateTag(current, reference.identity.path, resolved);
      if (updated === current) throw new Error("The item changed. Select it again.");
      persist(updated);
    },
    assign: async (sessionKey: string, id: string, assigned: boolean) => {
      const checked = await checkedSelection(sessionKey);
      if (targetRef.current !== checked) throw new Error("Select the items again.");
      persist(checked.items.reduce((next, item) => assignTag(next, item, id, assigned), catalogRef.current));
    },
    createForSelection: async (sessionKey: string, name: string) => {
      const checked = await checkedSelection(sessionKey);
      if (targetRef.current !== checked) throw new Error("Select the items again.");
      const created = createTag(catalogRef.current, name);
      const id = created.tags[created.tags.length - 1].id;
      persist(checked.items.reduce((next, item) => assignTag(next, item, id, true), created));
    },
    reveal: async (selectedTagId: string, referenceId: string): Promise<TagReveal> => {
      const item = catalogRef.current.assignments.find(ref => ref.id === referenceId && ref.tagIds.includes(selectedTagId));
      if (!browsing || !item) throw new Error("This tag reference is unavailable.");
      const revealed = await invoke<TagReveal>("reveal_tag_item", { identity: item.identity }).catch(error => {
        setCheckRevision(value => value + 1);
        throw error;
      });
      if (!catalogRef.current.assignments.some(ref => ref.id === referenceId && ref.tagIds.includes(selectedTagId))) {
        throw new Error("This tag reference was removed.");
      }
      return revealed;
    },
  };
}
