import { useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Entry } from "./demo";
import type { TagIdentity } from "./tagModel";

const maxCandidates = 48;
const maxCached = 80;
const maxConcurrent = 2;
const freshFor = 30_000;
const maxDataLength = 87_500; // 64 KiB of image bytes encoded as Base64.
const maxDetailDataLength = 2_796_226; // 2 MiB encoded as Base64, plus the PNG data prefix.
const detailPrefix = "\0"; // Internal cache namespace; a Windows path cannot contain NUL.
const empty: ReadonlyMap<string, string> = new Map();
// Folder and search views can overlap during a modal transition. Admit at
// most two jobs across them so native saturation isn't cached as a miss.
let activeJobs = 0;
const waiting = new Set<() => void>();

export function isThumbnailCandidate(item: Entry | null | undefined): item is Entry {
  return item?.kind === "file" && item.size !== null && item.size <= 4 * 1024 * 1024 && /\.(?:png|jpe?g)$/i.test(item.name);
}

export function thumbnailPaths(entries: readonly Entry[], first: number, last: number,
  firstVisible: number, lastVisible: number, selectedImage?: Entry | null): string[] {
  const priority = isThumbnailCandidate(selectedImage) ? selectedImage.path : null;
  const paths = priority ? [priority] : [];
  const scan = (from: number, to: number) => {
    for (let index = from; index < to && paths.length < maxCandidates; index++) {
      const item = entries[index];
      if (isThumbnailCandidate(item) && item.path !== priority) paths.push(item.path);
    }
  };
  const start = Math.min(last, Math.max(first, firstVisible));
  const end = Math.min(last, Math.max(start, lastVisible));
  scan(start, end);
  scan(end, last);
  scan(first, start);
  return paths;
}

type Scope = object;
export type SearchThumbnailIdentity = { path: string; revision: string; isDirectory: boolean };
type Result = { image: string | null; until: number };
type Request = { scope: Scope; path: string };
type Work = {
  scope: Scope | null;
  wanted: readonly string[];
  cache: Map<string, Result>;
  running: Set<Request>;
  tags?: ReadonlyMap<string, TagIdentity>;
  search?: ReadonlyMap<string, SearchThumbnailIdentity>;
};

function imageUrl(value: unknown, detail: boolean): string | null {
  return typeof value === "string" && value.length <= (detail ? maxDetailDataLength : maxDataLength) && /^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(value)
    ? value : null;
}

/** Queue only the active viewport plus the selected photo in Details. */
export function useFileThumbnails(scope: Scope | null, wanted: readonly string[], detailPath: string | null,
  tags?: ReadonlyMap<string, TagIdentity>, search?: ReadonlyMap<string, SearchThumbnailIdentity>, suspended = false) {
  const detailKey = detailPath ? detailPrefix + detailPath : null;
  const queue = useMemo(() => detailKey ? [detailKey, ...wanted] : wanted, [detailKey, wanted]);
  const work = useRef<Work>({ scope: null, wanted: [], cache: new Map(), running: new Set() });
  const [ready, setReady] = useState<{ scope: Scope; images: ReadonlyMap<string, string> } | null>(null);
  const pump = useCallback(function drain() {
    waiting.delete(drain);
    const state = work.current;
    const scope = state.scope;
    if (!scope || !state.wanted.length || document.hidden) return;
    while (activeJobs < maxConcurrent) {
      const now = Date.now();
      const path = state.wanted.find(path => (state.cache.get(path)?.until ?? 0) <= now &&
        ![...state.running].some(request => request.scope === scope && request.path === path));
      if (!path) return;
      const detail = path.startsWith(detailPrefix);
      const request = { scope, path };
      state.running.add(request);
      activeJobs++;
      const receive = (value: unknown) => {
        if (state.scope !== scope || !state.wanted.includes(path)) return;
        const image = imageUrl(value, detail);
        const oldImage = state.cache.get(path)?.image ?? null;
        state.cache.delete(path);
        state.cache.set(path, { image, until: Date.now() + freshFor });
        let changed = oldImage !== image;
        // Keep visible results and evict older offscreen images first. Cache
        // misses as well so unsupported inputs don't repeat on every scroll.
        for (const saved of state.cache.keys()) {
          if (state.cache.size <= maxCached) break;
          if (!state.wanted.includes(saved)) {
            changed ||= state.cache.get(saved)?.image != null;
            state.cache.delete(saved);
          }
        }
        if (changed) {
          const images = new Map<string, string>();
          for (const [key, result] of state.cache) if (result.image) images.set(key, result.image);
          setReady({ scope, images });
        }
      };
      const nativePath = detail ? path.slice(detailPrefix.length) : path;
      const tag = state.tags?.get(nativePath);
      const searchHit = state.search?.get(nativePath);
      // A virtual result must never degrade to a lookup by path alone.
      const requestImage = (state.tags && !tag) || (state.search && !searchHit) ? Promise.resolve(null) :
        invoke<unknown>("thumbnail_file", { path: nativePath, detail, tag, search: searchHit });
      void requestImage.then(receive, () => receive(null)).finally(() => {
        state.running.delete(request);
        activeJobs--;
        for (const next of [...waiting]) next();
        drain();
      });
    }
    waiting.add(drain);
  }, []);

  useLayoutEffect(() => () => {
    const state = work.current;
    state.scope = null;
    state.wanted = [];
    state.cache.clear();
    waiting.delete(pump);
  }, [pump]);

  useLayoutEffect(() => {
    const state = work.current;
    if (state.scope !== scope) {
      state.scope = scope;
      state.cache.clear();
      setReady(null);
    }
    state.wanted = scope && !suspended ? queue : [];
    state.tags = tags;
    state.search = search;
    // Keep at most one enlarged image; grid cache remains lightweight.
    for (const key of state.cache.keys()) {
      if (key.startsWith(detailPrefix) && key !== detailKey) state.cache.delete(key);
    }
    setReady(previous => {
      if (!previous || previous.scope !== scope) return previous;
      const stale = [...previous.images.keys()].find(key => key.startsWith(detailPrefix) && key !== detailKey);
      if (!stale) return previous;
      const images = new Map(previous.images);
      images.delete(stale);
      return { scope: previous.scope, images };
    });
    if (!scope || !queue.length || suspended) return;
    // Give a fast scroll time to settle and recheck an unchanged listing
    // periodically in case an external edit preserved its size and timestamp.
    const first = window.setTimeout(pump, 35);
    const refresh = window.setInterval(pump, 5_000);
    document.addEventListener("visibilitychange", pump);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(refresh);
      document.removeEventListener("visibilitychange", pump);
      waiting.delete(pump);
    };
  }, [scope, queue, detailKey, pump, tags, search, suspended]);

  const images = scope && ready?.scope === scope ? ready.images : empty;
  return { thumbnails: images, detailImage: detailKey ? images.get(detailKey) : undefined };
}
