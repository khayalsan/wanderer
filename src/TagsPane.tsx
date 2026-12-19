import { useBackdropDismiss } from "./PopupBackdrop";
import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import { maxTags, validTagName, type Tag, type TagIdentity } from "./tagModel";
import "./TagsPane.css";

/** IDs are issued by the tag repository; a display path is never an argument to open. */
export type TagResult = {
  referenceId: string;
  identity: TagIdentity;
  name: string;
  location?: string;
  kind: "file" | "folder";
  available: boolean;
};

export type TagResults =
  | { tagId: string; status: "loading" | "error" }
  | { tagId: string; status: "ready"; items: readonly TagResult[] };

export function RevealInFolderButton({ name, disabled, onClick }: { name: string; disabled: boolean; onClick: () => void }) {
  return <button type="button" className="tag-tool tag-reveal" aria-label={`Show ${name} in folder`} title="Show in folder"
    disabled={disabled} onClick={onClick}>
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M5 12h14m-6-6 6 6-6 6"/>
    </svg>
  </button>;
}

type TagsPaneProps = {
  tags: readonly Tag[];
  activeTagId: string | null;
  onSelectTag: (tagId: string) => void;
  onCreateTag: (name: string) => Promise<void>;
};

type TagFolderActions = {
  onOpenReference: (tagId: string, referenceId: string) => Promise<void>;
  onFindMoved?: (tagId: string, referenceId: string) => Promise<void>;
  onRemoveReference: (tagId: string, referenceId: string) => Promise<void>;
  onDeleteTag: (tagId: string) => Promise<void>;
};

export function TagsPane({ tags, activeTagId, onSelectTag, onCreateTag }: TagsPaneProps) {
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const heading = useId();
  const entry = useRef<HTMLInputElement>(null);

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving || tags.length >= maxTags) return;
    const clean = validTagName(name);
    if (!clean) { setError("Enter a tag name."); return; }
    if (tags.some(tag => tag.name.toLocaleLowerCase() === clean.toLocaleLowerCase())) {
      setError("A tag with that name already exists."); return;
    }
    setSaving(true);
    setError("");
    try {
      await onCreateTag(clean);
      setName("");
      entry.current?.focus();
    } catch {
      setError("Could not create the tag.");
    } finally {
      setSaving(false);
    }
  }

  return <section className="tags-pane" aria-labelledby={heading}>
    <div className="tags-header">
      <h2 id={heading}>Tags</h2>
      <button type="button" className="tag-tool" aria-label={creating ? "Cancel new tag" : "New tag"}
        aria-expanded={creating} disabled={saving || (!creating && tags.length >= maxTags)}
        onClick={() => { setCreating(!creating); setError(""); }}>
        <svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.25" aria-hidden="true">
          <path d={creating ? "m4 4 8 8m0-8-8 8" : "M8 3v10M3 8h10"} strokeLinecap="round"/>
        </svg>
      </button>
    </div>
    {creating && <form className="tag-form" onSubmit={event => void create(event)}>
      <input ref={entry} aria-label="Tag name" placeholder="Tag name" maxLength={32} autoFocus readOnly={saving}
        value={name} onChange={event => { setName(event.currentTarget.value); setError(""); }}/>
      <button type="submit" className="tag-tool" disabled={saving || tags.length >= maxTags || !name.trim()}>Add</button>
      {tags.length >= maxTags && <p className="tag-status" role="status">Tag limit reached</p>}
      {error && <p className="tag-status" role="alert">{error}</p>}
    </form>}
    {tags.length ? <nav aria-label="Tag folders">
      <ul className="tag-list">{tags.map(tag => <li key={tag.id}>
        <button type="button" className="tag-row" aria-current={tag.id === activeTagId ? "true" : undefined}
          onClick={() => onSelectTag(tag.id)}>
          <TagGlyph kind="tag"/><span className="tag-name">{tag.name}</span>
        </button>
      </li>)}</ul>
    </nav> : !creating && <p className="tag-status">No tags yet</p>}
  </section>;
}

export const tagPhoto = (item: TagResult | null | undefined) => Boolean(item?.available && item.kind === "file" && /\.(?:png|jpe?g)$/i.test(item.name));

const emptyResults: readonly TagResult[] = [];
export function TagFolder({ tag, results, panelId, tabLabel, selectedId, photos, onSelect, onVisible, onOpenReference, onFindMoved, onRemoveReference, onDeleteTag }: TagFolderActions & {
  tag: Tag;
  results: TagResults | null;
  panelId: string;
  tabLabel: string;
  selectedId: string | null;
  photos: ReadonlyMap<string, string>;
  onSelect: (id: string) => void;
  onVisible: (tagId: string, ids: string[]) => void;
}) {
  const heading = useId();
  const [limit, setLimit] = useState(100);
  const [deletePending, setDeletePending] = useState(false);
  const [opening, setOpening] = useState<string | null>(null);
  const [error, setError] = useState("");
  const section = useRef<HTMLElement>(null);
  const canvas = useRef<HTMLDivElement>(null);
  const pendingFocus = useRef<{ id: string; opener: HTMLElement } | null>(null);
  const [context, setContext] = useState<{ item: TagResult; x: number; y: number; opener: HTMLElement } | null>(null);
  const menu = useRef<HTMLDivElement>(null);
  const items = results?.status === "ready" ? results.items : emptyResults;
  const contextItem = context && items.find(item => item === context.item);
  const menuHost = contextItem && section.current?.closest(".app-shell");

  function openContext(item: TagResult, x: number, y: number, opener: HTMLElement) {
    if (opening) return;
    if (item.available) onSelect(item.referenceId);
    setContext({ item, x, y, opener });
  }

  function closeContext(restoreFocus = true) {
    setContext(null);
    if (restoreFocus) (context?.opener.isConnected ? context.opener : section.current)?.focus({ preventScroll: true });
  }

  useLayoutEffect(() => {
    const node = menu.current;
    if (!context || !contextItem || !node) return;
    const position = () => {
      node.style.left = `${Math.max(8, Math.min(context.x, window.innerWidth - node.offsetWidth - 8))}px`;
      node.style.top = `${Math.max(8, Math.min(context.y, window.innerHeight - node.offsetHeight - 8))}px`;
    };
    position();
    node.querySelector<HTMLElement>('[role="menuitem"]')?.focus({ preventScroll: true });
    const outside = (event: PointerEvent) => {
      if (!(event.target instanceof Node && node.contains(event.target))) setContext(null);
    };
    const scrolled = (event: Event) => {
      if (!(event.target instanceof Node && node.contains(event.target))) {
        setContext(null);
        if (node.contains(document.activeElement)) (context.opener.isConnected ? context.opener : section.current)?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("pointerdown", outside);
    window.addEventListener("scroll", scrolled, true);
    window.addEventListener("resize", position);
    return () => {
      document.removeEventListener("pointerdown", outside);
      window.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("resize", position);
    };
  }, [context, contextItem]);
  useLayoutEffect(() => {
    if (!context || contextItem) return;
    setContext(null);
    if (document.activeElement === document.body) (context.opener.isConnected ? context.opener : section.current)?.focus({ preventScroll: true });
  }, [context, contextItem]);
  useEffect(() => {
    const root = canvas.current;
    if (!root) return;
    const visible = new Set<string>();
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const id = (entry.target as HTMLElement).dataset.tagPhoto;
        if (!id) continue;
        if (entry.isIntersecting) visible.add(id); else visible.delete(id);
      }
      onVisible(tag.id, [...visible].slice(0, 48));
    }, { root, rootMargin: "100px 0px" });
    root.querySelectorAll("[data-tag-photo]").forEach(row => observer.observe(row));
    return () => observer.disconnect();
  }, [items, limit, tag.id, onVisible]);
  useEffect(() => {
    const pending = pendingFocus.current;
    if (!pending || !items.some(item => item.referenceId === pending.id && item.available)) return;
    pendingFocus.current = null;
    if (document.activeElement !== pending.opener && document.activeElement !== document.body) return;
    const target = Array.from(section.current?.querySelectorAll<HTMLButtonElement>("button[data-tag-reference]") ?? [])
      .find(button => button.dataset.tagReference === pending.id);
    target?.focus({ preventScroll: true });
  }, [items]);
  useLayoutEffect(() => { section.current?.focus({ preventScroll: true }); }, []);
  const summary = !results || results.status === "loading" ? "Checking items…" :
    results.status === "error" ? "Could not load tagged items" :
    items.length ? `${items.length} ${items.length === 1 ? "item" : "items"}` : "No tagged items";
  async function open(item: TagResult) {
    if (opening || !item.available) return;
    setOpening(item.referenceId);
    setError("");
    try {
      await onOpenReference(tag.id, item.referenceId);
    } catch {
      setError("Could not open the tagged item. It may have moved or become unavailable.");
    } finally {
      setOpening(null);
    }
  }

  async function findMoved(item: TagResult, opener: HTMLElement) {
    if (opening || item.available || !onFindMoved) return;
    setOpening(item.referenceId);
    setError("");
    pendingFocus.current = { id: item.referenceId, opener };
    try { await onFindMoved(tag.id, item.referenceId); }
    catch (cause) { pendingFocus.current = null; setError(String(cause)); }
    finally { setOpening(null); }
  }

  return <section ref={section} className="tag-folder" id={panelId} role="tabpanel" aria-labelledby={tabLabel}
    tabIndex={-1} aria-busy={!results || results.status === "loading"} onContextMenu={event => event.preventDefault()} onKeyDown={event => {
      if ((event.shiftKey && event.key === "F10") || event.key === "ContextMenu") {
        const opener = event.target instanceof HTMLElement ? event.target : null;
        const row = opener?.closest<HTMLElement>("[data-tag-row]");
        const item = items.find(item => item.referenceId === row?.dataset.tagRow);
        if (item && opener) {
          event.preventDefault();
          event.stopPropagation();
          const rect = opener.getBoundingClientRect();
          openContext(item, rect.left + 8, rect.bottom, opener);
        }
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
      if (event.target !== event.currentTarget && !(event.target instanceof HTMLButtonElement && event.target.hasAttribute("data-tag-reference"))) return;
      const rows = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button[data-tag-reference]"));
      if (!rows.length) return;
      const current = rows.findIndex(row => row === event.target);
      const index = event.key === "Home" ? 0 : event.key === "End" ? rows.length - 1 :
        current < 0 ? (event.key === "ArrowUp" ? rows.length - 1 : 0) :
        Math.max(0, Math.min(rows.length - 1, current + (event.key === "ArrowUp" ? -1 : 1)));
      event.preventDefault();
      const row = rows[index];
      row?.focus();
      if (row?.dataset.tagReference) onSelect(row.dataset.tagReference);
    }}>
    <div className="content-header tag-folder-header"><h1 id={heading} className="sr-only">{tag.name}</h1>
      <button type="button" className="tag-tool" aria-expanded={deletePending} onClick={() => setDeletePending(value => !value)}>Delete tag</button></div>
    <div ref={canvas} className="file-canvas tag-folder-canvas" aria-labelledby={heading}>
    {deletePending && <div className="tag-actions">
      <button type="button" className="tag-tool" onClick={() => setDeletePending(false)}>Cancel</button>
      <button type="button" className="tag-tool" onClick={() => void onDeleteTag(tag.id).catch(() => setError("Could not delete the tag."))}>Delete</button>
    </div>}
    {error && <p className="tag-status" role="alert">{error}</p>}
    {!error && !items.length && <div className="state-view">
      {results?.status === "ready" ? <><div className="state-icon"><TagGlyph kind="tag"/></div><h2>No tagged items</h2></> :
        results?.status === "error" ? <h2>Could not load tagged items</h2> : <div className="loading-mark" aria-hidden="true"/>}
    </div>}
    {items.length > 0 && <div className="tag-folder-columns" aria-hidden="true"><span>Name</span><span>Location</span></div>}
    {items.length > 0 && <ul className="tag-list">{items.slice(0, limit).map(item => <li key={item.referenceId} className="tag-result-row"
      data-tag-row={item.referenceId} data-tag-photo={tagPhoto(item) ? item.referenceId : undefined}
      onContextMenu={event => {
        event.preventDefault();
        const row = event.currentTarget;
        const opener = row.querySelector<HTMLElement>("button[data-tag-reference]") ?? row.querySelector("button") ?? section.current;
        if (opener) openContext(item, event.clientX, event.clientY, opener);
      }}>
      {item.available ? <button type="button" className="tag-row" data-tag-reference={item.referenceId}
        aria-pressed={selectedId === item.referenceId} onClick={() => onSelect(item.referenceId)}>
        <TagRowVisual item={item} image={photos.get(item.identity.path)}/><TagItemLabel item={item}/>
      </button> : <div className="tag-row tag-unavailable">
        <TagRowVisual item={item}/><TagItemLabel item={item}/>
      </div>}
      {item.available && selectedId === item.referenceId && <RevealInFolderButton name={item.name}
        disabled={opening !== null} onClick={() => void open(item)}/>}
      {!item.available && onFindMoved && <button type="button" className="tag-tool" title="Look up by file ID on the same drive"
        aria-label={`Find moved ${item.name}`} disabled={opening !== null}
        onClick={event => void findMoved(item, event.currentTarget)}>Find</button>}
      <button type="button" className="tag-tool" title="Remove tag from this item" aria-label={"Remove " + tag.name + " from " + item.name}
        onClick={() => void onRemoveReference(tag.id, item.referenceId).catch(() => setError("Could not remove the tag from this item."))}>×</button>
    </li>)}</ul>}
    {items.length > limit && <button type="button" className="tag-tool" onClick={() => setLimit(limit + 100)}>Show more</button>}
    </div>
    {context && contextItem && menuHost && createPortal(
      <div className="file-context-menu" ref={menu} role="menu" aria-label={`Actions for ${contextItem.name}`} onKeyDown={event => {
        event.stopPropagation();
        if (event.key === "Escape" || event.key === "Tab") {
          event.preventDefault();
          closeContext();
          return;
        }
        if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
        event.preventDefault();
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]'));
        const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 :
          (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
        buttons[next]?.focus();
      }}>
        <div className="file-context-label" title={contextItem.name}>{contextItem.name}</div>
        {contextItem.available ?
          <button type="button" role="menuitem" tabIndex={-1} onClick={() => { closeContext(); void open(contextItem); }}>Show in folder</button> :
          onFindMoved && <button type="button" role="menuitem" tabIndex={-1} onClick={() => { closeContext(); void findMoved(contextItem, context.opener); }}>Find moved item</button>}
        {(contextItem.available || onFindMoved) && <div className="file-context-rule" role="separator"/>}
        <button type="button" role="menuitem" tabIndex={-1} onClick={() => {
          closeContext();
          void onRemoveReference(tag.id, contextItem.referenceId).catch(() => setError("Could not remove the tag from this item."));
        }}>Remove tag from item</button>
      </div>, menuHost)}
    <div className="statusbar"><span role="status">{items.length || !results || results.status === "loading" ? summary : ""}</span></div>
  </section>;
}

function TagRowVisual({ item, image }: { item: TagResult; image?: string }) {
  const [failed, setFailed] = useState<string | null>(null);
  return <span className="tag-row-visual">{image && image !== failed
    ? <img className="file-thumbnail" src={image} alt="" draggable={false} onError={() => setFailed(image)}/>
    : <TagGlyph kind={item.kind}/>}</span>;
}

function TagItemLabel({ item }: { item: TagResult }) {
  return <span className="tag-item-label">
    <span className="tag-name">{item.name}</span>
    {item.location && <span className="tag-location" title={item.location}>{item.location}</span>}
    {!item.available && <span className="tag-location">Unavailable</span>}
  </span>;
}

type SelectionTags = { sessionKey: string; total: number; counts: ReadonlyMap<string, number> };
type BadgeProps = { tags: readonly Tag[]; target: SelectionTags | null };

export function TagBadges({ tags, target, onEdit }: BadgeProps & { onEdit: (origin: HTMLButtonElement) => void }) {
  const applied = target ? tags.filter(tag => target.counts.has(tag.id)) : [];
  return <div className="tag-badges" aria-label="Tags">
    {applied.map(tag => {
      const count = target?.counts.get(tag.id) ?? 0;
      return <span key={tag.id} className="tag-badge" title={tag.name}>
        {tag.name}{target && count < target.total && <small aria-label={count + " of " + target.total + " selected"}>{count}/{target.total}</small>}
      </span>;
    })}
    <button type="button" className="tag-badge tag-badge-edit" onClick={event => onEdit(event.currentTarget)}
      aria-label={applied.length ? "Edit tags" : "Add tags"} title={applied.length ? "Edit tags" : "Add tags"}>
      <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true"><path d="M8 3v10M3 8h10"/></svg>
    </button>
  </div>;
}

type TagEditorProps = BadgeProps & {
  selectionLabel: string;
  selectionError: string;
  onSetTag: (sessionKey: string, tagId: string, assigned: boolean) => Promise<void>;
  onCreateTag: (sessionKey: string, name: string) => Promise<void>;
  onClose: () => void;
};

export function TagEditor({ tags, target, selectionLabel, selectionError, onSetTag, onCreateTag, onClose }: TagEditorProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();
  const subtitle = useId();
  const busy = useRef(false);
  const [pending, setPending] = useState(false);
  const [name, setName] = useState("");
  const [error, setError] = useState("");
  useLayoutEffect(() => {
    const panel = dialog.current;
    panel?.showModal();
    return () => { panel?.close(); };
  }, []);
  async function change(action: () => Promise<void>) {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    setError("");
    try { await action(); }
    catch (reason) { setError(reason instanceof Error ? reason.message : "Could not update tags."); }
    finally { busy.current = false; setPending(false); }
  }
  const clean = validTagName(name);
  const close = () => { if (!busy.current) onClose(); };
  const backdrop = useBackdropDismiss(dialog, close);
  return <dialog {...backdrop} className="tag-editor" ref={dialog} aria-labelledby={heading} aria-describedby={subtitle}
    onCancel={event => { event.preventDefault(); close(); }}>
    <header className="tag-editor-header">
      <div><h2 id={heading}>Tags</h2><p id={subtitle} title={selectionLabel}>{selectionLabel}</p></div>
      <button type="button" className="tag-tool" aria-label="Close tags" disabled={pending} onClick={close}>×</button>
    </header>
    {!target && <p className="tag-status" role={selectionError ? "alert" : "status"}>{selectionError || "Checking selection…"}</p>}
    {target && tags.length > 0 && <div className="tag-badges" aria-label="Available tags">
      {tags.map(tag => {
        const count = target.counts.get(tag.id) ?? 0;
        const all = count === target.total;
        const mixed = !all && count > 0;
        return <button type="button" key={tag.id} className="tag-badge" role="checkbox"
          aria-checked={mixed ? "mixed" : all} aria-disabled={pending}
          onClick={() => void change(() => onSetTag(target.sessionKey, tag.id, !all))}>
          {all && <TagGlyph kind="check"/>}{tag.name}{mixed && <small>{count}/{target.total}</small>}
        </button>;
      })}
    </div>}
    {target && <form className="tag-form" onSubmit={event => {
      event.preventDefault();
      if (!clean || tags.length >= maxTags) return;
      void change(async () => { await onCreateTag(target.sessionKey, clean); setName(""); });
    }}>
      <input aria-label="New tag name" placeholder="New tag" maxLength={32} value={name} readOnly={pending || tags.length >= maxTags}
        onChange={event => setName(event.currentTarget.value)}/>
      <button type="submit" className="tag-tool" disabled={pending || !clean || tags.length >= maxTags}>Create &amp; apply</button>
      {tags.length >= maxTags && <p className="tag-status">Tag limit reached</p>}
    </form>}
    {error && <p className="tag-status" role="alert">{error}</p>}
  </dialog>;
}

function TagGlyph({ kind }: { kind: "file" | "folder" | "tag" | "check" }) {
  return <svg className="tag-glyph" viewBox="0 0 18 18" width="16" height="16" fill="none" stroke="currentColor"
    strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={kind === "folder" ? "M2.5 5a1.5 1.5 0 0 1 1.5-1.5h3l1.5 1.7H14a1.5 1.5 0 0 1 1.5 1.5v6.8A1.5 1.5 0 0 1 14 15H4a1.5 1.5 0 0 1-1.5-1.5z" :
      kind === "file" ? "M5 2.5h5l3 3v10H5z M10 2.5v3h3" :
      kind === "check" ? "m4 9 3 3 7-7" : "M3 3h6l6.3 6.3a1 1 0 0 1 0 1.4l-4.6 4.6a1 1 0 0 1-1.4 0L3 9z M6.2 6.2h.2"}/>
  </svg>;
}
