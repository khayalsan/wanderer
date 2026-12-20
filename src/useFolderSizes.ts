import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { scanFolderSize, type FolderMeasure } from "./folderSizeScan";

export type FolderMeasurements = ReadonlyMap<string, FolderMeasure | null>;

type ViewScope = object;
type ManualRequest = { scope: ViewScope; paths: readonly string[]; refresh: boolean };
type Snapshot = { scope: ViewScope; measures: FolderMeasurements; sorted: FolderMeasurements; sortedPaths: readonly string[] | null; summary: string };
const empty: FolderMeasurements = new Map();
const noPaths: readonly string[] = [];

/** Automatic work follows only the visible rows. An explicit request, including
 * selecting Size sort, can measure all matching direct subfolders in this view. */
export function useFolderSizes(scope: ViewScope | null, paths: readonly string[],
  visiblePaths: readonly string[], automatic: boolean) {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [manualRequest, setManualRequest] = useState<ManualRequest | null>(null);
  const [paused, setPaused] = useState<ViewScope | null>(null);
  const [foreground, setForeground] = useState(() => !document.hidden);
  const cache = useRef<{ scope: ViewScope | null; measures: Map<string, FolderMeasure | null> }>({ scope: null, measures: new Map() });
  useLayoutEffect(() => {
    if (cache.current.scope !== scope) cache.current = { scope, measures: new Map() };
  }, [scope]);
  useEffect(() => {
    const visibility = () => setForeground(!document.hidden);
    document.addEventListener("visibilitychange", visibility);
    return () => document.removeEventListener("visibilitychange", visibility);
  }, []);

  const manual = manualRequest && manualRequest.scope === scope && manualRequest.paths === paths ? manualRequest : null;
  const wanted = manual ? paths : automatic && foreground && paused !== scope ? visiblePaths : noPaths;
  useLayoutEffect(() => {
    if (!scope || !wanted.length) return;
    const controller = new AbortController();
    const { signal } = controller;
    const state = cache.current;
    let timer: number | undefined;
    let publishTimer: number | undefined;
    let intermediateSummary = "";
    const current = () => !signal.aborted && cache.current === state;
    function publish(summary: string, finishedExplicitly = false) {
      if (!current() || !scope) return;
      const measurements = new Map(state.measures);
      const sorted = finishedExplicitly
        ? new Map(wanted.map(path => [path, measurements.get(path) ?? null]))
        : null;
      setSnapshot(old => ({
        scope,
        measures: measurements,
        sorted: sorted ?? (old?.scope === scope ? old.sorted : empty),
        sortedPaths: sorted ? wanted : old?.scope === scope ? old.sortedPaths : null,
        summary,
      }));
    }
    const schedule = () => {
      if (publishTimer !== undefined) return;
      publishTimer = window.setTimeout(() => {
        publishTimer = undefined;
        publish(intermediateSummary);
      }, 140);
    };
    const calculate = async () => {
      if (!current()) return;
      if (manual?.refresh) for (const path of wanted) state.measures.delete(path);
      if (manual) {
        intermediateSummary = "Calculating folder sizes";
        schedule();
      }
      let changed = Boolean(manual?.refresh);
      for (const path of wanted) {
        if (!current()) return;
        if (state.measures.has(path)) continue;
        let value: FolderMeasure | null;
        try { value = await scanFolderSize(path, signal); } catch { value = null; }
        if (!current()) return;
        state.measures.set(path, value);
        changed = true;
        schedule();
      }
      if (publishTimer !== undefined) { window.clearTimeout(publishTimer); publishTimer = undefined; }
      if (!current()) return;
      if (manual) {
        const measured = wanted.map(path => state.measures.get(path));
        const partial = measured.filter(value => value && !value.complete).length;
        const unavailable = measured.filter(value => !value).length;
        const summary = [`${wanted.length - unavailable} of ${wanted.length} folder sizes`,
          partial ? `${partial} partial` : "", unavailable ? `${unavailable} unavailable` : ""].filter(Boolean).join(" · ");
        publish(summary, true);
        setManualRequest(request => request === manual ? null : request);
      } else if (changed) publish("");
    };
    timer = window.setTimeout(() => { void calculate(); }, manual ? 0 : 350);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
      window.clearTimeout(publishTimer);
    };
  }, [scope, wanted, manual]);

  const calculate = useCallback((refresh = true) => {
    if (!scope || !paths.length) return;
    setPaused(null);
    setManualRequest(request => !refresh && request?.scope === scope && request.paths === paths
      ? request : { scope, paths, refresh });
  }, [scope, paths]);
  const stop = useCallback(() => {
    setPaused(scope);
    setManualRequest(null);
    if (scope) setSnapshot(old => ({
      scope,
      measures: new Map(cache.current.scope === scope ? cache.current.measures : empty),
      sorted: old?.scope === scope ? old.sorted : empty,
      sortedPaths: old?.scope === scope ? old.sortedPaths : null,
      summary: "Folder size scan stopped",
    }));
  }, [scope]);

  return {
    measures: snapshot?.scope === scope ? snapshot?.measures ?? empty : empty,
    sorted: snapshot && snapshot.scope === scope && snapshot.sortedPaths === paths ? snapshot.sorted : empty,
    summary: snapshot?.scope === scope ? snapshot?.summary ?? "" : "",
    scanning: Boolean(manual),
    calculate, stop,
  };
}
