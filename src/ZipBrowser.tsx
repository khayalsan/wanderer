import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Entry } from "./demo";

type Member = { name: string; directory: boolean; size: number; compressedSize: number; method: number };
type Listing = { name: string; members: Member[] };
type Child = { name: string; directory: boolean; size: number | null };

export function ZipBrowser({ item, onClose }: { item: Entry; onClose: () => void }) {
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [parts, setParts] = useState<string[]>([]);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    let current = true;
    void invoke<Listing>("browse_zip", { path: item.path }).then(result => { if (current) setListing(result); })
      .catch(reason => { if (current) setError(String(reason)); });
    panel.current?.querySelector<HTMLButtonElement>("button")?.focus();
    return () => { current = false; };
  }, [item.path]);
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
      if (!previous || directory) found.set(name, { name, directory, size: directory ? null : member.size });
    }
    return [...found.values()].sort((a, b) => Number(b.directory) - Number(a.directory) || a.name.localeCompare(b.name));
  }, [listing, parts]);

  return <div className="zip-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) onClose(); }}>
    <section className="zip-dialog" ref={panel} role="dialog" aria-modal="true" aria-labelledby="zip-title" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); onClose(); }
      if (event.key !== "Tab") return;
      const buttons = Array.from(panel.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === buttons[0]) { event.preventDefault(); buttons[buttons.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === buttons[buttons.length - 1]) { event.preventDefault(); buttons[0]?.focus(); }
    }}>
      <div className="zip-heading"><div><h2 id="zip-title" title={item.name}>{item.name}</h2><p>ZIP contents · read only</p></div><button type="button" onClick={onClose}>Close</button></div>
      <div className="zip-path">{parts.length ? parts.join(" / ") : "Archive root"}</div>
      <div className="zip-list" aria-busy={!listing && !error}>
        {parts.length > 0 && <button type="button" onClick={() => setParts(value => value.slice(0, -1))}>← Parent folder</button>}
        {error ? <p role="alert">{error}</p> : !listing ? <p role="status">Reading ZIP directory…</p> : children.length ? children.map(child => child.directory ?
          <button type="button" key={child.name} title={child.name} onClick={() => setParts(value => [...value, child.name])}>▸ {child.name}</button> :
          <div className="zip-member" key={child.name} title={child.name}><span>{child.name}</span><small>{child.size?.toLocaleString()} B</small></div>) : <p>This archive folder is empty.</p>}
      </div>
      <div className="zip-foot">Browsing names only. Extraction and compression are unavailable.</div>
    </section>
  </div>;
}
