import { PopupBackdrop } from "./PopupBackdrop";
import { displayPath } from "./displayPath";
import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Entry, Folder, Place } from "./demo";

type Member = { name: string; directory: boolean; size: number; compressedSize: number; method: number };
type Listing = { name: string; members: Member[]; revision: string | null };
type Child = { name: string; directory: boolean; size: number | null; fullName: string };

export function ZipBrowser({ item, startWithExtractAll = false, onClose }: { item: Entry; startWithExtractAll?: boolean; onClose: () => void }) {
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [parts, setParts] = useState<string[]>([]);
  const [extract, setExtract] = useState<Child | null>(null);
  const [extractAll, setExtractAll] = useState(false);
  const [outputName, setOutputName] = useState("");
  const [extractError, setExtractError] = useState<string | null>(null);
  const [extractResult, setExtractResult] = useState<string | null>(null);
  const [extracting, setExtracting] = useState(false);
  const [refreshIndex, setRefreshIndex] = useState(0);
  const [canExtract, setCanExtract] = useState(false);
  const [canExtractAll, setCanExtractAll] = useState(false);
  const [destination, setDestination] = useState<Pick<Folder, "name" | "path"> | null>(null);
  const [destinationBrowse, setDestinationBrowse] = useState<string | null>(null);
  const [destinationFolder, setDestinationFolder] = useState<Folder | null>(null);
  const [destinationError, setDestinationError] = useState<string | null>(null);
  const [destinationLoading, setDestinationLoading] = useState(false);
  const chooseFolderButton = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLElement>(null);
  const archiveFolder = item.path.endsWith(item.name) ? item.path.slice(0, item.path.length - item.name.length) : "";
  const browseDestination = (path: string) => {
    setDestinationFolder(null);
    setDestinationError(null);
    setDestinationLoading(true);
    setDestinationBrowse(path);
  };
  const closeDestination = () => {
    setDestinationBrowse(null);
    setDestinationFolder(null);
    setDestinationError(null);
    setDestinationLoading(false);
    requestAnimationFrame(() => chooseFolderButton.current?.focus());
  };
  useEffect(() => {
    if (destinationBrowse === null) return;
    let current = true;
    const browse = async () => {
      const path = destinationBrowse || (await invoke<Place[]>("list_places")).find(place => place.name === "Home")?.path;
      if (!path) throw new Error("Home folder is unavailable");
      return invoke<Folder>("list_folder", { path });
    };
    void browse().then(folder => { if (current) setDestinationFolder(folder); })
      .catch(reason => { if (current) setDestinationError(String(reason)); })
      .finally(() => { if (current) setDestinationLoading(false); });
    return () => { current = false; };
  }, [destinationBrowse]);
  useEffect(() => {
    let current = true;
    setListing(null); setError(null); setExtract(null); setExtractAll(false); setExtractError(null); setExtractResult(null); setParts([]);
    setDestination(null); setDestinationBrowse(null); setDestinationFolder(null); setDestinationError(null); setDestinationLoading(false);
    void invoke<Listing>("browse_zip", { path: item.path }).then(result => { if (current) setListing(result); })
      .catch(reason => { if (current) setError(String(reason)); });
    panel.current?.querySelector<HTMLButtonElement>("button")?.focus();
    return () => { current = false; };
  }, [item.path, refreshIndex]);
  useEffect(() => {
    let current = true;
    void invoke<boolean>("zip_extract_available").then(value => { if (current) setCanExtract(value); }).catch(() => { if (current) setCanExtract(false); });
    void invoke<boolean>("zip_extract_all_available").then(value => { if (current) setCanExtractAll(value); }).catch(() => { if (current) setCanExtractAll(false); });
    return () => { current = false; };
  }, []);
  const children = useMemo(() => {
    const prefix = parts.length ? `${parts.join("/")}/` : "";
    const found = new Map<string, Child>();
    for (const member of listing?.members || []) {
      if (!member.name.startsWith(prefix)) continue;
      const rest = member.name.slice(prefix.length);
      if (!rest) continue;
      const slash = rest.indexOf("/");
      const name = slash < 0 ? rest : rest.slice(0, slash);
      const directory = slash >= 0 || member.directory;
      const previous = found.get(name);
      if (!previous || directory) found.set(name, { name, directory, size: directory ? null : member.size, fullName: `${prefix}${name}` });
    }
    return [...found.values()].sort((a, b) => Number(b.directory) - Number(a.directory) || a.name.localeCompare(b.name));
  }, [listing, parts]);
  const extractionReady = canExtract && (!navigator.platform.toLowerCase().includes("win") || Boolean(listing?.revision));
  const extractAllReady = canExtractAll && extractionReady && Boolean(listing?.revision && listing.members.length);
  const defaultFolderName = item.name.replace(/\.zip$/i, "") || "Extracted files";
  const openExtractAll = () => {
    setExtract(null); setExtractAll(true); setOutputName(defaultFolderName);
    setExtractError(null); setExtractResult(null); setDestination(null); setDestinationBrowse(null);
    setDestinationFolder(null); setDestinationError(null); setDestinationLoading(false);
  };
  useEffect(() => {
    if (startWithExtractAll && extractAllReady) {
      setExtract(null); setExtractAll(true); setOutputName(defaultFolderName);
    }
  }, [startWithExtractAll, extractAllReady, listing, defaultFolderName]);
  const cancelExtract = () => {
    if (startWithExtractAll && extractAll) { onClose(); return; }
    setExtract(null); setExtractAll(false); setDestinationBrowse(null); setExtractError(null);
  };

  return <PopupBackdrop className="zip-backdrop" panel={panel} dismiss={() => { if (!extracting) onClose(); }}>
    <section className="zip-dialog" ref={panel} role="dialog" aria-modal="true" aria-labelledby="zip-title" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (destinationBrowse !== null) closeDestination(); else if ((extract || extractAll) && !extracting) cancelExtract(); else if (!extracting) onClose(); }
      if (event.key !== "Tab") return;
      const controls = Array.from(panel.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === controls[0]) { event.preventDefault(); controls[controls.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === controls[controls.length - 1]) { event.preventDefault(); controls[0]?.focus(); }
    }}>
      <div className="zip-heading"><div><h2 id="zip-title" title={item.name}>{item.name}</h2></div><div className="zip-heading-actions">{extractAllReady && !extractAll ? <button type="button" disabled={extracting} onClick={openExtractAll}>Extract All…</button> : null}<button type="button" disabled={extracting} onClick={onClose}>Close</button></div></div>
      <div className="zip-path">{parts.length ? parts.join(" / ") : "Archive root"}</div>
      <div className="zip-list" aria-busy={!listing && !error}>
        {parts.length > 0 && <button type="button" onClick={() => setParts(value => value.slice(0, -1))}>← Parent folder</button>}
        {error ? <p role="alert">{error}</p> : !listing ? <p role="status">Reading ZIP directory…</p> : children.length ? children.map(child => child.directory ?
          <button type="button" key={child.name} title={child.name} onClick={() => setParts(value => [...value, child.name])}>▸ {child.name}</button> :
          <div className="zip-member" key={child.name} title={child.name}><span>{child.name}</span><small>{child.size?.toLocaleString()} B</small>{extractionReady && <button type="button" disabled={extracting} aria-label={`Extract ${child.name} as a new file`} onClick={() => { setExtractAll(false); setExtract(child); setOutputName(child.name); setExtractError(null); setExtractResult(null); setDestination(null); setDestinationBrowse(null); setDestinationFolder(null); setDestinationError(null); setDestinationLoading(false); }}>Extract As…</button>}</div>) : <p>This archive folder is empty.</p>}
      </div>
      {(extract || extractAll) && <form className="zip-extract" onSubmit={event => {
        event.preventDefault();
        if (extracting || destinationBrowse !== null) return;
        setExtracting(true); setExtractError(null); setExtractResult(null);
        const target = { path: item.path, expectedRevision: listing?.revision ?? null, destinationFolder: destination?.path ?? null };
        const write = extractAll
          ? invoke<string>("extract_zip_all", { ...target, outputFolderName: outputName })
          : invoke<string>("extract_zip_member", { ...target, memberName: extract?.fullName, outputName });
        void write.then(path => { setExtractResult(`Created ${displayPath(path)}`); setExtract(null); setExtractAll(false); })
          .catch(reason => setExtractError(String(reason)))
          .finally(() => setExtracting(false));
      }}><label>{extractAll ? "New folder name" : "New file name"}<input autoFocus value={outputName} maxLength={200} onChange={event => setOutputName(event.target.value)} disabled={extracting} /></label>
      <div className="destination-picker" role="group" aria-label="Extraction destination">
        <div className="destination-heading">
          <span>{destination ? destination.name : "Same folder as ZIP"}</span>
          {destination && <button type="button" disabled={extracting} onClick={() => { setDestination(null); closeDestination(); }}>Use ZIP folder</button>}
          <button type="button" ref={chooseFolderButton} disabled={extracting || destinationBrowse !== null} onClick={() => browseDestination(destination?.path || archiveFolder)}>Choose folder…</button>
        </div>
        {destination && <div className="destination-path" title={displayPath(destination.path)}>{displayPath(destination.path)}</div>}
        {destinationBrowse !== null && <>
          <div className="destination-heading">
            <span>Choose a destination</span>
            <button type="button" onClick={closeDestination}>Back</button>
          </div>
          {destinationLoading ? <p role="status">Opening folder…</p> : destinationError ? <p role="alert">{destinationError}</p> : destinationFolder && <>
            <div className="destination-path" title={displayPath(destinationFolder.path)}>{displayPath(destinationFolder.path)}</div>
            <div className="destination-list">
              {destinationFolder.parent && <button className="destination-row" type="button" onClick={() => browseDestination(destinationFolder.parent!)}>Parent folder</button>}
              {destinationFolder.entries.filter(entry => entry.kind === "folder").map(entry =>
                <button className="destination-row" type="button" key={entry.path} onClick={() => browseDestination(entry.path)}>{entry.name}</button>)}
            </div>
            <div className="destination-heading"><button type="button" onClick={() => { setDestination({ path: destinationFolder.path, name: destinationFolder.name }); closeDestination(); }}>Use this folder</button></div>
          </>}
        </>}
      </div>
      <button type="button" disabled={extracting} onClick={cancelExtract}>Cancel</button><button type="submit" disabled={extracting || destinationBrowse !== null || !outputName.trim()}>{extractAll ? "Extract All" : "Extract"}</button>{extractError && <p role="alert">{extractError} {extractError.includes("Archive changed") && <button type="button" onClick={() => setRefreshIndex(index => index + 1)}>Reopen ZIP</button>}</p>}</form>}
      {extractResult && <p className="zip-result" role="status">{extractResult}</p>}
      {canExtract && listing && !extractionReady && <div className="zip-foot">This ZIP exceeds the 64 MiB extraction limit.</div>}
      {canExtractAll && extractionReady && listing && !listing.revision && <div className="zip-foot">Extract All is limited to ZIPs up to 64 MiB. You can still extract individual files.</div>}
    </section>
  </PopupBackdrop>;
}
