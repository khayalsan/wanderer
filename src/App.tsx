import { ShortcutLogoStatus, useShortcutLogoColor } from "./ShortcutLogoSetting";
import { ShortcutSettings } from "./ShortcutSettings";
import { effectiveShortcuts, readShortcuts, saveShortcuts, shortcutActionFor, shortcutLabel,
  type ShortcutId, type ShortcutOverrides } from "./shortcuts";
import { PopupBackdrop } from "./PopupBackdrop";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { DrivePlaces } from "./DrivePlaces";
import { SidebarOrder } from "./SidebarOrder";
import { SidebarFolderMenu, sidebarFolderActions, sidebarFolderMenuTrigger, sidebarFolderTargetStillPresent,
  type SidebarFolderAction, type SidebarFolderRequest } from "./SidebarFolderMenu";
import { prepareRemovalReflow, startPointerReorder, type PointerReorderMotion } from "./pointerReorderMotion";
import { orderPlaces, readPlacesOrder, reorderSidebarItems, savePlacesOrder, type SidebarOrderTarget } from "./sidebarOrderModel";
import { demoFolder, demoPlaces, demoStart, type Entry, type Folder, type Place } from "./demo";
import { defaultCustomColors, readAppearance, saveAppearance, type Theme } from "./appearance";
import { customPalette } from "./customPalette";
import { CustomThemeSettings } from "./CustomThemeSettings";
import { demoPreview, isPdfPreview, previewNeighbors, type PreviewResult } from "./preview";
import { animatePreviewEntrance, capturePreviewOrigin } from "./previewEntrance";
import { createWorkspace, restoreWorkspace, addTab, appendFolderTabs, activateTab, closeTab, reorderTab, beginRead, finishRead, type Workspace, type TabId } from "./tabNavigation";
import { maxSessionTabs, nearestSurvivingIndex, readSession, saveSession } from "./sessionRestore";
import { defaultSort, nextSort, sortEntries, type SortKey, type SortOrder } from "./sortEntries";
import { TreeView } from "./TreeView";
import { listedFolderLocation, maxPins, readPinPaths, resolveDemoInput, savePinPaths, unavailablePinLabel, type FolderLocation, type Pin } from "./pathPlaces";
import { ZipBrowser } from "./ZipBrowser";
import { ZipCreateDialog } from "./ZipCreateDialog";
import { TextEditor, type KeptEditorDraft } from "./TextEditor";
import { WindowChrome } from "./WindowChrome";
import { BrandIcon, logoColors, readLogoColor, saveLogoColor, useNativeLogoColor } from "./BrandIcon";
import { readWindowsTerminalShell, saveWindowsTerminalShell, TerminalDock } from "./TerminalPanel";
import { ExternalDropDialog } from "./ExternalDropDialog";
import type { PaneTransferMode, TransferPane } from "./PaneTransferControls";
import type { PaneOffer } from "./ExternalDropDialog";
import { SideFolderPane } from "./SideFolderPane";
import { fileGridColumnCount, useFolderPaneZoom } from "./useFolderPaneZoom";
import { FolderComparison } from "./FolderComparison";
import { FolderSize } from "./FolderSize";
import { FolderSizeAction } from "./FolderSizeAction";
import { folderMeasureLabel, formatFolderSize, type FolderMeasure } from "./folderSizeScan";
import { useFolderSizes } from "./useFolderSizes";
import { FolderSplitLayout, defaultFolderSplitPreference, readFolderSplitPreference } from "./FolderSplitLayout";
import { WorkspaceSettings } from "./WorkspaceSettings";
import type { NamedWorkspace } from "./namedWorkspaces";
import { TransferProgress } from "./TransferProgress";
import { OperationHistory } from "./OperationHistory";
import { useOperationHistory, type OperationItem, type OperationRecord } from "./fileActivityLog";
import { UpdateSettings } from "./UpdateSettings";
import { useAppUpdater } from "./useAppUpdater";
import { SystemSearch, type SystemSearchHit } from "./SystemSearch";
import { SubfolderSearch, type FolderSearchHit } from "./SubfolderSearch";
import { displayPath } from "./displayPath";
import "./SystemSearch.css";
import { RevealInFolderButton, TagBadges, TagEditor, TagFolder, TagsPane, tagPhoto, type TagResult } from "./TagsPane";
import { newTagId, type TagIdentity, type TagRelocation } from "./tagModel";
import { canTagSelection, useTags } from "./useTags";
import { BatchRenameDialog } from "./BatchRenameDialog";
import { BatchRenameRetryDialog, type RenameRetryReview } from "./BatchRenameRetryDialog";
import { OrganizeDialog, type BatchRequest, type BatchResult, type CheckedOperationFolder, type PreparedBatch } from "./OrganizeDialog";
import { FolderTypeFilter } from "./FolderTypeFilter";
import { SortMenu } from "./SortMenu";
import { FolderBreadcrumbs } from "./FolderBreadcrumbs";
import { useMarquee } from "./useMarquee";
import { isThumbnailCandidate, thumbnailPaths, useFileThumbnails } from "./useFileThumbnails";
import { DockHandle, DockTargets, type DockTarget } from "./DockHandle";
import { defaultDockLayout, dockGeometry, dockIds, readDockLayout, resizeDock, saveDockLayout, type DockId, type DockLeaf, type DockPlacement, type DockRect } from "./dockLayout";
import { DockDivider } from "./DockDivider";
import { containsDockPoint, createDockTargetStore, dockTargetAt, planDockDrag, sameDockPlacement } from "./dockTargets";
import { fileExtension, foldersType, matchesFolderType } from "./folderViewFilter";
import { themePresets } from "./themePresets";
import { QuickPreviewImage } from "./QuickPreviewImage";
import { MediaQuickPreview } from "./MediaQuickPreview";
import { maxMediaPreviewBytes, mediaPreviewFormat } from "./mediaPreviewFormat";
import { PdfQuickPreview } from "./PdfQuickPreview";
import { PhotoEditor } from "./PhotoEditor";
import "./App.css";
import "./ThemePresets.css";
import "./WorkspaceVisual.css";
import "./SettingsSheet.css";

type IconName = "sidebar" | "split-folders" | "back" | "forward" | "down" | "up" | "pin" | "search" | "list" | "grid" | "tree" | "info" | "settings" | "terminal" | "folder" | "file" | "image" | "video" | "audio" | "tag" | "pdf" | "code" | "archive" | "home" | "documents" | "downloads" | "close" | "eye" | "eyeOff" | "link" | "copy" | "trash" | "history";
type ActionKind = "rename" | "move" | "trash" | "copy" | "duplicate";
type FileActionCapabilities = { renameMove: boolean; trash: boolean; newFolder: boolean; copy: boolean };
type ActionResult = { name: string; ok: boolean; message: string };
type ActionDialog = { kind: ActionKind | "desktop-entry"; item: Entry; items: Entry[]; name: string; destination: Folder | null; destinationDraft?: string; error: string | null; pending: boolean; browsing: boolean; results: ActionResult[] | null; trashReview?: (TagIdentity | string)[] };
type NewFolderDialog = { originTabId: TabId; parentPath: string; name: string; pending: boolean; error: string | null };
type DragOrigin = "primary" | "other" | "tree";
type InternalDrag = {
  pointerId: number; tabId: TabId; folderPath: string; capture: HTMLElement; opener: HTMLElement;
  items: Entry[]; x: number; y: number; active: boolean; origin: DragOrigin;
  current: () => Folder | null | undefined; checked?: Folder; activate?: () => void;
};
type PaneTarget = { path: string; name: string; pane?: "primary" | "other" };
type PaneOfferContext = { offer: PaneOffer; destination: TransferPane; valid: () => boolean; opener: HTMLElement | null };
type FileMenu = { x: number; y: number; tabId: TabId; folderPath: string; folderSnapshot: Folder; revision: number; paths: string[]; items: Entry[]; scope: "item" | "canvas" };
type CrossDriveOutcome = { status: "moved_recoverable" | "copied_source_retained" | "recovery_needs_review"; destinationPath: string; recoveryPath?: string | null; warning?: string | null; tagRelocations?: TagRelocation[] };
type CrossDriveProgress = {
  operationId: string;
  phase: "copying" | "verifying" | "publishing";
  bytesCopied: string;
  bytesTotal: string;
};
type CrossDriveView = { name: string; index: number; total: number; progress?: CrossDriveProgress; stopping: boolean };
function crossDrivePercent(progress?: CrossDriveProgress) {
  if (progress?.phase !== "copying") return undefined;
  const total = Number(progress.bytesTotal);
  const complete = Number(progress.bytesCopied);
  return total > 0 && Number.isFinite(total) && Number.isFinite(complete) ? Math.min(100, Math.max(0, complete / total * 100)) : undefined;
}
type CrossDriveRun = { operationId: string | null; stopping: boolean; cancelSent: boolean };
type ActivityUndo = { record: OperationRecord; tabId: TabId; folderPath: string };
type CurrentBatchUndo = { id: string; activity?: ActivityUndo };
type ActivityRenameRetry = ActivityUndo & { offerId: string };
type BatchDialog = { tabId: TabId; folderPath: string; items: Entry[] } & (
  | { mode: "organize" | "merge" | "rename" | "undo"; undoId?: string; activityUndo?: ActivityUndo }
  | { mode: "retry-rename"; activityRetry: ActivityRenameRetry; review: Promise<RenameRetryReview> }
);
type FolderSearchContext = { tabId: TabId; path: string; name: string; revision: number };
type PreviewCursor = { item: Entry; tabId: TabId; folderPath: string | null };
type TagDialog = { tabId: TabId; folder: Folder; paths: string[]; label: string };
const driveOf = (path: string) => (path.startsWith("\\\\?\\") ? path.slice(4) : path).slice(0, 2).toUpperCase();
const canMerge = (items: Entry[]) => items.length >= 2 && items.length <= 32 && items.some(item => item.kind === "folder") && items.every(item => item.kind !== "link");
const canTrash = (items: Entry[]) => items.length > 0 && items.every(item => item.kind === "file" || item.kind === "folder");
const zipBrowseAvailable = isTauri() && /Linux|Win/.test(navigator.platform);
// Exact native scope error; unavailable, denied and invalid paths keep their own messages.
const homePathBoundaryError = "Wanderer only browses folders in your home directory";
function destinationHasName(folder: Folder | null, name: string): boolean {
  // This is a UI hint; the native no-replace operation still decides races.
  return Boolean(folder?.entries.some(entry => entry.name === name));
}
function reportedMoveCollision(error: string | null): boolean {
  return Boolean(error && (error.startsWith("A file with that name already exists")
    || error.startsWith("That destination name is already taken")));
}
function blockedFolderMove(source: string, destination: string) {
  if (source.startsWith("/")) return destination === source || destination.startsWith(source.endsWith("/") ? source : source + "/");
  const from = source.toLowerCase(), to = destination.toLowerCase();
  return to === from || to.startsWith(`${from}\\`);
}
type TabUi = { selection: string[]; focusPath: string | null; anchor: string | null; query: string; types?: Set<string>; scroll: number; sort: SortOrder };
const paths: Record<IconName, React.ReactNode> = {
  sidebar: <><rect x="2.5" y="3" width="19" height="18" rx="2.5"/><path d="M8.5 3v18"/></>,
  "split-folders": <><rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="M12 4v16M6 9h2m8 0h2"/></>,
  back: <path d="m14.5 5-7 7 7 7"/>, forward: <path d="m9.5 5 7 7-7 7"/>,
  down: <path d="m6 9 6 6 6-6"/>, up: <path d="m6 15 6-6 6 6"/>,
  pin: <><path d="m8 3 8 0-1 5 3 3v2H6v-2l3-3-1-5ZM12 13v8"/></>,
  search: <><circle cx="10.8" cy="10.8" r="6.6"/><path d="m16 16 5 5"/></>,
  list: <><path d="M8 5h13M8 12h13M8 19h13"/><path d="M3 5h.01M3 12h.01M3 19h.01" strokeLinecap="round" strokeWidth="3"/></>,
  grid: <><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></>,
  tree: <><path d="M4 4v16M4 8h5m-5 8h5"/><path d="m11 6 3 2-3 2m2 4 3 2-3 2"/><path d="M18 8h3M20 16h1"/></>,
  info: <><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01" strokeLinecap="round" strokeWidth="2.6"/></>,
  settings: <><path d="M8.4,5.76 10.26,5.01 10.33,2.55 13.67,2.55 13.74,5.01 15.6,5.76 17.18,7 19.35,5.83 21.02,8.72 18.92,10.02 19.2,12 18.92,13.98 21.02,15.28 19.35,18.17 17.18,17 15.6,18.24 13.74,18.99 13.67,21.45 10.33,21.45 10.26,18.99 8.4,18.24 6.82,17 4.65,18.17 2.98,15.28 5.08,13.98 4.8,12 5.08,10.02 2.98,8.72 4.65,5.83 6.82,7Z"/><circle cx="12" cy="12" r="2.65"/></>,
  history: <><path d="M3 11a9 9 0 1 1 2.6 7.4M3 5v6h6"/><path d="M12 7v5l3 2"/></>,
  terminal: <><rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="m6.5 9 3 3-3 3M12 16h5"/></>,
  folder: <path d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1l2.1 2H19a2.5 2.5 0 0 1 2.5 2.5v9A2.5 2.5 0 0 1 19 21H5a2.5 2.5 0 0 1-2.5-2.5z"/>,
  file: <><path d="M6 2.5h7l5 5V21H6a2 2 0 0 1-2-2V4.5a2 2 0 0 1 2-2Z"/><path d="M13 2.5V8h5"/></>,
  image: <><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m4 17 5-5 3 3 3-4 6 7"/></>,
  video: <><rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="m10 8.5 5.5 3.5-5.5 3.5z"/></>,
  audio: <><path d="M9 17V5.5L20 3v11.5"/><ellipse cx="6" cy="17.5" rx="3" ry="2.5"/><ellipse cx="17" cy="15" rx="3" ry="2.5"/></>,
  tag: <><path d="M3 4h8l9 9-7 7-10-9z"/><circle cx="7.25" cy="8" r="1"/></>,
  pdf: <><path d="M6 2.5h7l5 5V21H6a2 2 0 0 1-2-2V4.5a2 2 0 0 1 2-2Z"/><path d="M13 2.5V8h5M7 16h8"/></>,
  code: <><path d="m8 7-5 5 5 5m8-10 5 5-5 5M14 4l-4 16"/></>,
  archive: <><rect x="4" y="3" width="16" height="18" rx="2"/><path d="M4 9h16M11 3v6m2 3h-2v4h2z"/></>,
  home: <><path d="m2.5 11 9.5-8 9.5 8M5 9v12h14V9M10 21v-7h4v7"/></>,
  documents: <><path d="M7 3h8l4 4v13a1 1 0 0 1-1 1H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"/><path d="M15 3v5h4M9 13h6M9 17h6"/></>,
  downloads: <><path d="M12 3v12m-5-5 5 5 5-5M4 18v3h16v-3"/></>,
  close: <path d="M5 5 19 19M19 5 5 19"/>,
  copy: <><rect x="8" y="8" width="12" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h2"/></>,
  trash: <><path d="M3 6h18M9 6V3h6v3M6 6l1 14h10l1-14M10 10v6m4-6v6"/></>,
  eye: <><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6S2 12 2 12Z"/><circle cx="12" cy="12" r="2.5"/></>,
  eyeOff: <><path d="M3 3 21 21M10 6.2A11 11 0 0 1 12 6c6.5 0 10 6 10 6a16 16 0 0 1-3 3.4M6 8.2C3.4 10 2 12 2 12s3.5 6 10 6a11 11 0 0 0 4.1-.8"/></>,
  link: <><path d="M10 13a5 5 0 0 0 7.1 0l2-2A5 5 0 0 0 12 4l-1.3 1.3M14 11a5 5 0 0 0-7.1 0l-2 2A5 5 0 0 0 12 20l1.3-1.3"/></>,
};
function Icon({ name, size = 18 }: { name: IconName; size?: number }) { return <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{paths[name]}</svg>; }
function fileIcon(entry: Pick<Entry, "name" | "kind">): IconName {
  if (entry.kind === "folder") return "folder";
  if (entry.kind === "link") return "link";
  const ext = entry.name.split(".").pop()?.toLowerCase();
  if (["png", "jpg", "jpeg", "gif", "webp", "svg"].includes(ext || "")) return "image";
  if (["mp4", "mov", "mkv", "webm", "avi", "m4v", "mpeg", "mpg", "wmv", "ogv"].includes(ext || "")) return "video";
  if (["mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "wma", "aiff", "oga"].includes(ext || "")) return "audio";
  if (ext === "pdf") return "pdf";
  if (["md", "txt", "csv", "json", "ts", "tsx", "rs", "html", "css"].includes(ext || "")) return "code";
  if (["zip", "tar", "gz"].includes(ext || "")) return "archive";
  return "file";
}
const binaryEditorExtensions = new Set([
  "avif", "bmp", "heic", "heif", "ico", "tif", "tiff", "raw", "psd",
  "7z", "rar", "bz2", "xz", "iso", "exe", "dll", "msi", "doc", "docx", "xls", "xlsx", "ppt", "pptx",
]);
function offersTextEditor(item: Entry): boolean {
  const dot = item.name.lastIndexOf(".");
  if (item.kind !== "file" || dot <= 0) return item.kind === "file";
  const ext = item.name.slice(dot + 1).toLowerCase();
  // SVG is text, even though it has an image glyph. Unknown extensions are
  // still eligible; the editor checks UTF-8 content and size before editing.
  return ext === "svg" || (!binaryEditorExtensions.has(ext) && !["image", "video", "audio", "pdf", "archive"].includes(fileIcon(item)));
}
function typeLabel(entry: Pick<Entry, "name" | "kind">) { if (entry.kind === "folder") return "Folder"; if (entry.kind === "link") return "Symbolic link"; return (entry.name.split(".").pop() || "File").toUpperCase() + " file"; }
function sizeLabel(size: number | null) { if (size === null) return "—"; if (size < 1000) return `${size} B`; const units = ["KB", "MB", "GB", "TB"]; let value = size / 1000; let unit = 0; while (value >= 1000 && unit < units.length - 1) { value /= 1000; unit++; } return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`; }
function dateLabel(stamp: number | null) { return stamp ? new Date(stamp * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" }) : "—"; }
function sameFolder(left: Folder, right: Folder) {
  return left.path === right.path && left.name === right.name && left.parent === right.parent && left.entries.length === right.entries.length
    && left.entries.every((item, index) => { const other = right.entries[index]; return item.path === other.path && item.name === other.name && item.kind === other.kind && item.size === other.size && item.modified === other.modified && item.hidden === other.hidden; });
}
function IconButton({ icon, label, onClick, disabled, pressed, className = "", buttonRef }: { icon: IconName; label: string; onClick: () => void; disabled?: boolean; pressed?: boolean; className?: string; buttonRef?: React.Ref<HTMLButtonElement> }) {
  return <button type="button" ref={buttonRef} className={`icon-button ${className}`} aria-label={label} title={label} aria-pressed={pressed} onClick={onClick} disabled={disabled}><Icon name={icon}/></button>;
}
const FileItem = memo(function FileItem({ item, index, total, view, selected, focused, dropTarget, locked, renaming, thumbnail, folderMeasure, onFocus, onSelect, onOpen, onDragStart, onSuppressClick, onMenu }: {
  item: Entry; index: number; total: number; view: "list" | "grid"; selected: boolean; focused: boolean; dropTarget: boolean; locked: boolean; renaming: boolean; thumbnail?: string; folderMeasure?: FolderMeasure | null;
  onDragStart: (event: React.PointerEvent<HTMLButtonElement>, item: Entry) => void; onSuppressClick: (event: React.MouseEvent<HTMLButtonElement>) => void;
  onFocus: (path: string) => void; onSelect: (path: string, extend: boolean, toggle: boolean) => void; onOpen: (item: Entry) => void;
  onMenu: (event: React.MouseEvent<HTMLButtonElement>, item: Entry) => void;
}) {
  const [failedThumbnail, setFailedThumbnail] = useState<string | null>(null);
  const readyThumbnail = thumbnail && thumbnail !== failedThumbnail ? thumbnail : null;
  const folderMeasureText = folderMeasure ? folderMeasureLabel(folderMeasure)
    : folderMeasure === null ? "Folder size unavailable" : undefined;
  const sizeText = folderMeasure
    ? `${folderMeasure.complete ? "" : "≥ "}${formatFolderSize(folderMeasure.bytes)}` : sizeLabel(item.size);
  return <button type="button" role="option" tabIndex={locked ? -1 : focused ? 0 : -1} data-file-index={index} data-path={item.path} className={`file-item ${selected ? "selected" : ""} ${dropTarget ? "drop-target" : ""} ${renaming ? "renaming" : ""}`} onPointerDown={event => { if (!locked) onDragStart(event, item); }} onContextMenu={event => { if (!locked) onMenu(event, item); }} onClickCapture={onSuppressClick} onFocus={() => onFocus(item.path)} onClick={event => { if (!locked) onSelect(item.path, event.shiftKey, event.metaKey || event.ctrlKey); }} onDoubleClick={() => { if (!locked) onOpen(item); }} aria-label={`${item.name}, ${typeLabel(item)}${folderMeasureText ? `, ${folderMeasureText}` : ""}`} aria-disabled={locked} aria-selected={selected} aria-posinset={index + 1} aria-setsize={total}><span className={`file-symbol ${fileIcon(item)}`}>{readyThumbnail
    ? <img className="file-thumbnail" src={readyThumbnail} alt="" draggable={false} onError={() => setFailedThumbnail(readyThumbnail)}/>
    : <Icon name={fileIcon(item)} size={view === "grid" ? 32 : 21}/>}</span><span className="file-name" title={item.name}>{item.name}</span><span className="file-date">{dateLabel(item.modified)}</span><span className="file-size" data-measured={folderMeasure ? true : undefined} title={folderMeasureText}>{sizeText}</span>{item.kind === "folder" && <span className="file-disclosure"><Icon name="forward" size={14}/></span>}</button>;
});
function InspectorVisual({ item, thumbnail }: { item: Pick<Entry, "name" | "kind">; thumbnail?: string }) {
  const [failedThumbnail, setFailedThumbnail] = useState<string | null>(null);
  const image = thumbnail && thumbnail !== failedThumbnail ? thumbnail : null;
  return <div className={`preview-symbol ${fileIcon(item)} ${image ? "has-image" : ""}`}>{image
    ? <img className="inspector-thumbnail" src={image} alt="" draggable={false} onError={() => setFailedThumbnail(image)}/>
    : <Icon name={fileIcon(item)} size={48}/>}</div>;
}
function InspectorTagSelection({ item, tag, thumbnail, pending, error, onReveal }: {
  item: TagResult | undefined; tag: string; thumbnail?: string; pending: boolean; error?: string; onReveal: () => void;
}) {
  if (!item) return <div className="inspector-empty"><div className="empty-symbol"><Icon name="info" size={28}/></div><h2>Nothing selected</h2></div>;
  return <>
    <InspectorVisual key={item.referenceId} item={item} thumbnail={thumbnail}/>
    <h2 title={item.name}>{item.name}</h2>
    <div className="inspector-subtitle">{typeLabel(item)}</div>
    <div className="tag-badges"><span className="tag-badge">{tag}</span></div>
    <div className="metadata">
      <div className="tag-detail-location">
        <span>Location</span>
        {item.location && <strong title={item.location}>{item.location}</strong>}
        <RevealInFolderButton name={item.name} disabled={pending || !item.available} onClick={onReveal}/>
      </div>
      {error && <p className="file-action-error" role="alert">{error}</p>}
    </div>
  </>;
}
const native = isTauri();
const windowsNative = native && /\bWindows\b/i.test(navigator.userAgent);
const linuxNative = native && /\bLinux\b/i.test(navigator.userAgent) && !/\bAndroid\b/i.test(navigator.userAgent);
const nativeThumbnails = windowsNative || linuxNative;
const previewMode = !native ? "demo" : nativeThumbnails ? "desktop-formats" : "text";
const nativeFileBatches = windowsNative || linuxNative;
const nativeTags = windowsNative || linuxNative;
const executableOpenTypes = new Set(["exe", "com", "dll", "scr", "pif", "lnk", "url", "appref-ms", "desktop", "appimage",
  "msi", "msp", "msix", "appx", "cpl", "msc", "hta", "cmd", "bat", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "reg", "sh", "bash", "zsh", "fish", "command"]);
function offersDesktopEntry(item: Entry) {
  return linuxNative && item.kind === "file" && /\.appimage$/i.test(item.name);
}
function offersAppChooser(item: Entry) {
  const dot = item.name.lastIndexOf(".");
  return (windowsNative || linuxNative) && item.kind === "file" &&
    !executableOpenTypes.has(dot >= 0 ? item.name.slice(dot + 1).toLowerCase() : "");
}
const indexedSearch = windowsNative || linuxNative;
const trashName = windowsNative ? "Recycle Bin" : "Trash";
const themeChoices: { id: Theme; label: string }[] = [
  { id: "system", label: "System" },
  { id: "light", label: "Light" },
  { id: "dark", label: "Dark" },
  { id: "linen", label: "Linen" },
  { id: "lagoon", label: "Lagoon" },
  ...themePresets,
  { id: "custom", label: "Custom" },
];
function DockOverlay({ store }: { store: ReturnType<typeof createDockTargetStore> }) {
  const target = useSyncExternalStore(store.subscribe, store.snapshot);
  return target && <DockTargets target={target}/>;
}
const macShortcuts = navigator.platform.toLowerCase().includes("mac");
const shortcutEditingTarget = (target: EventTarget | null) => target instanceof Element
  && Boolean(target.closest("input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=textbox], [role=combobox]"));

function App() {
  const [appearance, setAppearance] = useState(readAppearance);
  const [logoColor, setLogoColor] = useState(readLogoColor);
  const { chooseShortcutColor, result: shortcutLogoResult } = useShortcutLogoColor(windowsNative);
  useNativeLogoColor(windowsNative || linuxNative, logoColor);
  const [dockLayout, setDockLayout] = useState(readDockLayout);
  const [dockTargetStore] = useState(createDockTargetStore);
  const [dockPreview, setDockPreview] = useState<{ panel: DockId; placement: DockPlacement | null } | null>(null);
  const dockBusyRef = useRef(false);
  const dockResizeRef = useRef(false);
  const dockFrame = useRef<HTMLDivElement>(null);
  const [splitViewport, setSplitViewport] = useState(() => matchMedia("(min-width: 900px) and (min-height: 540px)").matches);
  const [dockSize, setDockSize] = useState({ width: 0, height: 0 });
  const [dockResizing, setDockResizing] = useState(false);
  const splitDocks = splitViewport;
  const dockGap = appearance.islands ? 8 : 1;
  const updateDockTarget = useCallback((target: DockTarget | null) => {
    dockBusyRef.current = dockResizeRef.current || Boolean(target);
    dockTargetStore.update(target);
    const placement = target?.snap?.placement ?? null;
    setDockPreview(previous => previous?.panel === target?.panel && sameDockPlacement(previous?.placement, placement)
      ? previous : target && { panel: target.panel, placement });
  }, [dockTargetStore]);
  const setDividerBusy = useCallback((busy: boolean) => {
    dockResizeRef.current = busy;
    dockBusyRef.current = busy;
    setDockResizing(busy);
  }, []);
  const onDockResize = useCallback((id: string, ratio: number) => setDockLayout(current => resizeDock(current, id, ratio)), []);
  useEffect(() => { if (!dockResizing) saveDockLayout(dockLayout); }, [dockLayout, dockResizing]);
  useLayoutEffect(() => {
    const media = matchMedia("(min-width: 900px) and (min-height: 540px)");
    const change = () => setSplitViewport(media.matches);
    change();
    media.addEventListener("change", change);
    return () => media.removeEventListener("change", change);
  }, []);
  useLayoutEffect(() => {
    const frame = dockFrame.current;
    if (!splitDocks || !frame) return;
    const measure = () => {
      const width = frame.clientWidth, height = frame.clientHeight;
      setDockSize(previous => width === previous.width && height === previous.height ? previous : { width, height });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(frame);
    return () => observer.disconnect();
  }, [splitDocks]);
  useEffect(() => {
    const clear = () => updateDockTarget(null);
    window.addEventListener("blur", clear);
    window.addEventListener("resize", clear);
    return () => { window.removeEventListener("blur", clear); window.removeEventListener("resize", clear); };
  }, [updateDockTarget]);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [shortcutOverrides, setShortcutOverrides] = useState(() => readShortcuts(macShortcuts));
  const updateShortcuts = (next: ShortcutOverrides) => { setShortcutOverrides(next); return saveShortcuts(next); };
  const withShortcut = (label: string, id: ShortcutId) => {
    const chord = effectiveShortcuts(id, shortcutOverrides, macShortcuts)[0];
    return chord ? `${label} (${shortcutLabel(chord)})` : label;
  };
  const updater = useAppUpdater(native);
  const updaterBusy = updater.busy;
  const [historyOpen, setHistoryOpen] = useState(false);
  const [comparison, setComparison] = useState<{ left: Folder; right: Folder; showHidden: boolean } | null>(null);
  const comparisonOpener = useRef<HTMLElement | null>(null);
  const closeComparison = useCallback(() => {
    setComparison(null);
    const opener = comparisonOpener.current;
    comparisonOpener.current = null;
    requestAnimationFrame(() => {
      const target = opener?.isConnected ? opener : document.querySelector<HTMLElement>("#other-folder-pane .side-folder-list");
      target?.focus({ preventScroll: true });
    });
  }, []);
  const { records: operationRecords, add: addOperation, clear: clearOperations, saved: historySaved } =
    useOperationHistory(windowsNative || linuxNative);
  const historyButton = useRef<HTMLButtonElement>(null);
  const closeHistory = useCallback(() => {
    setHistoryOpen(false);
    requestAnimationFrame(() => historyButton.current?.focus({ preventScroll: true }));
  }, []);
  const [terminalAvailable, setTerminalAvailable] = useState(false);
  const [windowsTerminalShell, setWindowsTerminalShell] = useState(readWindowsTerminalShell);
  const [terminalSessionShell, setTerminalSessionShell] = useState(windowsTerminalShell);
  const [terminalSetupError, setTerminalSetupError] = useState<string | null>(null);
  const [terminalState, setTerminalState] = useState<"closed" | "hidden" | "open">("closed");
  const terminalOpen = terminalState === "open";
  const showTerminal = useCallback(() => {
    if (terminalState === "closed") setTerminalSessionShell(windowsTerminalShell);
    setTerminalState("open");
  }, [terminalState, windowsTerminalShell]);
  const [places, setPlaces] = useState<Place[]>(native ? [] : demoPlaces);
  const [placesOrder, setPlacesOrder] = useState(() => readPlacesOrder(native));
  const [drivePathsSeen, setDrivePathsSeen] = useState<Set<string>>(() => new Set());
  const noteDrivePaths = useCallback((paths: string[]) => {
    if (!linuxNative) return;
    setDrivePathsSeen(current => paths.every(path => current.has(path)) ? current : new Set([...current, ...paths]));
  }, []);
  const [pins, setPins] = useState<Pin[]>([]);
  const orderedPlaces = useMemo(() => orderPlaces(places, placesOrder), [places, placesOrder]);
  const reorderPlace = (source: string, target: SidebarOrderTarget) => {
    const reordered = reorderSidebarItems(orderedPlaces, source, target.path, target.placement);
    if (reordered === orderedPlaces) return;
    const paths = reordered.map(place => place.path);
    setPlacesOrder(paths);
    savePlacesOrder(paths, native);
  };
  const reorderPin = (source: string, target: SidebarOrderTarget) => {
    setPins(current => {
      const reordered = reorderSidebarItems(current, source, target.path, target.placement);
      if (reordered === current) return current;
      savePinPaths(reordered.map(pin => pin.path), native);
      return [...reordered];
    });
  };
  const [pinError, setPinError] = useState<string | null>(null);
  const [externalOpenError, setExternalOpenError] = useState<string | null>(null);
  const [clipboardStatus, setClipboardStatus] = useState<string | null>(null);
  const clipboardBusy = useRef(false);
  const [externalTerminalAvailable, setExternalTerminalAvailable] = useState(false);
  const [folderMoveAvailable, setFolderMoveAvailable] = useState(false);
  const [pathEditing, setPathEditing] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [pathSuggestions, setPathSuggestions] = useState<{ label: string; value: string }[]>([]);
  const [pathSuggestionIndex, setPathSuggestionIndex] = useState(-1);
  const [pathError, setPathError] = useState<string | null>(null);
  const [pathPending, setPathPending] = useState(false);
  const [folder, setFolder] = useState<Folder | null>(null);
  const [otherFolder, setOtherFolder] = useState<string | null>(null);
  const [otherFolderClosing, setOtherFolderClosing] = useState(false);
  const [folderSplitPreference, setFolderSplitPreference] = useState(readFolderSplitPreference);
  const [otherTransferPane, setOtherTransferPane] = useState<Folder | null>(null);
  const otherTransferRef = useRef<Folder | null>(null);
  const changeOtherTransferPane = useCallback((next: Folder | null) => {
    otherTransferRef.current = next;
    setOtherTransferPane(next);
  }, []);
  const paneContext = useRef<PaneOfferContext | null>(null);
  const [refreshOtherPane, setRefreshOtherPane] = useState(0);
  const paneOfferBusy = useRef(false);
  const splitFolderButton = useRef<HTMLButtonElement>(null);
  function closeOtherFolder() {
    if (otherFolderClosing) return;
    changeOtherTransferPane(null);
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) setOtherFolder(null);
    else setOtherFolderClosing(true);
    requestAnimationFrame(() => splitFolderButton.current?.focus({ preventScroll: true }));
  }
  useEffect(() => {
    if (!otherFolderClosing) return;
    const timeout = window.setTimeout(() => { setOtherFolder(null); setOtherFolderClosing(false); }, 160);
    return () => window.clearTimeout(timeout);
  }, [otherFolderClosing]);
  const [tabWorkspace, setTabWorkspace] = useState<Workspace<Folder>>(createWorkspace);
  const tabDrag = useRef<{ id: TabId; pointer: number; x: number; y: number; shell: HTMLElement; handle: HTMLButtonElement; motion?: PointerReorderMotion } | null>(null);
  const settleTabDrop = useRef<(() => void) | undefined>(undefined);
  const tabStripRef = useRef<HTMLDivElement>(null);
  const settleTabClose = useRef<(() => void) | undefined>(undefined);
  const suppressTabClick = useRef<TabId | null>(null);
  const [tabReorderStatus, setTabReorderStatus] = useState("");
  useEffect(() => { setExternalOpenError(null); }, [tabWorkspace.active, folder?.path]);
  const tabWorkspaceRef = useRef(tabWorkspace);
  const initialTabIdRef = useRef(tabWorkspace.active);
  const sessionRevisionRef = useRef(0);
  const interruptedRestoreRef = useRef(false);
  const [sessionReady, setSessionReady] = useState(false);
  const activeTab = tabWorkspace.tabs.find(tab => tab.id === tabWorkspace.active)!;
  const homePath = places[0]?.path;
  const committedPath = activeTab.folder?.path;
  const location = useMemo(() => homePath && committedPath
    ? listedFolderLocation(committedPath, homePath, windowsNative ? "windows" : linuxNative ? "linux" : native ? "posix" : "sample")
    : null, [homePath, committedPath]);
  const history = activeTab.history.paths;
  const historyIndex = activeTab.history.index;
  const [selection, setSelection] = useState<string[]>([]);
  const [folderTypes, setFolderTypes] = useState<Set<string>>(() => new Set());
  const [focusPath, setFocusPath] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<SortOrder>(defaultSort);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [tagsOpen, setTagsOpen] = useState(false);
  const [tagView, setTagView] = useState<{ tabId: TabId; fromPath: string | undefined } | null>(null);
  const tagNavEpoch = useRef(0);
  const [tagPicked, setTagPicked] = useState<string | null>(null);
  const [tagVisible, setTagVisible] = useState<{ id: string; rows: string[] } | null>(null);
  const [tagDetailsError, setTagDetailsError] = useState<{ id: string; message: string } | null>(null);
  const [tagDetailsOpening, setTagDetailsOpening] = useState(false);
  const onTagVisible = useCallback((id: string, rows: string[]) => {
    setTagVisible(current => current?.id === id && current.rows.length === rows.length &&
      current.rows.every((row, index) => row === rows[index]) ? current : { id, rows });
  }, []);
  const pickTaggedItem = (id: string) => {
    ++tagNavEpoch.current;
    setTagPicked(id);
    setTagDetailsError(null);
  };
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [view, setView] = useState<"list" | "grid">("list");
  const [treeOpen, setTreeOpen] = useState(false);
  const [treeTransferRefresh, setTreeTransferRefresh] = useState<readonly string[]>();
  const treeToggleRef = useRef<HTMLButtonElement>(null);
  const lastTreeDriveRoot = useRef<string | undefined>(undefined);
  const closeTree = () => { setTreeOpen(false); requestAnimationFrame(() => treeToggleRef.current?.focus({ preventScroll: true })); };
  const [showHidden, setShowHidden] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [openError, setOpenError] = useState<string | null>(null);
  const [quickPreview, setQuickPreview] = useState<(PreviewCursor & { result: PreviewResult | null; error: string | null }) | null>(null);
  const [editingPhoto, setEditingPhoto] = useState(false);
  const [savingPhoto, setSavingPhoto] = useState(false);
  const [zipItem, setZipItem] = useState<{ entry: Entry; extractAll: boolean } | null>(null);
  const [zipExtractAllAvailable, setZipExtractAllAvailable] = useState(false);
  const [zipCreate, setZipCreate] = useState<{ items: Entry[]; tabId: TabId; folderPath: string } | null>(null);
  const [zipCreateAvailable, setZipCreateAvailable] = useState(false);
  const zipCreateOpenerRef = useRef<HTMLElement | null>(null);
  const [editorItem, setEditorItem] = useState<Entry | null>(null);
  const [editorSaveAsAvailable, setEditorSaveAsAvailable] = useState(false);
  const [editorSaveOriginalAvailable, setEditorSaveOriginalAvailable] = useState(false);
  const [fileActions, setFileActions] = useState<FileActionCapabilities>({ renameMove: false, trash: false, newFolder: false, copy: false });
  const [actionDialog, setActionDialog] = useState<ActionDialog | null>(null);
  const [crossDriveView, setCrossDriveView] = useState<CrossDriveView | null>(null);
  const crossDriveRun = useRef<CrossDriveRun | null>(null);
  const [newFolderDialog, setNewFolderDialog] = useState<NewFolderDialog | null>(null);
  const [batchDialog, setBatchDialog] = useState<BatchDialog | null>(null);
  const [tagDialog, setTagDialog] = useState<TagDialog | null>(null);
  const [systemSearchOpen, setSystemSearchOpen] = useState(false);
  const systemSearchEpoch = useRef(0);
  const systemSearchButton = useRef<HTMLButtonElement>(null);
  const subfolderSearchButton = useRef<HTMLButtonElement>(null);
  const [folderSearchContext, setFolderSearchContext] = useState<FolderSearchContext | null>(null);
  const folderSearchRef = useRef<FolderSearchContext | null>(null);
  const tagOpenerRef = useRef<HTMLElement | null>(null);
  // This binding deliberately never enters the persisted File activity record.
  const [batchUndo, setBatchUndo] = useState<CurrentBatchUndo | null>(null);
  const batchUndoRef = useRef<CurrentBatchUndo | null>(null);
  const setBatchUndoId = useCallback((id: string | null, activity?: ActivityUndo) => {
    const next = id ? { id, activity } : null;
    batchUndoRef.current = next;
    setBatchUndo(next);
  }, []);
  const batchUndoId = batchUndo?.id ?? null;
  const [activityRetry, setActivityRetryState] = useState<ActivityRenameRetry | null>(null);
  const activityRetryRef = useRef<ActivityRenameRetry | null>(null);
  const openRetryRef = useRef<ActivityRenameRetry | null>(null);
  const setActivityRetry = useCallback((retry: ActivityRenameRetry | null) => {
    activityRetryRef.current = retry;
    setActivityRetryState(retry);
  }, []);
  const batchOpenerRef = useRef<HTMLElement | null>(null);
  const [externalDropOpen, setExternalDropOpen] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  const pathInputRef = useRef<HTMLInputElement>(null);
  const pathOpenerRef = useRef<HTMLElement | null>(null);
  const pathBaseRef = useRef<string | null>(null);
  const pathRequestId = useRef(0);
  const pathSuggestionRequestId = useRef(0);
  const pinRequestId = useRef(0);
  const settingsButtonRef = useRef<HTMLButtonElement>(null);
  const terminalButtonRef = useRef<HTMLButtonElement>(null);
  const sidebarToggleRef = useRef<HTMLButtonElement>(null);
  const inspectorToggleRef = useRef<HTMLButtonElement>(null);
  const sidebarRef = useRef<HTMLElement>(null);
  const settlePinRemoval = useRef<(() => void) | undefined>(undefined);
  const prepareSidebarRemoval = useCallback(() => {
    const panel = sidebarRef.current?.querySelector<HTMLElement>(".sidebar-tab-panel");
    return panel ? prepareRemovalReflow(panel,
      ".sidebar-order-row, .drive-places, .drive-place, .mapped-shares > li, :scope > .pins-heading", "y") : undefined;
  }, []);
  const inspectorRef = useRef<HTMLElement>(null);
  const settingsDialogRef = useRef<HTMLElement>(null);
  const canvasRef = useRef<HTMLDivElement>(null);
  const renameLayerRef = useRef<HTMLDivElement>(null);
  const renameInputRef = useRef<HTMLInputElement>(null);
  const renameFocusedRef = useRef(false);
  const [renameLayoutTick, setRenameLayoutTick] = useState(0);
  const focusIndexRef = useRef<(index: number) => void>(() => {});
  const pendingRowFocusRef = useRef<{ tabId: TabId; path: string } | null>(null);
  const tabFocusRestoreRef = useRef<{ tabId: TabId; path: string; applied: boolean } | null>(null);
  const [tabRestoreTick, setTabRestoreTick] = useState(0);
  const [canvasMetrics, setCanvasMetrics] = useState({ scroll: 0, height: 600, columns: 1 });
  const fileZoom = useFolderPaneZoom("main", canvasRef);
  const tabUiRef = useRef(new Map<TabId, TabUi>());
  const sortRef = useRef<SortOrder>(defaultSort);
  const typeaheadRef = useRef({ text: "", at: 0 });
  const openErrorsRef = useRef(new Map<TabId, string | null>());
  const folderRef = useRef<Folder | null>(null);
  const selectedRef = useRef<string | null>(null);
  const selectionRef = useRef<string[]>([]);
  const anchorRef = useRef<string | null>(null);
  const previewCursorRef = useRef<PreviewCursor | null>(null);
  const previewPendingRef = useRef<PreviewCursor | null>(null);
  const previewReadingRef = useRef(false);
  const previewOpenerRef = useRef<HTMLElement | null>(null);
  const previewDialogRef = useRef<HTMLElement>(null);
  const previewEntranceRef = useRef<ReturnType<typeof capturePreviewOrigin>>(null);
  const zipOpenerRef = useRef<HTMLElement | null>(null);
  const editorOpenerRef = useRef<HTMLElement | null>(null);
  const editorDraftsRef = useRef(new Map<string, KeptEditorDraft>());
  const actionDialogRef = useRef<HTMLElement>(null);
  const newFolderDialogRef = useRef<HTMLElement>(null);
  const newFolderOpenerRef = useRef<HTMLElement | null>(null);
  const actionOpenerRef = useRef<HTMLElement | null>(null);
  const actionBrowseRequestId = useRef(0);
  const dragRef = useRef<InternalDrag | null>(null);
  const externalDragRunning = useRef(false);
  const [fileMenu, setFileMenu] = useState<FileMenu | null>(null);
  const [sidebarFolderMenu, setSidebarFolderMenu] = useState<SidebarFolderRequest | null>(null);
  const fileMenuRef = useRef<HTMLDivElement>(null);
  const fileMenuOpenerRef = useRef<HTMLElement | null>(null);
  const suppressDragClickRef = useRef(false);
  const [dragFeedback, setDragFeedback] = useState<{ x: number; y: number; count: number; name: string; icon: IconName; targetPath: string | null; targetName: string | null; pane?: "primary" | "other"; mode?: PaneTransferMode } | null>(null);
  const interactionEpochRef = useRef(0);
  const interactionBusyRef = useRef(false);
  const marqueeBusyRef = useRef(false);
  interactionBusyRef.current = Boolean(comparison || historyOpen || systemSearchOpen || tagView || externalDropOpen || fileMenu || sidebarFolderMenu || settingsOpen || quickPreview || zipItem || zipCreate || editorItem || actionDialog || newFolderDialog || batchDialog || tagDialog || pathEditing || pathPending);
  const shownEntries = useMemo(() => (folder?.entries || []).filter(item => showHidden || !item.hidden), [folder, showHidden]);
  const searchTerm = query.trim().toLocaleLowerCase();
  const matchingEntries = useMemo(() => shownEntries.filter(item =>
    matchesFolderType(item, folderTypes) && item.name.toLocaleLowerCase().includes(searchTerm)),
  [shownEntries, folderTypes, searchTerm]);
  const baseRows = useMemo(() => sortEntries(matchingEntries, sort), [matchingEntries, sort]);
  const sizePaths = useMemo(() => matchingEntries.filter(item => item.kind === "folder").map(item => item.path), [matchingEntries]);
  const sizeScopeReady = nativeThumbnails && !error && !tagView && folder?.path === committedPath
    && (!activeTab.pending || activeTab.pending.mode === "refresh");
  // An unchanged automatic folder refresh must not invalidate the scan.
  const sizeScope = useMemo(() => sizeScopeReady && folder ? { folder, tabId: activeTab.id } : null,
    [folder, activeTab.id, sizeScopeReady]);
  const sizeColumns = view === "grid" ? canvasMetrics.columns : 1;
  const rowHeight = view === "grid" ? fileZoom.layout.gridHeight + 12 : fileZoom.layout.listHeight + 2;
  const autoFirst = Math.floor(Math.max(0, canvasMetrics.scroll - (view === "list" ? 36 : 0)) / rowHeight);
  const autoLast = autoFirst + Math.ceil(canvasMetrics.height / rowHeight) + 1;
  const sizeHasViewport = canvasMetrics.height > 0;
  const sizeViewport = useMemo(() => sizeHasViewport
    ? baseRows.slice(autoFirst * sizeColumns, autoLast * sizeColumns).filter(item => item.kind === "folder").map(item => item.path)
    : [], [baseRows, autoFirst, autoLast, sizeColumns, sizeHasViewport]);
  const { calculate: calculateSizes, stop: stopSizes, scanning: scanningSizes,
    measures: folderMeasures, sorted: folderSizesForSort, summary: sizeSummary } = useFolderSizes(
    sizeScope, sizePaths, sizeViewport,
    appearance.automaticFolderSizes && !interactionBusyRef.current,
  );
  const visible = useMemo(() => sort.key === "size" && folderSizesForSort.size
    ? sortEntries(matchingEntries, sort, folderSizesForSort) : baseRows,
  [baseRows, matchingEntries, sort, folderSizesForSort]);
  const extensionChoices = useMemo(() => [...new Set([
    ...[...folderTypes].filter(type => type !== foldersType),
    ...shownEntries.flatMap(entry => { const ext = fileExtension(entry); return ext ? [ext] : []; }),
  ])].sort(), [shownEntries, folderTypes]);
  const visiblePaths = useMemo(() => new Set(visible.map(item => item.path)), [visible]);
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const virtualized = visible.length > 400;
  const columns = view === "grid" ? canvasMetrics.columns : 1;
  const virtualWindow = useMemo(() => {
    const rows = Math.ceil(visible.length / columns);
    const firstRow = Math.max(0, Math.min(rows - 1, Math.floor(Math.max(0, canvasMetrics.scroll - (view === "list" ? 36 : 0)) / rowHeight) - 5));
    const lastRow = Math.min(rows, firstRow + Math.ceil(canvasMetrics.height / rowHeight) + 12);
    return { first: firstRow * columns, last: Math.min(visible.length, lastRow * columns), top: firstRow * rowHeight, height: Math.max(0, rows * rowHeight - (view === "grid" ? 12 : 2) + (view === "grid" ? 10 : 0)) };
  }, [visible.length, columns, canvasMetrics.scroll, canvasMetrics.height, rowHeight, view]);
  const entryByPath = useMemo(() => new Map((folder?.entries || []).map(item => [item.path, item])), [folder]);
  const selected = selection.length === 1 ? selection[0] : null;
  const selectedEntry = selected ? entryByPath.get(selected) || null : null;
  const showThumbnails = nativeThumbnails && appearance.thumbnails;
  const inspectorThumbnailEntry = inspectorOpen ? selectedEntry : null;
  const thumbnailScope = useMemo(() => showThumbnails && folder && !tagView ? { tabId: activeTab.id, folder } : null,
    [showThumbnails, activeTab.id, folder, tagView]);
  const firstVisibleRow = Math.floor(Math.max(0, canvasMetrics.scroll - (view === "list" ? 36 : 0)) / rowHeight);
  const lastVisibleRow = firstVisibleRow + Math.ceil(canvasMetrics.height / rowHeight) + 1;
  const thumbnailQueue = useMemo(() => thumbnailScope
    ? thumbnailPaths(visible, virtualWindow.first, canvasMetrics.height > 0 ? virtualWindow.last : virtualWindow.first,
      firstVisibleRow * columns, lastVisibleRow * columns, inspectorThumbnailEntry) : [],
    [thumbnailScope, canvasMetrics.height, visible, virtualWindow.first, virtualWindow.last, firstVisibleRow, lastVisibleRow, columns, inspectorThumbnailEntry]);
  const selectedSet = useMemo(() => new Set(selection), [selection]);
  const { node: zoomCanvas, reconcile: reconcileZoom, layout: { gridWidth: zoomGridWidth } } = fileZoom;
  useLayoutEffect(() => {
    if (!zoomCanvas) return;
    const measure = () => {
      const style = getComputedStyle(zoomCanvas);
      const width = zoomCanvas.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - 12;
      const gridColumns = fileGridColumnCount(width, zoomGridWidth);
      // Wait for virtual grid height to use the new column count before
      // restoring the anchor; the old scroll extent may clamp its position.
      if (!virtualized || view === "list" || gridColumns === canvasMetrics.columns) {
        reconcileZoom({ selector: ".file-items", count: visible.length, columns: view === "grid" ? gridColumns : 1,
          rowHeight, inset: view === "grid" ? 5 : 0 });
      }
      const next = { scroll: zoomCanvas.scrollTop, height: zoomCanvas.clientHeight, columns: gridColumns };
      setCanvasMetrics(current => current.scroll === next.scroll && current.height === next.height && current.columns === next.columns ? current : next);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(zoomCanvas);
    return () => observer.disconnect();
  }, [zoomCanvas, reconcileZoom, zoomGridWidth, rowHeight, view, visible.length, virtualized, canvasMetrics.columns]);
  useLayoutEffect(() => {
    const pending = pendingRowFocusRef.current;
    if (!pending || pending.tabId !== tabWorkspace.active || pending.path !== focusPath) return;
    const row = Array.from(canvasRef.current?.querySelectorAll<HTMLButtonElement>(".file-item") || []).find(item => item.dataset.path === pending.path);
    if (!row || ![document.body, canvasRef.current].includes(document.activeElement as HTMLElement) && !canvasRef.current?.contains(document.activeElement)) return;
    pendingRowFocusRef.current = null;
    row.focus({ preventScroll: true });
  }, [virtualWindow, focusPath, tabWorkspace.active]);
  useEffect(() => { pendingRowFocusRef.current = null; }, [tabWorkspace.active, folder?.path, query]);
  useLayoutEffect(() => {
    const pending = tabFocusRestoreRef.current;
    const canvas = canvasRef.current;
    if (!pending || !pending.applied || !canvas || pending.tabId !== tabWorkspace.active) return;
    if (settingsOpen || quickPreview || zipItem || zipCreate || editorItem || actionDialog || batchDialog) { tabFocusRestoreRef.current = null; return; }
    if (document.activeElement !== canvas && document.activeElement !== document.body) { tabFocusRestoreRef.current = null; return; }
    const index = visible.findIndex(item => item.path === pending.path);
    if (index < 0) { tabFocusRestoreRef.current = null; canvas.focus({ preventScroll: true }); return; }
    const row = Array.from(canvas.querySelectorAll<HTMLButtonElement>(".file-item")).find(item => item.dataset.path === pending.path);
    if (row) {
      const bounds = row.getBoundingClientRect();
      const viewport = canvas.getBoundingClientRect();
      if (bounds.top >= viewport.top && bounds.bottom <= viewport.bottom + 2) {
        tabFocusRestoreRef.current = null;
        row.focus({ preventScroll: true });
        return;
      }
    }
    const top = Math.floor(index / columns) * rowHeight + (view === "list" ? 36 : 0);
    canvas.scrollTop = Math.max(0, top - Math.max(0, (canvas.clientHeight - rowHeight) / 2));
    setCanvasMetrics(current => current.scroll === canvas.scrollTop ? current : { ...current, scroll: canvas.scrollTop });
  }, [tabWorkspace.active, tabRestoreTick, canvasMetrics.scroll, virtualWindow, folder?.path, focusPath, visible, columns, rowHeight, view, settingsOpen, quickPreview, zipItem, editorItem, actionDialog, batchDialog]);
  const selectedEntries = useMemo(() => selection.map(path => entryByPath.get(path)).filter((item): item is Entry => Boolean(item)), [selection, entryByPath]);
  const taggable = nativeTags && selectedEntries.length === selection.length && canTagSelection(selectedEntries);
  const tagDialogCurrent = Boolean(tagDialog && tagDialog.tabId === tabWorkspace.active && tagDialog.folder === folder &&
    tagDialog.paths.length === selection.length && tagDialog.paths.every((path, index) => path === selection[index]));
  const tagViewCurrent = Boolean(tagView && tagView.tabId === tabWorkspace.active && tagView.fromPath === folder?.path);
  const tagLibrary = useTags(nativeTags && tagViewCurrent, taggable && !tagViewCurrent && (inspectorOpen || tagDialogCurrent), selectedEntries, tabWorkspace.active, linuxNative ? "linux" : "windows");
  const activeTag = tagViewCurrent ? tagLibrary.tags.find(tag => tag.id === tagLibrary.tagId) : undefined;
  const tagResults = activeTag && tagLibrary.results?.tagId === activeTag.id ? tagLibrary.results : null;
  const selectedTagItem = tagResults?.status === "ready"
    ? tagResults.items.find(item => item.referenceId === tagPicked && item.available) : undefined;
  const tagPhotos = useMemo(() => {
    if (!showThumbnails || tagResults?.status !== "ready") return null;
    const rows = new Map(tagResults.items.filter(tagPhoto).map(item => [item.referenceId, item.identity]));
    return { rows, identities: new Map([...rows.values()].map(identity => [identity.path, identity])) };
  }, [showThumbnails, tagResults]);
  const tagThumbnailQueue = useMemo(() => {
    if (!tagPhotos || !tagVisible || tagVisible.id !== activeTag?.id) return [];
    const paths = tagVisible.rows.flatMap(id => {
      const identity = tagPhotos.rows.get(id);
      return identity ? [identity.path] : [];
    });
    return [...new Set(paths)];
  }, [activeTag?.id, tagPhotos, tagVisible]);
  const tagDetailPath = inspectorOpen && tagPhoto(selectedTagItem) ? selectedTagItem?.identity.path ?? null : null;
  const { thumbnails, detailImage } = useFileThumbnails(
    activeTag ? tagPhotos : thumbnailScope, activeTag ? tagThumbnailQueue : thumbnailQueue,
    activeTag ? tagDetailPath : isThumbnailCandidate(inspectorThumbnailEntry) ? inspectorThumbnailEntry.path : null,
    activeTag ? tagPhotos?.identities : undefined, undefined, systemSearchOpen,
  );
  const closeTagView = useCallback((restoreFocus = true) => {
    ++tagNavEpoch.current;
    setTagView(null);
    setTagPicked(null);
    setTagVisible(null);
    setTagDetailsError(null);
    if (restoreFocus) requestAnimationFrame(() => canvasRef.current?.focus({ preventScroll: true }));
  }, []);
  useLayoutEffect(() => {
    if (tagView && !activeTag) closeTagView(tagViewCurrent);
  }, [tagView, tagViewCurrent, activeTag, closeTagView]);
  const noteTaggedMove = tagLibrary.noteMove;
  const { moveTagIdentities, noteCrossDriveTags } = tagLibrary;
  const beginTags = (origin: HTMLElement | null) => {
    if (!taggable || !folder || folderRef.current !== folder || tabWorkspaceRef.current.active !== tabWorkspace.active ||
      selectionRef.current.length !== selection.length || selection.some((path, index) => selectionRef.current[index] !== path)) return;
    tagOpenerRef.current = origin;
    setTagDialog({ tabId: tabWorkspace.active, folder, paths: [...selection],
      label: selectedEntries.length === 1 ? selectedEntries[0].name : `${selectedEntries.length} items selected` });
  };
  const closeTags = useCallback(() => {
    const origin = tagOpenerRef.current;
    setTagDialog(null);
    requestAnimationFrame(() => {
      if (document.activeElement === document.body || document.activeElement === canvasRef.current) {
        (origin?.isConnected ? origin : canvasRef.current)?.focus({ preventScroll: true });
      }
    });
  }, []);
  useLayoutEffect(() => {
    if (tagDialog && !tagDialogCurrent) closeTags();
  }, [tagDialog, tagDialogCurrent, closeTags]);
  const detailsTags = taggable ? <TagBadges tags={tagLibrary.tags} target={tagLibrary.target} onEdit={beginTags}/> : null;
  const batchEligible = selectedEntries.length > 1 && selectedEntries.length === selection.length && selectedEntries.every(item => item.kind === "file");
  const canCreateZip = zipCreateAvailable && Boolean(folder) && selection.length > 0 && selection.length <= 32 && selectedEntries.length === selection.length && selectedEntries.every(item => item.kind === "file");
  const palette = appearance.theme === "system" ? (systemDark ? "dark" : "light") : appearance.theme;
  const custom = useMemo(() => customPalette(appearance.custom), [appearance.custom]);
  const themePreset = themePresets.find(preset => preset.id === palette)?.id;
  const terminalPalette = palette === "custom" ? JSON.stringify(appearance.custom) : palette;

  useLayoutEffect(() => {
    const kept = selectionRef.current.filter(path => visiblePaths.has(path));
    if (kept.length !== selectionRef.current.length) {
      selectionRef.current = kept;
      setSelection(kept);
    }
    if (selectedRef.current && !visiblePaths.has(selectedRef.current)) {
      const focus = kept[0] || null;
      selectedRef.current = focus;
      setFocusPath(focus);
    }
    if (anchorRef.current && !visiblePaths.has(anchorRef.current)) anchorRef.current = selectedRef.current;
  }, [visiblePaths, selection]);

  useEffect(() => saveAppearance(appearance), [appearance]);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const update = () => setSystemDark(media.matches);
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  useEffect(() => {
    if (settingsOpen) requestAnimationFrame(() => settingsDialogRef.current?.querySelector<HTMLInputElement>('input[name="appearance-theme"]:checked')?.focus());
  }, [settingsOpen]);
  const closeSettings = useCallback(() => {
    if (updaterBusy()) return;
    setSettingsOpen(false);
    requestAnimationFrame(() => settingsButtonRef.current?.focus());
  }, [updaterBusy]);
  const toggleSidebar = useCallback(() => {
    if (sidebarRef.current?.contains(document.activeElement)) requestAnimationFrame(() => sidebarToggleRef.current?.focus());
    setSidebarOpen(value => !value);
  }, []);
  const toggleInspector = useCallback(() => {
    if (inspectorRef.current?.contains(document.activeElement)) requestAnimationFrame(() => inspectorToggleRef.current?.focus());
    setInspectorOpen(value => !value);
  }, []);

  const closePath = useCallback((restoreFocus = true) => {
    ++pathRequestId.current;
    ++pathSuggestionRequestId.current;
    pathBaseRef.current = null;
    setPathEditing(false); setPathPending(false); setPathError(null); setPathSuggestions([]); setPathSuggestionIndex(-1);
    if (restoreFocus) requestAnimationFrame(() => (pathOpenerRef.current?.isConnected ? pathOpenerRef.current : canvasRef.current)?.focus());
  }, []);
  const editPath = useCallback(() => {
    if (!folderRef.current || settingsOpen || quickPreview || actionDialog) return;
    pathOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    pathBaseRef.current = folderRef.current.path;
    setPathDraft(location?.displayPath || folderRef.current.path);
    setPathSuggestions([]); setPathSuggestionIndex(-1);
    setPathError(null); setPathEditing(true);
    requestAnimationFrame(() => { pathInputRef.current?.focus(); pathInputRef.current?.select(); });
  }, [location, settingsOpen, quickPreview, actionDialog]);
  useEffect(() => {
    if (pathBaseRef.current && folder?.path !== pathBaseRef.current) closePath(false);
  }, [folder?.path, closePath]);

  const commitTabs = useCallback((next: Workspace<Folder>) => { tabWorkspaceRef.current = next; setTabWorkspace(next); }, []);
  useEffect(() => {
    if (interruptedRestoreRef.current && tabWorkspace.tabs.some(tab => tab.folder)) {
      interruptedRestoreRef.current = false;
      setSessionReady(true);
    }
  }, [tabWorkspace]);
  useEffect(() => {
    if (!sessionReady) return;
    const candidates = tabWorkspace.tabs.map((tab, index) => ({ path: tab.folder?.path || tab.restore?.path, index }))
      .filter((item): item is { path: string; index: number } => Boolean(item.path));
    const activeIndex = tabWorkspace.tabs.findIndex(tab => tab.id === tabWorkspace.active);
    const activeCandidate = candidates.find(item => item.index === activeIndex);
    const kept = candidates.slice(0, maxSessionTabs);
    if (activeCandidate && !kept.includes(activeCandidate)) {
      kept[maxSessionTabs - 1] = activeCandidate; // Later active tab replaces only the last saved slot; order stays intact.
    }
    if (!kept.length) return;
    const active = kept.findIndex(item => item.index === activeIndex);
    saveSession(native, { paths: kept.map(item => item.path), active: active >= 0 ? active : nearestSurvivingIndex(activeIndex, kept.map(item => item.index)) });
  }, [sessionReady, tabWorkspace]);
  const changeSort = useCallback((next: SortOrder) => { sortRef.current = next; setSort(next); }, []);
  const saveTabUi = useCallback((id: TabId) => {
    tabUiRef.current.set(id, { selection: selectionRef.current, focusPath: selectedRef.current, anchor: anchorRef.current, query, types: folderTypes, scroll: canvasRef.current?.scrollTop || 0, sort: sortRef.current });
    openErrorsRef.current.set(id, openError);
  }, [query, folderTypes, openError]);
  const loadTabUi = useCallback((id: TabId) => {
    const ui = tabUiRef.current.get(id);
    selectionRef.current = ui?.selection || []; setSelection(selectionRef.current);
    selectedRef.current = ui?.focusPath || null; setFocusPath(selectedRef.current);
    anchorRef.current = ui?.anchor || null; setQuery(ui?.query || ""); setFolderTypes(ui?.types ?? new Set()); setOpenError(openErrorsRef.current.get(id) || null);
    changeSort(ui?.sort || defaultSort);
    typeaheadRef.current = { text: "", at: 0 };
    requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active !== id || !canvasRef.current) return;
      canvasRef.current.scrollTop = ui?.scroll || 0;
      if (tabFocusRestoreRef.current?.tabId === id) {
        tabFocusRestoreRef.current.applied = true;
        setTabRestoreTick(current => current + 1);
      }
    });
  }, [changeSort]);
  const navigateTab = useCallback(async (tabId: TabId, intent: { mode: "push" | "refresh"; path: string } | { mode: "back" | "forward" }, automatic?: { canApply: () => boolean }) => {
    const [started, token] = beginRead(tabWorkspaceRef.current, tabId, intent);
    if (!token) return false;
    commitTabs(started);
    const isActive = tabWorkspaceRef.current.active === tabId;
    if (isActive && !automatic) setPinError(null);
    const restoreFocus = isActive && (document.activeElement === document.body || document.activeElement === canvasRef.current || canvasRef.current?.contains(document.activeElement));
    if (isActive && intent.mode !== "refresh") {
      setSelection([]); selectionRef.current = []; anchorRef.current = null; setFocusPath(null); selectedRef.current = null; setQuery(""); setFolderTypes(new Set()); setOpenError(null); openErrorsRef.current.set(tabId, null);
      tabUiRef.current.set(tabId, { selection: [], focusPath: null, anchor: null, query: "", scroll: 0, sort: sortRef.current });
      typeaheadRef.current = { text: "", at: 0 };
    }
    try {
      const next = native ? await invoke<Folder>("list_folder", { path: token.target }) : await Promise.resolve().then(() => demoFolder(token.target));
      const current = tabWorkspaceRef.current;
      const previous = current.tabs.find(tab => tab.id === tabId)?.folder;
      const blocked = automatic && !automatic.canApply();
      const result = previous && (blocked || automatic && sameFolder(previous, next)) ? previous : next;
      const finished = finishRead(current, token, { folder: result });
      if (finished === current) return false;
      commitTabs(finished);
      if (blocked) return false;
      if (finished.active === tabId) {
        if (intent.mode === "refresh" && folderRef.current?.path === result.path && result !== folderRef.current) {
          const paths = new Set(result.entries.map(entry => entry.path));
          const kept = selectionRef.current.filter(path => paths.has(path));
          if (kept.length !== selectionRef.current.length) { selectionRef.current = kept; setSelection(kept); }
          if (selectedRef.current && !paths.has(selectedRef.current)) {
            const focusedRow = document.activeElement instanceof HTMLElement && document.activeElement.dataset.path === selectedRef.current;
            selectedRef.current = null; setFocusPath(null);
            if (focusedRow) requestAnimationFrame(() => { if (tabWorkspaceRef.current.active === tabId && document.activeElement === document.body) canvasRef.current?.focus(); });
          }
          if (anchorRef.current && !paths.has(anchorRef.current)) anchorRef.current = kept[0] || null;
        }
        folderRef.current = result; setFolder(result); setError(null);
        if (restoreFocus) requestAnimationFrame(() => { if (tabWorkspaceRef.current.active === tabId && (document.activeElement === document.body || document.activeElement === canvasRef.current)) canvasRef.current?.focus(); });
      }
      return result !== previous;
    } catch (cause) {
      const current = tabWorkspaceRef.current;
      const message = typeof cause === "string" ? cause : cause instanceof Error ? cause.message : "This folder could not be opened";
      if (automatic && !automatic.canApply()) {
        const previous = current.tabs.find(tab => tab.id === tabId)?.folder;
        if (previous) { const cleared = finishRead(current, token, { folder: previous }); if (cleared !== current) commitTabs(cleared); }
        return false;
      }
      const finished = finishRead(current, token, { error: message });
      if (finished === current) return false;
      commitTabs(finished);
      if (finished.active === tabId) setError(message);
      return false;
    }
  }, [commitTabs]);
  const batchScope = batchDialog?.folderPath;
  const listBatchFolder = useCallback(async (path: string): Promise<CheckedOperationFolder> => {
    if (!batchScope) throw new Error("The batch folder is unavailable.");
    if (!linuxNative && driveOf(path) !== driveOf(batchScope)) throw new Error("Choose a folder on the same local drive.");
    const listing = await invoke<Folder>("list_folder", { path });
    const moveEligible = linuxNative
      ? await invoke<boolean>("linux_batch_destination", { scope: batchScope, path: listing.path })
      : driveOf(listing.path) === driveOf(batchScope);
    // Conservatively flag case-only conflicts even on case-sensitive volumes.
    return { ...listing, moveEligible, caseSensitiveNames: false };
  }, [batchScope]);
  const closeBatchDialog = useCallback(() => {
    const opener = batchOpenerRef.current;
    batchOpenerRef.current = null;
    openRetryRef.current = null;
    setBatchDialog(null);
    requestAnimationFrame(() => {
      if (document.activeElement === document.body || document.activeElement === canvasRef.current) {
        (opener?.isConnected ? opener : canvasRef.current)?.focus({ preventScroll: true });
      }
    });
  }, []);
  useEffect(() => {
    if (batchDialog && (batchDialog.tabId !== tabWorkspace.active || batchDialog.folderPath !== folder?.path)) closeBatchDialog();
  }, [batchDialog, tabWorkspace.active, folder?.path, closeBatchDialog]);
  const batchContextMatches = () => Boolean(batchDialog && tabWorkspaceRef.current.active === batchDialog.tabId && folderRef.current?.path === batchDialog.folderPath);
  const activityBatchInContext = (activity: ActivityUndo) => {
    const tabs = tabWorkspaceRef.current;
    const tab = tabs.tabs.find(item => item.id === tabs.active);
    return !tagView && tabs.active === activity.tabId && tab?.folder?.path === activity.folderPath
      && folderRef.current?.path === activity.folderPath && !tab.error
      && (!tab.pending || tab.pending.mode === "refresh");
  };
  const historyUndoRecord = batchUndo?.activity && activityBatchInContext(batchUndo.activity) ? batchUndo.activity.record : null;
  const openActivityUndo = (record: OperationRecord) => {
    const current = batchUndoRef.current;
    const activity = current?.activity;
    if (!historyOpen || !current || !activity || activity.record !== record || !activityBatchInContext(activity)
      || batchDialog || actionDialog || externalDropOpen || settingsOpen || editorItem || quickPreview
      || newFolderDialog || zipCreate || zipItem || comparison || tagDialog || systemSearchOpen
      || fileMenu || pathEditing || pathPending) return;
    batchOpenerRef.current = historyButton.current;
    setHistoryOpen(false);
    setBatchDialog({ mode: "undo", tabId: activity.tabId, folderPath: activity.folderPath,
      items: [], undoId: current.id, activityUndo: activity });
  };
  const historyRetryRecord = activityRetry && activityBatchInContext(activityRetry) ? activityRetry.record : null;
  const openActivityRetry = (record: OperationRecord) => {
    const activity = activityRetryRef.current;
    if (!historyOpen || !activity || activity.record !== record || !activityBatchInContext(activity)
      || batchDialog || actionDialog || externalDropOpen || settingsOpen || editorItem || quickPreview
      || newFolderDialog || zipCreate || zipItem || comparison || tagDialog || systemSearchOpen
      || fileMenu || pathEditing || pathPending) return;
    // Consume only the in-memory offer. The promise reads the filesystem and
    // prepares a separate one-use plan; this click cannot rename anything.
    setActivityRetry(null);
    openRetryRef.current = activity;
    const review = invoke<Extract<RenameRetryReview, { ok: true }>["review"]>(
      "prepare_batch_rename_retry", { offerId: activity.offerId },
    ).then<RenameRetryReview, RenameRetryReview>(
      value => ({ ok: true, review: value }),
      cause => ({ ok: false, error: String(cause) }),
    );
    batchOpenerRef.current = historyButton.current;
    setHistoryOpen(false);
    setBatchDialog({ mode: "retry-rename", tabId: activity.tabId, folderPath: activity.folderPath,
      items: [], activityRetry: activity, review });
  };
  const clearActivity = () => {
    const current = batchUndoRef.current;
    if (current?.activity) setBatchUndoId(current.id);
    setActivityRetry(null);
    clearOperations();
  };
  const prepareBatch = (request: BatchRequest): Promise<PreparedBatch> => {
    if (!batchContextMatches()) return Promise.reject(new Error("The current folder changed. Open the action again."));
    return invoke("prepare_file_batch", { request });
  };
  async function changeBatch(args: { planId: string } | { undoId: string }): Promise<BatchResult> {
    const origin = batchDialog;
    if (!origin || !batchContextMatches()) throw new Error("The current folder changed. Open the action again.");
    const previousUndo = batchUndoRef.current;
    if (origin.mode === "retry-rename") {
      const reviewed = await origin.review;
      if (!("planId" in args) || !reviewed.ok || reviewed.review.planId !== args.planId
        || openRetryRef.current !== origin.activityRetry || !activityBatchInContext(origin.activityRetry)) {
        throw new Error("This rename retry is no longer available.");
      }
      openRetryRef.current = null;
    } else if ("undoId" in args && origin.activityUndo && (!previousUndo || previousUndo.id !== args.undoId
      || previousUndo.activity !== origin.activityUndo || !activityBatchInContext(origin.activityUndo))) {
      throw new Error("This activity is no longer available to undo.");
    }
    // Refresh the visible folder even if command delivery failed after a move.
    setActivityRetry(null);
    try {
      const mode = "undoId" in args ? "undo" : origin.mode === "rename" || origin.mode === "retry-rename" ? "rename" : origin.mode === "merge" ? "merge" : "organize";
      const outcome = await invoke<BatchResult>("planId" in args ? "execute_file_batch" : "undo_file_batch", args).catch(cause => {
        if (batchUndoRef.current === previousUndo) setBatchUndoId(null);
        addOperation(mode, [{ name: "Batch operation", status: "unverified", detail: String(cause) }]);
        throw cause;
      });
      const record = addOperation(mode, outcome.items.map(item => ({
        name: displayPath(item.sourcePath).split(/[/\\]/).filter(Boolean).pop() ?? "Item",
        status: item.status === "moved" ? "completed" : item.status === "notAttempted" ? "notStarted" : item.status,
        from: item.sourcePath, to: item.destinationPath ?? undefined, detail: item.message ?? undefined,
      })), undefined, outcome.warning);
      if ("undoId" in args) {
        // A native partial Undo can retain the same receipt. Never associate
        // it with the result row for Undo itself.
        if (batchUndoRef.current === previousUndo) {
          setBatchUndoId(outcome.undoId, previousUndo && outcome.undoId === previousUndo.id ? previousUndo.activity : undefined);
        }
      } else {
        setBatchUndoId(outcome.undoId, outcome.undoId && !outcome.warning && record && record.counts.completed
          ? { record, tabId: origin.tabId, folderPath: origin.folderPath } : undefined);
      }
      if ((origin.mode === "rename" || origin.mode === "retry-rename") && record && outcome.renameRetry && !outcome.warning) {
        setActivityRetry({ record, tabId: origin.tabId, folderPath: origin.folderPath, offerId: outcome.renameRetry.id });
      }
      if (nativeTags) {
        const tracking = tagLibrary.noteMoves(outcome.items.flatMap(item =>
          item.status === "moved" && item.destinationPath ? [{ source: item.sourcePath, destination: item.destinationPath, folder: item.folder }] : []));
        if (linuxNative) await tracking;
      }
      return outcome;
    } finally {
      const path = folderRef.current?.path;
      if (path) void navigateTab(tabWorkspaceRef.current.active, { mode: "refresh", path });
    }
  }
  useEffect(() => {
    // Foreground checks are hints. The existing scoped list_folder command remains the authority.
    if (!native || !folder?.path || historyOpen || externalDropOpen || settingsOpen || quickPreview || zipItem || zipCreate || editorItem || actionDialog || fileMenu || pathEditing || pathPending || dragFeedback) return;
    const tabId = tabWorkspace.active;
    const path = folder.path;
    let stopped = false;
    let reading = false;
    let timer: number | undefined;
    let quietChecks = 0;
    const refresh = async () => {
      if (stopped) return;
      const tab = tabWorkspaceRef.current.tabs.find(item => item.id === tabId);
      if (reading || document.hidden || !document.hasFocus() || interactionBusyRef.current || dragRef.current || marqueeBusyRef.current || dockBusyRef.current || tabWorkspaceRef.current.active !== tabId || folderRef.current?.path !== path || tab?.pending) {
        timer = window.setTimeout(() => { void refresh(); }, 800);
        return;
      }
      reading = true;
      const epoch = interactionEpochRef.current;
      try {
        const changed = await navigateTab(tabId, { mode: "refresh", path }, { canApply: () => !stopped && interactionEpochRef.current === epoch && !interactionBusyRef.current && !dragRef.current && !marqueeBusyRef.current && !dockBusyRef.current && tabWorkspaceRef.current.active === tabId && folderRef.current?.path === path });
        quietChecks = changed ? 0 : Math.min(quietChecks + 1, 4);
      } finally {
        reading = false;
        if (!stopped) timer = window.setTimeout(() => { void refresh(); }, quietChecks < 2 ? 800 : quietChecks < 4 ? 1600 : 3200);
      }
    };
    timer = window.setTimeout(() => { void refresh(); }, 600);
    const onFocus = () => { if (!document.hidden && document.hasFocus() && !reading) { window.clearTimeout(timer); quietChecks = 0; void refresh(); } };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onFocus);
    return () => { stopped = true; window.clearTimeout(timer); window.removeEventListener("focus", onFocus); document.removeEventListener("visibilitychange", onFocus); };
  }, [folder?.path, tabWorkspace.active, historyOpen, externalDropOpen, settingsOpen, quickPreview, zipItem, editorItem, actionDialog, fileMenu, pathEditing, pathPending, dragFeedback, navigateTab]);
  const navigate = useCallback((path: string, mode: "push" | "back" | "forward" = "push") => {
    if (tagView) closeTagView(false);
    ++sessionRevisionRef.current;
    const id = tabWorkspaceRef.current.active;
    return navigateTab(id, mode === "push" ? { mode, path } : { mode });
  }, [navigateTab, tagView, closeTagView]);
  const resolveLocation = useCallback((basePath: string, input: string): Promise<FolderLocation> => {
    if (native) return invoke<FolderLocation>("resolve_folder_path", { basePath, input });
    return Promise.resolve(resolveDemoInput(basePath, demoPlaces[0].path, input));
  }, []);
  useEffect(() => {
    if (!pathEditing || !folder?.path || pathPending || pathError) return;
    const request = ++pathSuggestionRequestId.current;
    const tabId = tabWorkspace.active;
    const base = folder.path;
    const draft = pathDraft;
    setPathSuggestions([]); setPathSuggestionIndex(-1);
    const timer = window.setTimeout(async () => {
      const windowsPath = native && /^(?:[a-z]:[\\/]|\\\\)/i.test(location?.displayPath || "");
      const separator = windowsPath ? /[\\/]/g : /\//g;
      let last = -1;
      for (const match of draft.matchAll(separator)) last = match.index;
      const prefix = last < 0 ? "" : draft.slice(0, last + 1);
      const fragment = draft.slice(last + 1);
      // A bare drive letter is drive-relative; only a full root prefix is absolute.
      const parentInput = last < 0 ? "." : windowsPath && /^[a-z]:[\\/]$/i.test(prefix) ? prefix : prefix.slice(0, -1) || "/";
      try {
        const parent = await resolveLocation(base, parentInput);
        const listing = native ? await invoke<Folder>("list_folder", { path: parent.path }) : demoFolder(parent.path);
        if (request !== pathSuggestionRequestId.current || !pathBaseRef.current || tabWorkspaceRef.current.active !== tabId || folderRef.current?.path !== base) return;
        const needle = fragment.toLocaleLowerCase();
        const matches = listing.entries.filter(entry => entry.kind === "folder" && entry.name.toLocaleLowerCase().startsWith(needle) && entry.name.toLocaleLowerCase() !== needle).slice(0, 8);
        setPathSuggestions(matches.map(entry => ({ label: entry.name, value: `${prefix}${entry.name}` })));
      } catch { if (request === pathSuggestionRequestId.current) setPathSuggestions([]); }
    }, 180);
    return () => { ++pathSuggestionRequestId.current; window.clearTimeout(timer); };
  }, [pathEditing, pathDraft, folder?.path, pathPending, pathError, tabWorkspace.active, location?.displayPath, resolveLocation]);
  const prepareFolder = useCallback(async (basePath: string, input: string) => {
    const target = await resolveLocation(basePath, input);
    const next = native ? await invoke<Folder>("list_folder", { path: target.path }) : demoFolder(target.path);
    return { target, next };
  }, [resolveLocation]);
  const commitPreparedFolder = useCallback((tabId: TabId, next: Folder, replaceSame = false) => {
    if (!replaceSame && tabWorkspaceRef.current.active === tabId && folderRef.current?.path === next.path) { setError(null); return; }
    const [started, token] = beginRead(tabWorkspaceRef.current, tabId, { mode: "push", path: next.path });
    if (!token) return;
    const finished = finishRead(started, token, { folder: next });
    commitTabs(finished);
    if (finished.active !== tabId) return;
    folderRef.current = next; setFolder(next); setError(null); setOpenError(null);
    selectionRef.current = []; setSelection([]); selectedRef.current = null; setFocusPath(null); anchorRef.current = null; setQuery(""); setFolderTypes(new Set());
    tabUiRef.current.set(tabId, { selection: [], focusPath: null, anchor: null, query: "", scroll: 0, sort: sortRef.current });
    if (canvasRef.current) canvasRef.current.scrollTop = 0;
  }, [commitTabs]);
  const submitPath = useCallback(async () => {
    const base = folderRef.current?.path;
    if (!base || pathPending) return;
    ++sessionRevisionRef.current;
    const id = ++pathRequestId.current;
    const tabId = tabWorkspaceRef.current.active;
    const generation = tabWorkspaceRef.current.nextRequest;
    ++pathSuggestionRequestId.current;
    setPathSuggestions([]); setPathSuggestionIndex(-1);
    setPathPending(true); setPathError(null);
    try {
      const { next } = await prepareFolder(base, pathDraft);
      if (id !== pathRequestId.current || tabWorkspaceRef.current.active !== tabId || tabWorkspaceRef.current.nextRequest !== generation || folderRef.current?.path !== base) return;
      commitPreparedFolder(tabId, next);
      closePath(false);
      requestAnimationFrame(() => canvasRef.current?.focus());
    } catch (cause) {
      if (id === pathRequestId.current && tabWorkspaceRef.current.active === tabId) setPathError(String(cause));
    } finally { if (id === pathRequestId.current) setPathPending(false); }
  }, [pathPending, pathDraft, prepareFolder, commitPreparedFolder, closePath]);
  const switchTab = useCallback((id: TabId) => {
    if (id === tabWorkspaceRef.current.active || settingsOpen || quickPreview || zipCreate || actionDialog || newFolderDialog) return;
    ++sessionRevisionRef.current;
    const restoreCanvasFocus = document.activeElement === canvasRef.current || Boolean(canvasRef.current?.contains(document.activeElement));
    if (pathEditing) closePath(false);
    saveTabUi(tabWorkspaceRef.current.active);
    const next = activateTab(tabWorkspaceRef.current, id);
    commitTabs(next); loadTabUi(id);
    const tab = next.tabs.find(item => item.id === id)!;
    const saved = tabUiRef.current.get(id);
    tabFocusRestoreRef.current = restoreCanvasFocus && saved?.focusPath && (tab.folder?.entries.length || 0) > 400
      ? { tabId: id, path: saved.focusPath, applied: false } : null;
    folderRef.current = tab.folder; setFolder(tab.folder); setError(tab.error);
    if (tab.restore && !tab.pending) void navigateTab(id, { mode: "push", path: tab.restore.path });
    else if (tab.folder && !tab.pending && !tab.error) void navigateTab(id, { mode: "refresh", path: tab.folder.path });
    if (restoreCanvasFocus) requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active !== id) return;
      if (document.activeElement !== document.body && document.activeElement !== canvasRef.current && !canvasRef.current?.contains(document.activeElement)) return;
      if (tabFocusRestoreRef.current?.tabId === id) { canvasRef.current?.focus(); return; }
      const path = tabUiRef.current.get(id)?.focusPath;
      const item = Array.from(canvasRef.current?.querySelectorAll<HTMLButtonElement>(".file-item") || []).find(button => button.dataset.path === path);
      (item || canvasRef.current)?.focus();
    });
  }, [settingsOpen, quickPreview, zipCreate, actionDialog, newFolderDialog, pathEditing, closePath, saveTabUi, commitTabs, loadTabUi, navigateTab]);
  const openFolderTab = useCallback((path?: string) => {
    if (settingsOpen || quickPreview || zipCreate || actionDialog || newFolderDialog || native && !places.length) return;
    ++sessionRevisionRef.current;
    if (pathEditing) closePath(false);
    saveTabUi(tabWorkspaceRef.current.active);
    const next = addTab(tabWorkspaceRef.current); commitTabs(next); loadTabUi(next.active);
    folderRef.current = null; setFolder(null); setError(null);
    void navigateTab(next.active, { mode: "push", path: path ?? places[0]?.path ?? demoStart });
    requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(`[data-tab-id="${next.active}"]`)?.focus());
  }, [settingsOpen, quickPreview, zipCreate, actionDialog, newFolderDialog, pathEditing, closePath, saveTabUi, commitTabs, loadTabUi, navigateTab, places]);
  const newTab = useCallback(() => openFolderTab(), [openFolderTab]);
  const removeTab = useCallback((id: TabId) => {
    if (settingsOpen || quickPreview || zipCreate || actionDialog || newFolderDialog) return;
    const current = tabWorkspaceRef.current;
    if (current.tabs.length === 1) return;
    ++sessionRevisionRef.current;
    if (current.active === id) { if (pathEditing) closePath(false); saveTabUi(id); }
    const next = closeTab(current, id);
    if (next === current) return;
    if (!settleTabClose.current && tabStripRef.current) {
      settleTabClose.current = prepareRemovalReflow(tabStripRef.current, ":scope > .tab-shell, :scope > .tab-new", "x");
    }
    commitTabs(next); tabUiRef.current.delete(id); openErrorsRef.current.delete(id);
    if (current.active === id) {
      loadTabUi(next.active);
      const tab = next.tabs.find(item => item.id === next.active)!;
      folderRef.current = tab.folder; setFolder(tab.folder); setError(tab.error);
      if (tab.restore && !tab.pending) void navigateTab(next.active, { mode: "push", path: tab.restore.path });
      else if (tab.folder && !tab.pending && !tab.error) void navigateTab(next.active, { mode: "refresh", path: tab.folder.path });
      requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(`[data-tab-id="${next.active}"]`)?.focus());
    }
  }, [settingsOpen, quickPreview, zipCreate, actionDialog, newFolderDialog, pathEditing, closePath, saveTabUi, commitTabs, loadTabUi, navigateTab]);

  useEffect(() => {
    let active = true;
    const revision = sessionRevisionRef.current;
    const start = async (home: string, fallback: string) => {
      const saved = readSession(native);
      const validated = saved ? await Promise.all(saved.paths.map(async (path, index) => {
        if (!path) return null;
        try {
          const target = await resolveLocation(home, path);
          if (target.path !== path) return null; // Saved paths must still match the current platform’s canonical path.
          if (!native) demoFolder(target.path); // Reject removed sample folders, too.
          return { index, path: target.path, label: target.ancestors[target.ancestors.length - 1]?.label || "Home" };
        } catch { return null; }
      })) : [];
      if (!active) return;
      if (sessionRevisionRef.current !== revision) {
        const current = tabWorkspaceRef.current;
        const placeholder = current.tabs.find(tab => tab.id === initialTabIdRef.current);
        if (placeholder && !placeholder.folder && !placeholder.pending && !placeholder.restore) {
          commitTabs({ ...current, tabs: current.tabs.map(tab => tab.id === placeholder.id ? { ...tab, restore: { path: home, label: "Home" } } : tab) });
        }
        if (current.tabs.some(tab => tab.folder)) setSessionReady(true);
        else interruptedRestoreRef.current = true; // Wait for the user's pending navigation to commit before writing storage.
        return;
      }
      const kept = validated.filter((item): item is { index: number; path: string; label: string } => item !== null);
      if (kept.length) {
        const restored = restoreWorkspace<Folder>(kept.map(({ path, label }) => ({ path, label })), nearestSurvivingIndex(saved!.active, kept.map(item => item.index)));
        commitTabs(restored);
        setSessionReady(true);
        const activeTarget = restored.tabs.find(tab => tab.id === restored.active)?.restore;
        if (activeTarget) void navigateTab(restored.active, { mode: "push", path: activeTarget.path });
      } else {
        setSessionReady(true);
        void navigateTab(tabWorkspaceRef.current.active, { mode: "push", path: fallback });
      }
    };
    if (!native) { void start(demoPlaces[0].path, demoStart); return () => { active = false; }; }
    void invoke<FileActionCapabilities>("file_actions_available").then(value => { if (active) setFileActions(value); }).catch(() => {});
    void invoke<boolean>("editor_save_as_available").then(value => { if (active) setEditorSaveAsAvailable(value); }).catch(() => {});
    void invoke<boolean>("editor_save_original_available").then(value => { if (active) setEditorSaveOriginalAvailable(value); }).catch(() => {});
    void invoke<boolean>("terminal_available").then(value => { if (active) setTerminalAvailable(value); }).catch(() => {});
    void invoke<boolean>("zip_create_available").then(value => { if (active) setZipCreateAvailable(value); }).catch(() => {});
    void invoke<boolean>("zip_extract_all_available").then(value => { if (active) setZipExtractAllAvailable(value); }).catch(() => {});
    void invoke<boolean>("external_terminal_available").then(value => { if (active) setExternalTerminalAvailable(value); }).catch(() => {});
    void invoke<boolean>("move_folder_available").then(value => { if (active) setFolderMoveAvailable(value); }).catch(() => {});
    void invoke<Place[]>("list_places").then(items => {
      if (!active) return;
      setPlaces(items);
      if (items.length) void start(items[0].path, items[0].path);
      else setError("Your home folder is unavailable");
    }).catch(() => { if (active) setError("Your home folder is unavailable"); });
    return () => { active = false; };
  }, [resolveLocation, navigateTab, commitTabs]);

  useEffect(() => {
    const home = places[0]?.path;
    if (!home) return;
    let current = true;
    const saved = readPinPaths(native);
    void Promise.all(saved.map(async path => {
      try {
        const value = await resolveLocation(home, path);
        return { path: value.path, label: value.ancestors[value.ancestors.length - 1]?.label || "Home", available: true };
      } catch {
        return { path, label: unavailablePinLabel(path), available: false };
      }
    })).then(values => { if (current) setPins(values); });
    return () => { current = false; };
  }, [places, resolveLocation]);
  const pinCurrent = useCallback(() => {
    if (!location || location.path !== folderRef.current?.path || pins.some(pin => pin.path === location.path) || pins.length >= maxPins) return;
    const next = [...pins, { path: location.path, label: location.ancestors[location.ancestors.length - 1]?.label || "Home", available: true }];
    setPins(next); savePinPaths(next.map(pin => pin.path), native); setPinError(null);
  }, [location, pins]);
  const removePin = useCallback((path: string) => {
    const next = pins.filter(pin => pin.path !== path);
    if (next.length === pins.length) return;
    settlePinRemoval.current ??= prepareSidebarRemoval();
    setPins(next); savePinPaths(next.map(pin => pin.path), native); setPinError(null);
  }, [pins, prepareSidebarRemoval]);
  const addResolvedPin = useCallback((target: FolderLocation) => {
    setPins(current => {
      if (current.some(pin => pin.path === target.path) || current.length >= maxPins) return current;
      const next = [...current, { path: target.path, label: target.ancestors[target.ancestors.length - 1]?.label || "Home", available: true }];
      savePinPaths(next.map(pin => pin.path), native);
      return next;
    });
    setPinError(null);
  }, []);
  const pinFolder = useCallback(async (path: string, originTabId: TabId, originFolder: Folder, revision: number) => {
    const home = places[0]?.path;
    if (!home) return;
    try {
      const target = await resolveLocation(home, path);
      if (target.path !== path || sessionRevisionRef.current !== revision || tabWorkspaceRef.current.active !== originTabId || folderRef.current !== originFolder
        || !originFolder.entries.some(item => item.path === path && item.kind === "folder") || !visibleRef.current.some(item => item.path === path && item.kind === "folder")) return;
      addResolvedPin(target);
    } catch { if (sessionRevisionRef.current === revision && tabWorkspaceRef.current.active === originTabId && folderRef.current === originFolder) setPinError("This folder is unavailable to pin."); }
  }, [places, resolveLocation, addResolvedPin]);
  const openPin = useCallback(async (pin: Pin) => {
    const base = folderRef.current?.path;
    if (!base) return;
    ++sessionRevisionRef.current;
    const tabId = tabWorkspaceRef.current.active;
    const generation = tabWorkspaceRef.current.nextRequest;
    const request = ++pinRequestId.current;
    setPinError(null);
    try {
      const { next } = await prepareFolder(base, pin.path);
      if (request !== pinRequestId.current || tabWorkspaceRef.current.active !== tabId || tabWorkspaceRef.current.nextRequest !== generation || folderRef.current?.path !== base) return;
      setPins(current => current.map(item => item.path === pin.path ? { ...item, available: true } : item));
      commitPreparedFolder(tabId, next);
    } catch (cause) {
      if (request !== pinRequestId.current || tabWorkspaceRef.current.active !== tabId || tabWorkspaceRef.current.nextRequest !== generation || folderRef.current?.path !== base) return;
      setPins(current => current.map(item => item.path === pin.path ? { ...item, available: false } : item));
      setPinError(`${pin.label}: ${String(cause)}`);
    }
  }, [prepareFolder, commitPreparedFolder]);

  const goHistory = useCallback((direction: -1 | 1) => {
    const tab = tabWorkspaceRef.current.tabs.find(item => item.id === tabWorkspaceRef.current.active);
    if (!tab?.history.paths[tab.history.index + direction]) return;
    ++sessionRevisionRef.current;
    void navigateTab(tabWorkspaceRef.current.active, { mode: direction === -1 ? "back" : "forward" });
  }, [navigateTab]);
  const chooseSort = useCallback((key: SortKey) => {
    changeSort(nextSort(sortRef.current, key));
    if (key === "size") calculateSizes(false);
  }, [changeSort, calculateSizes]);
  const goUp = useCallback(() => { if (folderRef.current?.parent) void navigate(folderRef.current.parent); }, [navigate]);
  const choose = useCallback((path: string) => { const paths = path ? [path] : []; selectionRef.current = paths; setSelection(paths); selectedRef.current = path || null; setFocusPath(path || null); anchorRef.current = path || null; setOpenError(null); openErrorsRef.current.set(tabWorkspaceRef.current.active, null); }, []);
  const selectPaths = useCallback((paths: string[], focus: string | null, nextAnchor: string | null) => {
    selectionRef.current = paths; setSelection(paths); selectedRef.current = focus; setFocusPath(focus); anchorRef.current = nextAnchor; setOpenError(null);
  }, []);
  fileZoom.canZoom.current = () => !inlineRenaming && !dragRef.current && !externalDragRunning.current && !marqueeBusyRef.current;
  const marquee = useMarquee(visible, view === "grid", tabWorkspace.active,
    Boolean(!folder || error || activeTab.pending && activeTab.pending.mode !== "refresh" ||
      externalDropOpen || fileMenu || settingsOpen || quickPreview || zipItem || zipCreate ||
      editorItem || actionDialog || newFolderDialog || pathEditing || pathPending),
    marqueeBusyRef, () => selectionRef.current, paths => selectPaths(paths, paths[0] ?? null, paths[0] ?? null));
  const selectAt = useCallback((path: string, extend: boolean, toggle: boolean) => {
    if (extend) {
      const start = visible.findIndex(item => item.path === (anchorRef.current || selectedRef.current || path));
      const end = visible.findIndex(item => item.path === path);
      if (start < 0 || end < 0) return choose(path);
      const range = visible.slice(Math.min(start, end), Math.max(start, end) + 1).map(item => item.path);
      const prior = toggle ? selectionRef.current : [];
      selectPaths(toggle ? [...new Set([...prior, ...range])] : range, path, visible[start].path);
    } else if (toggle) {
      const next = selectionRef.current.includes(path) ? selectionRef.current.filter(item => item !== path) : [...selectionRef.current, path];
      selectPaths(next, path, path);
    } else choose(path);
  }, [visible, choose, selectPaths]);
  const focusItem = useCallback((path: string) => { selectedRef.current = path; setFocusPath(path); }, []);
  const previewContextCurrent = useCallback((cursor: PreviewCursor) =>
    cursor.tabId === tabWorkspaceRef.current.active && cursor.folderPath === (folderRef.current?.path ?? null), []);
  const closePreview = useCallback(() => {
    const origin = previewOpenerRef.current;
    const cursor = previewCursorRef.current;
    previewCursorRef.current = null;
    previewPendingRef.current = null;
    previewEntranceRef.current = null;
    setEditingPhoto(false);
    setSavingPhoto(false);
    setQuickPreview(null);
    requestAnimationFrame(() => {
      if (previewCursorRef.current) return;
      const target = cursor && previewContextCurrent(cursor) && origin?.isConnected && !origin.closest("[inert]")
        ? origin : canvasRef.current;
      target?.focus({ preventScroll: true });
    });
  }, [previewContextCurrent]);
  const readPreview = useCallback(function readLatest() {
    // When keys repeat faster than the disk can read, keep only the latest request.
    const cursor = previewPendingRef.current;
    if (!cursor || previewReadingRef.current) return;
    previewPendingRef.current = null;
    if (!previewContextCurrent(cursor)) return;
    previewReadingRef.current = true;
    const path = cursor.item.path;
    const media = nativeThumbnails ? mediaPreviewFormat(cursor.item.name) : undefined;
    const work: Promise<PreviewResult> = media
      ? invoke<ArrayBuffer>("read_media_preview", { path }).then<PreviewResult>(mediaBytes => {
          if (!(mediaBytes instanceof ArrayBuffer) || mediaBytes.byteLength > maxMediaPreviewBytes) {
            throw new Error("This media file couldn’t be read.");
          }
          return { status: "media", text: null, mediaBytes, format: media };
        })
      : nativeThumbnails && isPdfPreview(cursor.item.name)
        ? invoke<ArrayBuffer>("read_pdf_preview", { path }).then<PreviewResult>(pdfBytes => ({ status: "pdf", text: null, pdfBytes }))
        : native ? invoke<PreviewResult>("preview_file", { path, includeImage: true })
          : Promise.resolve(demoPreview(cursor.item));
    const publish = (result: PreviewResult | null, error: string | null) => {
      if (previewCursorRef.current === cursor && previewContextCurrent(cursor)) setQuickPreview({ ...cursor, result, error });
    };
    void work.then(result => publish(result, null), cause => publish(null, String(cause))).finally(() => {
      previewReadingRef.current = false;
      readLatest();
    });
  }, [previewContextCurrent]);
  const queuePreview = useCallback((cursor: PreviewCursor) => {
    previewCursorRef.current = cursor;
    previewPendingRef.current = cursor;
    setQuickPreview({ ...cursor, result: null, error: null });
    readPreview();
  }, [readPreview]);
  const showPreview = useCallback((item: Entry) => {
    if (item.kind !== "file") return;
    previewOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
    previewEntranceRef.current = capturePreviewOrigin(canvasRef.current, item.path);
    queuePreview({ item, tabId: tabWorkspaceRef.current.active, folderPath: folderRef.current?.path ?? null });
  }, [queuePreview]);
  const stepPreview = (direction: "previous" | "next") => {
    const cursor = previewCursorRef.current;
    if (!cursor || !previewContextCurrent(cursor)) return;
    const item = previewNeighbors(visibleRef.current, cursor.item.path, previewMode)[direction];
    if (item) queuePreview({ ...cursor, item });
  };
  const startPhotoEdit = () => {
    setEditingPhoto(true);
    requestAnimationFrame(() => previewDialogRef.current?.querySelector<HTMLInputElement>(".photo-footer input")?.focus({ preventScroll: true }));
  };
  const endPhotoEdit = useCallback(() => {
    if (savingPhoto) return;
    setEditingPhoto(false);
    requestAnimationFrame(() => previewDialogRef.current?.querySelector<HTMLButtonElement>(".quick-preview-edit-photo")?.focus({ preventScroll: true }));
  }, [savingPhoto]);
  const previewPath = quickPreview?.item.path;
  const previewTab = quickPreview?.tabId;
  const previewFolder = quickPreview?.folderPath;
  const previewAdjacent = useMemo(() => previewPath && previewTab === tabWorkspace.active &&
      previewFolder === (folder?.path ?? null)
    ? previewNeighbors(visible, previewPath, previewMode) : null,
    [previewPath, previewTab, previewFolder, tabWorkspace.active, folder?.path, visible]);
  const openFile = useCallback((item: Entry) => {
    if (item.kind !== "file") return;
    if (zipBrowseAvailable && item.name.toLowerCase().endsWith(".zip")) {
      zipOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
      setZipItem({ entry: item, extractAll: false });
      return;
    }
    const originTabId = tabWorkspaceRef.current.active;
    choose(item.path);
    if (!native) { showPreview(item); return; }
    void invoke<void>("open_file", { path: item.path }).catch(cause => {
      if (!tabWorkspaceRef.current.tabs.some(tab => tab.id === originTabId)) return;
      const message = String(cause);
      openErrorsRef.current.set(originTabId, message);
      if (tabWorkspaceRef.current.active === originTabId) setOpenError(message);
    });
  }, [choose, showPreview]);
  const appChooserBusy = useRef(false);
  const openWith = useCallback((item: Entry, opener?: HTMLElement | null) => {
    if (!offersAppChooser(item) || appChooserBusy.current) return;
    appChooserBusy.current = true;
    const tab = tabWorkspaceRef.current.active;
    const restore = opener ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    openErrorsRef.current.delete(tab);
    setOpenError(null);
    void invoke<void>("open_file_with", { path: item.path }).catch(cause => {
      if (!tabWorkspaceRef.current.tabs.some(entry => entry.id === tab)) return;
      const message = String(cause);
      openErrorsRef.current.set(tab, message);
      if (tabWorkspaceRef.current.active === tab) setOpenError(message);
    }).finally(() => {
      appChooserBusy.current = false;
      if (tabWorkspaceRef.current.active === tab && document.hasFocus() &&
          (!document.activeElement || document.activeElement === document.body || document.activeElement === canvasRef.current)) {
        (restore?.isConnected ? restore : canvasRef.current)?.focus({ preventScroll: true });
      }
    });
  }, []);
  const open = useCallback((item: Entry) => { if (item.kind === "folder") void navigate(item.path); else openFile(item); }, [navigate, openFile]);

  const closeAction = useCallback(() => {
    ++actionBrowseRequestId.current;
    renameFocusedRef.current = false;
    setActionDialog(null);
    requestAnimationFrame(() => (actionOpenerRef.current?.isConnected ? actionOpenerRef.current : canvasRef.current)?.focus());
  }, []);
  const closeNewFolder = useCallback(() => {
    setNewFolderDialog(null);
    requestAnimationFrame(() => (newFolderOpenerRef.current?.isConnected ? newFolderOpenerRef.current : canvasRef.current)?.focus());
  }, []);
  const beginNewFolder = useCallback(() => {
    if (!native || !fileActions.newFolder || !folderRef.current || newFolderDialog || actionDialog || quickPreview || settingsOpen) return;
    newFolderOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
    setNewFolderDialog({ originTabId: tabWorkspaceRef.current.active, parentPath: folderRef.current.path, name: "", pending: false, error: null });
  }, [native, fileActions.newFolder, newFolderDialog, actionDialog, quickPreview, settingsOpen]);
  const submitNewFolder = useCallback(async () => {
    if (!newFolderDialog || newFolderDialog.pending || !newFolderDialog.name.trim()) return;
    const { originTabId, parentPath, name } = newFolderDialog;
    setNewFolderDialog(current => current ? { ...current, pending: true, error: null } : null);
    let created: string;
    try {
      created = await invoke<string>("create_folder", { parentPath, name });
    } catch (cause) {
      setNewFolderDialog(current => current && current.originTabId === originTabId && current.parentPath === parentPath ? { ...current, pending: false, error: String(cause) } : current);
      return;
    }
    closeNewFolder();
    const [started, token] = beginRead(tabWorkspaceRef.current, originTabId, { mode: "refresh", path: parentPath });
    if (!token) return;
    commitTabs(started);
    try {
      const next = await invoke<Folder>("list_folder", { path: parentPath });
      const current = tabWorkspaceRef.current;
      const finished = finishRead(current, token, { folder: next });
      if (finished === current) return;
      commitTabs(finished);
      if (finished.active !== originTabId || folderRef.current?.path !== parentPath) return;
      folderRef.current = next; setFolder(next); setError(null);
      // Retain a scoped search; select the new folder only when it is visible.
      if (!query.trim() || name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase())) {
        choose(created);
        requestAnimationFrame(() => {
          if (tabWorkspaceRef.current.active !== originTabId || folderRef.current?.path !== parentPath) return;
          if (document.activeElement !== newFolderOpenerRef.current && document.activeElement !== canvasRef.current && document.activeElement !== document.body) return;
          const button = Array.from(canvasRef.current?.querySelectorAll<HTMLButtonElement>(".file-item") || []).find(item => item.dataset.path === created);
          button?.focus();
        });
      }
    } catch {
      const current = tabWorkspaceRef.current;
      const finished = finishRead(current, token, { error: "Folder created, but its contents could not refresh." });
      if (finished === current) return;
      commitTabs(finished);
      if (finished.active === originTabId && folderRef.current?.path === parentPath) setOpenError("Folder created, but its contents could not refresh.");
    }
  }, [newFolderDialog, closeNewFolder, commitTabs, choose, query]);
  const beginAction = useCallback((kind: ActionKind, item: Entry) => {
    if (!native || !(kind === "trash" ? fileActions.trash : kind === "copy" || kind === "duplicate" ? fileActions.copy : fileActions.renameMove) || (kind === "trash" ? !canTrash([item]) : item.kind !== "file")) return;
    if (kind === "rename") {
      renameFocusedRef.current = false;
      const index = visible.findIndex(entry => entry.path === item.path);
      if (index < 0) { setOpenError("Show this file in the current view before renaming it."); return; }
      if (virtualized && canvasRef.current) {
        const top = Math.floor(index / columns) * rowHeight + (view === "list" ? 36 : 0);
        canvasRef.current.scrollTop = Math.max(0, top - 36);
        setCanvasMetrics(current => ({ ...current, scroll: canvasRef.current?.scrollTop || 0 }));
      }
    }
    actionOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
    setActionDialog({ kind, item, items: [item], name: item.name, destination: kind === "move" || kind === "copy" ? folderRef.current : null, error: null, pending: false, browsing: false, results: null });
  }, [fileActions, visible, virtualized, columns, rowHeight, view]);
  const beginBatchAction = useCallback((kind: "move" | "trash") => {
    if (!native || !(kind === "trash" ? fileActions.trash : fileActions.renameMove)) return;
    const items = selectionRef.current.map(path => folderRef.current?.entries.find(item => item.path === path)).filter((item): item is Entry => Boolean(item));
    if (items.length < 2 || items.length !== selectionRef.current.length || (kind === "trash" ? !canTrash(items) : items.some(item => item.kind !== "file"))) return;
    actionOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
    setActionDialog({ kind, item: items[0], items, name: "", destination: kind === "move" ? folderRef.current : null, error: null, pending: false, browsing: false, results: null });
  }, [fileActions]);
  const trashItems = actionDialog?.kind === "trash" ? actionDialog.items : null;
  useEffect(() => {
    if (!windowsNative || !trashItems) return;
    let active = true;
    void (async () => {
      const reviewed: (TagIdentity | string)[] = [];
      for (const item of trashItems) {
        if (!active) return;
        try {
          const identity = await invoke<TagIdentity>("capture_tag_item", { path: item.path });
          reviewed.push(identity.isDirectory === (item.kind === "folder") ? identity : "The selected item changed");
        } catch (cause) { reviewed.push(String(cause)); }
      }
      if (active) setActionDialog(current => current?.items === trashItems ? { ...current, trashReview: reviewed } : current);
    })();
    return () => { active = false; };
  }, [trashItems]);
  const cancelInternalDrag = useCallback(() => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (drag?.active) suppressDragClickRef.current = true;
    if (drag?.capture.hasPointerCapture(drag.pointerId)) drag.capture.releasePointerCapture(drag.pointerId);
    setDragFeedback(null);
  }, []);
  useEffect(() => {
    const cancel = () => { if (dragRef.current) cancelInternalDrag(); };
    const onKey = (event: KeyboardEvent) => {
      if (!dragRef.current) return;
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); cancel(); }
      if (event.key === "Control" || event.key === "Meta") {
        const mode = event.ctrlKey || event.metaKey ? "copy" : "move";
        setDragFeedback(current => current?.pane ? { ...current, mode } : current);
      }
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onKey, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onKey, true);
      window.removeEventListener("blur", cancel);
    };
  }, [cancelInternalDrag]);
  const closeFileMenu = useCallback((restore = true) => {
    setFileMenu(null);
    if (restore) requestAnimationFrame(() => (fileMenuOpenerRef.current?.isConnected ? fileMenuOpenerRef.current : canvasRef.current)?.focus({ preventScroll: true }));
  }, []);
  const openFileMenu = useCallback((item: Entry, x: number, y: number, source: HTMLElement) => {
    if (settingsOpen || quickPreview || actionDialog || !folderRef.current) return;
    cancelInternalDrag();
    const paths = selectionRef.current.includes(item.path) ? selectionRef.current : [item.path];
    if (!selectionRef.current.includes(item.path)) choose(item.path);
    const items = paths.map(path => entryByPath.get(path)).filter((entry): entry is Entry => Boolean(entry));
    if (items.length !== paths.length) return;
    fileMenuOpenerRef.current = source;
    setFileMenu({ x, y, tabId: tabWorkspaceRef.current.active, folderPath: folderRef.current.path, folderSnapshot: folderRef.current, revision: sessionRevisionRef.current, paths: [...paths], items, scope: "item" });
  }, [settingsOpen, quickPreview, actionDialog, cancelInternalDrag, choose, entryByPath]);
  const openCanvasMenu = useCallback((x: number, y: number, source: HTMLElement) => {
    if (settingsOpen || quickPreview || actionDialog || !folderRef.current) return;
    cancelInternalDrag();
    fileMenuOpenerRef.current = source;
    setFileMenu({ x, y, tabId: tabWorkspaceRef.current.active, folderPath: folderRef.current.path, folderSnapshot: folderRef.current, revision: sessionRevisionRef.current, paths: [], items: [], scope: "canvas" });
  }, [settingsOpen, quickPreview, actionDialog, cancelInternalDrag]);
  const onFileContextMenu = useCallback((event: React.MouseEvent<HTMLButtonElement>, item: Entry) => {
    event.preventDefault();
    openFileMenu(item, event.clientX, event.clientY, event.currentTarget);
  }, [openFileMenu]);
  useLayoutEffect(() => {
    const menu = fileMenuRef.current;
    if (!menu || !fileMenu) return;
    menu.style.left = `${Math.max(8, Math.min(fileMenu.x, innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(fileMenu.y, innerHeight - menu.offsetHeight - 8))}px`;
    menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
  }, [fileMenu]);
  useEffect(() => { setFileMenu(null); }, [tabWorkspace.active, folder?.path]);
  useEffect(() => {
    if (!fileMenu) return;
    const visiblePaths = new Set(visible.map(item => item.path));
    if (fileMenu.folderSnapshot !== folder || fileMenu.revision !== sessionRevisionRef.current || fileMenu.scope === "item" && (fileMenu.paths.length !== selection.length || fileMenu.paths.some((path, index) => path !== selection[index] || !entryByPath.has(path) || !visiblePaths.has(path)))) closeFileMenu();
  }, [fileMenu, folder, selection, visible, entryByPath, closeFileMenu]);
  useEffect(() => {
    if (!fileMenu) return;
    const dismiss = (event: PointerEvent) => { if (!fileMenuRef.current?.contains(event.target as Node)) setFileMenu(null); };
    const resize = () => setFileMenu(null);
    window.addEventListener("pointerdown", dismiss, true);
    window.addEventListener("resize", resize);
    return () => { window.removeEventListener("pointerdown", dismiss, true); window.removeEventListener("resize", resize); };
  }, [fileMenu]);
  const nativeFileManager = windowsNative || linuxNative;
  const fileManagerLabel = windowsNative ? "Open in Explorer" : "Open in File Manager";
  const openExternalFolder = (action: "terminal" | "file-manager", path: string, onError: (message: string) => void) => {
    setExternalOpenError(null);
    const command = action === "terminal" ? "open_folder_in_terminal" : "open_folder_in_file_manager";
    void invoke<void>(command, { path }).catch(reason => onError(String(reason)));
  };
  const sidebarFolderMenuAllowed = sidebarOpen && !tagsOpen && !historyOpen && !systemSearchOpen && !externalDropOpen
    && !settingsOpen && !quickPreview && !zipItem && !zipCreate && !editorItem && !actionDialog && !newFolderDialog
    && !batchDialog && !tagDialog && !comparison;
  const openSidebarFolderMenu = (request: SidebarFolderRequest) => {
    if (!sidebarFolderMenuAllowed || !sidebarFolderTargetStillPresent(request)) return;
    cancelInternalDrag();
    closeFileMenu(false);
    setSidebarFolderMenu(request);
  };
  const closeSidebarFolderMenu = (restoreFocus: boolean) => {
    const opener = sidebarFolderMenu?.opener;
    setSidebarFolderMenu(null);
    if (restoreFocus) requestAnimationFrame(() => {
      if (document.activeElement !== document.body) return;
      (opener?.isConnected && !opener.closest("[inert]") ? opener : sidebarToggleRef.current)?.focus({ preventScroll: true });
    });
  };
  useEffect(() => { setSidebarFolderMenu(null); }, [tabWorkspace.active, folder?.path, sidebarFolderMenuAllowed]);
  const menuPin = sidebarFolderMenu ? pins.find(pin => pin.path === sidebarFolderMenu.target.path) : undefined;
  const sidebarMenuActions = sidebarFolderMenu ? sidebarFolderActions(sidebarFolderMenu.target, {
    available: sidebarFolderMenu.target.kind !== "pin" || menuPin?.available === true,
    pinned: Boolean(menuPin),
    atPinLimit: pins.length >= maxPins,
    fileManagerLabel: nativeFileManager ? fileManagerLabel : null,
    terminal: native && externalTerminalAvailable,
  }) : [];
  const chooseSidebarFolderAction = (action: SidebarFolderAction) => {
    const request = sidebarFolderMenu;
    if (!request || !sidebarFolderMenuAllowed || !sidebarFolderTargetStillPresent(request)
      || !sidebarMenuActions.some(item => item.key === action && !item.disabled)) { closeSidebarFolderMenu(true); return; }
    const { target } = request;
    if (target.kind === "pin" && !menuPin) { closeSidebarFolderMenu(true); return; }
    closeSidebarFolderMenu(action !== "new-tab");
    if (action === "open") {
      if (target.kind === "pin") { if (menuPin) void openPin(menuPin); }
      else void navigate(target.path);
    } else if (action === "new-tab") openFolderTab(target.path);
    else if (action === "unpin" && menuPin) removePin(menuPin.path);
    else if (action === "terminal" || action === "file-manager") {
      const revision = sessionRevisionRef.current;
      openExternalFolder(action, target.path, message => { if (revision === sessionRevisionRef.current) setExternalOpenError(message); });
    } else if (action === "pin") {
      const base = places[0]?.path;
      if (!base) return;
      const revision = sessionRevisionRef.current;
      const stillHere = () => revision === sessionRevisionRef.current && sidebarFolderTargetStillPresent(request);
      void resolveLocation(base, target.path).then(location => {
        if (!stillHere()) return;
        if (location.path !== target.path) throw new Error("This folder changed.");
        addResolvedPin(location);
      }).catch(() => { if (stillHere()) setPinError("This folder is unavailable to pin."); });
    }
  };
  const desktopClipboard = windowsNative || linuxNative;
  const runClipboardAction = (operation: "cut" | "copy" | "paste", items: Entry[] = []) => {
    if (!desktopClipboard || clipboardBusy.current || externalDropOpen || actionDialog || tagDialog || batchDialog) return;
    const origin = folderRef.current?.path;
    if (!origin || (operation !== "paste" && !canTrash(items))) return;
    const tabId = tabWorkspaceRef.current.active;
    clipboardBusy.current = true;
    setClipboardStatus(null);
    setExternalOpenError(null);
    const current = () => tabWorkspaceRef.current.active === tabId && folderRef.current?.path === origin;
    const request = operation === "paste"
      ? invoke<boolean>("offer_clipboard_paste", { destination: origin })
      : invoke<void>(operation === "cut" ? "cut_selection_to_clipboard" : "copy_selection_to_clipboard",
          { paths: items.map(item => item.path) });
    void request.then(result => {
      if (!current()) return;
      if (operation === "cut") setClipboardStatus(items.length === 1 ? "Item ready to move" : `${items.length} items ready to move`);
      else if (operation === "copy") setClipboardStatus(items.length === 1 ? "Item copied to clipboard" : `${items.length} items copied to clipboard`);
      else if (result === false) setClipboardStatus("No files or folders to paste");
    }).catch(cause => {
      if (current()) setExternalOpenError(String(cause));
    }).finally(() => { clipboardBusy.current = false; });
  };
  useEffect(() => { setClipboardStatus(null); }, [tabWorkspace.active, folder?.path]);
  function beginDesktopEntry(item: Entry, source: Folder, opener: HTMLElement | null) {
    if (!offersDesktopEntry(item)) return;
    actionOpenerRef.current = opener;
    const stem = item.name.replace(/\.appimage$/i, "");
    setActionDialog({ kind: "desktop-entry", item, items: [item], name: `${stem}.desktop`, destination: source, error: null, pending: false, browsing: false, results: null });
  }
  const activateFileMenu = (action: "open" | "open-with" | "desktop-entry" | "preview" | "rename" | "batch-rename" | "move" | "trash" | "copy" | "cut-clipboard" | "copy-clipboard" | "copy-pane" | "move-pane" | "paste" | "duplicate" | "pin" | "unpin" | "refresh" | "new-folder" | "terminal" | "file-manager" | "compress" | "extract-all" | "organize" | "merge" | "undo-batch" | "tags") => {
    const current = fileMenu;
    if (!current || current.tabId !== tabWorkspaceRef.current.active || current.revision !== sessionRevisionRef.current || current.folderSnapshot !== folderRef.current || current.folderSnapshot !== folder) { closeFileMenu(); return; }
    if (current.scope === "canvas") {
      setFileMenu(null);
      if (action === "paste") { runClipboardAction("paste"); return; }
      if (nativeFileBatches && fileActions.renameMove && (action === "organize" || action === "undo-batch" && batchUndoId)) {
        batchOpenerRef.current = fileMenuOpenerRef.current;
        setBatchDialog({ mode: action === "organize" ? "organize" : "undo", tabId: current.tabId, folderPath: current.folderPath, items: [], undoId: batchUndoId ?? undefined });
        return;
      }
      if (action === "refresh") void navigateTab(current.tabId, { mode: "refresh", path: current.folderPath });
      else if (action === "new-folder" && folderRef.current?.path === current.folderPath) beginNewFolder();
      else if (action === "terminal" && externalTerminalAvailable && native || action === "file-manager" && nativeFileManager) {
        openExternalFolder(action, current.folderPath, message => {
          if (tabWorkspaceRef.current.active === current.tabId && folderRef.current === current.folderSnapshot) setExternalOpenError(message);
        });
      }
      else if (location?.path === current.folderPath && action === "pin") pinCurrent();
      else if (location?.path === current.folderPath && action === "unpin") removePin(current.folderPath);
      requestAnimationFrame(() => { if (tabWorkspaceRef.current.active === current.tabId && folderRef.current?.path === current.folderPath && (document.activeElement === document.body || document.activeElement === canvasRef.current)) canvasRef.current?.focus({ preventScroll: true }); });
      return;
    }
    if (current.paths.length !== selectionRef.current.length || current.paths.some((path, index) => path !== selectionRef.current[index])) { closeFileMenu(); return; }
    const live = current.paths.map(path => entryByPath.get(path)).filter((item): item is Entry => Boolean(item));
    if (live.length !== current.paths.length || live.some((item, index) => item.kind !== current.items[index].kind || !visible.some(entry => entry.path === item.path))) { closeFileMenu(); return; }
    const origin = fileMenuOpenerRef.current?.isConnected ? fileMenuOpenerRef.current : canvasRef.current;
    setFileMenu(null);
    const first = live[0];
    if (action === "cut-clipboard") runClipboardAction("cut", live);
    else if (action === "copy-clipboard") runClipboardAction("copy", live);
    else if ((action === "copy-pane" || action === "move-pane") && otherTransferPane) {
      const destination = otherTransferPane;
      requestAnimationFrame(() => {
        if (tabWorkspaceRef.current.active === current.tabId) offerPaneTransfer(action === "copy-pane" ? "copy" : "move",
          current.folderSnapshot, destination, live, getPrimaryTransferFolder, () => otherTransferRef.current, origin);
      });
    }
    else if (action === "tags") { beginTags(origin); }
    else if (action === "batch-rename" && nativeFileBatches && fileActions.renameMove && live.length > 1 && live.every(item => item.kind === "file")) {
      batchOpenerRef.current = origin;
      const paths = new Set(live.map(item => item.path));
      setBatchDialog({ mode: "rename", tabId: current.tabId, folderPath: current.folderPath, items: visible.filter(item => paths.has(item.path)) });
    }
    else if (action === "merge" && nativeFileBatches && fileActions.renameMove && canMerge(live)) {
      batchOpenerRef.current = origin;
      setBatchDialog({ mode: "merge", tabId: current.tabId, folderPath: current.folderPath, items: live });
    }
    else if (live.length === 1 && first.kind === "folder" && (action === "terminal" && externalTerminalAvailable && native || action === "file-manager" && nativeFileManager)) {
      openExternalFolder(action, first.path, message => {
        if (tabWorkspaceRef.current.active === current.tabId && folderRef.current === current.folderSnapshot) setExternalOpenError(message);
      });
      requestAnimationFrame(() => {
        if (tabWorkspaceRef.current.active === current.tabId && folderRef.current === current.folderSnapshot && document.activeElement === document.body) origin?.focus({ preventScroll: true });
      });
    }
    else if (action === "extract-all" && zipExtractAllAvailable && live.length === 1 && first.kind === "file" && first.name.toLowerCase().endsWith(".zip")) {
      zipOpenerRef.current = origin;
      setZipItem({ entry: first, extractAll: true });
    }
    else if (action === "compress" && canCreateZip && live.length > 0 && live.length <= 32 && live.every(item => item.kind === "file")) {
      zipCreateOpenerRef.current = origin;
      setZipCreate({ items: live, tabId: current.tabId, folderPath: current.folderPath });
    }
    else if (action === "desktop-entry" && live.length === 1) beginDesktopEntry(first, current.folderSnapshot, origin);
    else if (action === "open-with" && live.length === 1 && offersAppChooser(first)) openWith(first, origin);
    else if (action === "open" && current.items.length === 1 && first.kind === "folder") {
      void navigate(first.path).then(() => requestAnimationFrame(() => {
        if (tabWorkspaceRef.current.active === current.tabId && (document.activeElement === document.body || document.activeElement === canvasRef.current)) canvasRef.current?.focus({ preventScroll: true });
      }));
    }
    else if (action === "open" && current.items.length === 1) {
      openFile(first);
      if (zipBrowseAvailable && first.name.toLowerCase().endsWith(".zip")) zipOpenerRef.current = origin;
      else if (native) requestAnimationFrame(() => origin?.focus({ preventScroll: true }));
      else previewOpenerRef.current = origin;
    }
    else if (action === "preview" && current.items.length === 1) { showPreview(first); previewOpenerRef.current = origin; }
    else if (action === "move" && current.items.length > 1) { beginBatchAction("move"); actionOpenerRef.current = origin; }
    else if (action === "trash" && current.items.length > 1) { beginBatchAction("trash"); actionOpenerRef.current = origin; }
    else if (action === "pin" && current.items.length === 1 && first.kind === "folder") void pinFolder(first.path, current.tabId, current.folderSnapshot, current.revision);
    else if (action === "unpin" && current.items.length === 1 && first.kind === "folder") removePin(first.path);
    else if (action === "rename" || action === "move" || action === "trash" || action === "copy" || action === "duplicate") { beginAction(action, first); actionOpenerRef.current = origin; }
    if (action === "pin" || action === "unpin") requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active === current.tabId && folderRef.current === current.folderSnapshot && (document.activeElement === document.body || document.activeElement === canvasRef.current)) origin?.focus({ preventScroll: true });
    });
  };
  useEffect(() => { cancelInternalDrag(); }, [tabWorkspace.active, folder?.path, cancelInternalDrag]);
  const beginGesture = (event: React.PointerEvent<HTMLElement>, origin: DragOrigin, source: Folder, items: Entry[],
    current: InternalDrag["current"], activate?: () => void) => {
    if (!native || externalDragRunning.current || !event.isPrimary || event.button !== 0 || event.pointerType === "touch"
      || interactionBusyRef.current || marqueeBusyRef.current || dockBusyRef.current || paneOfferBusy.current || !items.length) return;
    const capture = event.currentTarget.closest<HTMLElement>(".app-shell");
    if (!capture || dragRef.current?.active) return;
    dragRef.current = { pointerId: event.pointerId, tabId: tabWorkspaceRef.current.active, folderPath: source.path,
      capture, opener: event.currentTarget, items, x: event.clientX, y: event.clientY, active: false, origin, current, activate };
  };
  const beginInternalDrag = (event: React.PointerEvent<HTMLButtonElement>, item: Entry) => {
    const source = getPrimaryTransferFolder();
    if (!source) return;
    const items = selectionRef.current.includes(item.path)
      ? selectionRef.current.map(path => source.entries.find(entry => entry.path === path)).filter((entry): entry is Entry => Boolean(entry))
      : [item];
    if (items.some(entry => entry.kind === "file" ? !fileActions.renameMove : entry.kind !== "folder" || !folderMoveAvailable)) return;
    beginGesture(event, "primary", source, items, getPrimaryTransferFolder, () => {
      if (!selectionRef.current.includes(item.path)) choose(item.path);
    });
  };
  const dragStillCurrent = (drag: InternalDrag) => {
    if (tabWorkspaceRef.current.active !== drag.tabId) return false;
    const current = drag.current();
    if (!current || current.path !== drag.folderPath) return false;
    if (drag.checked === current) return true;
    if (!transferContentsCurrent(drag.folderPath, drag.items, () => current)) return false;
    drag.checked = current;
    return true;
  };
  const moveDropTarget = (x: number, y: number, drag: InternalDrag): PaneTarget | null => {
    const hit = document.elementFromPoint(x, y)?.closest<HTMLElement>(
      ".side-folder-list, .file-item[data-path], .file-canvas, .place[data-drop-folder], .tree-row[data-tree-folder]");
    if (!hit || hit.closest("[hidden], [inert]")) return null;
    const paneTarget = (target: Folder | null, pane: "primary" | "other") => paneTransfersAvailable
      && target && target.path !== drag.folderPath && !drag.items.some(item => item.kind === "folder" && blockedFolderMove(item.path, target.path))
      ? { path: target.path, name: target.name, pane } : null;
    if (hit.classList.contains("side-folder-list")) {
      return drag.origin === "other" ? null : paneTarget(otherTransferRef.current, "other");
    }
    if (drag.origin !== "primary") {
      return hit.closest(".normal-file-view") ? paneTarget(getPrimaryTransferFolder(), "primary") : null;
    }
    const path = hit.dataset.dropFolder || hit.dataset.treeFolder || hit.dataset.path;
    if (!path || path === drag.folderPath || drag.items.some(item => item.kind === "folder" && blockedFolderMove(item.path, path))) return null;
    if (hit.classList.contains("file-item")) {
      const entry = folderRef.current?.entries.find(item => item.path === path && item.kind === "folder");
      return entry ? { path, name: entry.name } : null;
    }
    if (hit.classList.contains("tree-row")) return treeOpen ? { path, name: hit.dataset.treeName || "Folder" } : null;
    if (!sidebarOpen) return null;
    if (hit.dataset.dropKind === "pin") {
      const pin = pins.find(item => item.path === path && item.available);
      return pin ? { path, name: pin.label } : null;
    }
    const place = places.find(item => item.path === path);
    return place ? { path, name: place.name } : null;
  };
  const moveInternalDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    if (!(event.buttons & 1) || interactionBusyRef.current || !dragStillCurrent(drag)) { cancelInternalDrag(); return; }
    if (!drag.active && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 7) return;
    if (!drag.active) {
      if (!drag.capture.isConnected) { cancelInternalDrag(); return; }
      try { drag.capture.setPointerCapture(drag.pointerId); }
      catch { cancelInternalDrag(); return; }
      drag.active = true;
      suppressDragClickRef.current = true;
      drag.activate?.();
    }
    event.preventDefault();
    const outsideWindow = event.clientX < 0 || event.clientY < 0 ||
      event.clientX >= window.innerWidth || event.clientY >= window.innerHeight;
    if (outsideWindow && (windowsNative || linuxNative) && event.pointerType === "mouse") {
      // A native handoff remains copy-only and never falls back to an internal move.
      externalDragRunning.current = true;
      cancelInternalDrag();
      if (!dragStillCurrent(drag)) {
        externalDragRunning.current = false;
        setExternalOpenError("The selection changed. Try dragging again.");
        return;
      }
      setExternalOpenError(null);
      void invoke("start_external_drag", { paths: drag.items.map(item => item.path) }).catch(cause => {
        if (dragStillCurrent(drag)) setExternalOpenError(String(cause));
      }).finally(() => { externalDragRunning.current = false; });
      return;
    }
    const target = moveDropTarget(event.clientX, event.clientY, drag);
    setDragFeedback({ x: Math.max(8, Math.min(event.clientX + 14, window.innerWidth - 288)), y: Math.max(8, Math.min(event.clientY + 18, window.innerHeight - 72)),
      count: drag.items.length, name: drag.items[0].name, icon: fileIcon(drag.items[0]),
      targetPath: target?.path || null, targetName: target?.name || null, pane: target?.pane,
      mode: target?.pane && (event.ctrlKey || event.metaKey) ? "copy" : "move" });
  };
  const endInternalDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) return;
    const target = drag.active && !interactionBusyRef.current ? moveDropTarget(event.clientX, event.clientY, drag) : null;
    const source = drag.current();
    const sourceStillValid = dragStillCurrent(drag);
    if (drag.active) event.preventDefault();
    cancelInternalDrag();
    if (!target || !source || !sourceStillValid) return;
    if (target.pane) {
      const destinationCurrent = target.pane === "primary" ? getPrimaryTransferFolder : () => otherTransferRef.current;
      offerPaneTransfer(event.ctrlKey || event.metaKey ? "copy" : "move", source, target, drag.items,
        drag.current, destinationCurrent, drag.opener);
      return;
    }
    const targetPath = target.path;
    actionOpenerRef.current = drag.opener.isConnected ? drag.opener : canvasRef.current;
    setActionDialog({ kind: "move", item: drag.items[0], items: drag.items, name: drag.items.length === 1 ? drag.items[0].name : "", destination: null, error: null, pending: false, browsing: true, results: null });
    const id = ++actionBrowseRequestId.current;
    const originRevision = sessionRevisionRef.current;
    void resolveLocation(drag.folderPath, targetPath).then(target => {
      if (target.path !== targetPath || sessionRevisionRef.current !== originRevision || tabWorkspaceRef.current.active !== drag.tabId || folderRef.current?.path !== drag.folderPath) throw new Error("Move destination is no longer available.");
      return invoke<Folder>("list_folder", { path: target.path });
    }).then(next => {
      if (next.path !== targetPath || sessionRevisionRef.current !== originRevision || tabWorkspaceRef.current.active !== drag.tabId || folderRef.current?.path !== drag.folderPath) throw new Error("Move destination changed. Choose it again.");
      if (id === actionBrowseRequestId.current) setActionDialog(current => current?.kind === "move" ? { ...current, destination: next, browsing: false } : current);
    }).catch(cause => {
      if (id === actionBrowseRequestId.current) setActionDialog(current => current?.kind === "move" ? { ...current, browsing: false, error: String(cause) } : current);
    });
  };
  const browseMoveFolder = useCallback((path: string) => {
    const id = ++actionBrowseRequestId.current;
    setActionDialog(current => current ? {
      ...current, browsing: true, error: null,
      destinationDraft: (windowsNative || linuxNative) && (current.kind === "move" || current.kind === "desktop-entry") ? path : undefined,
    } : null);
    void invoke<Folder>("list_folder", { path }).then(next => {
      if (id === actionBrowseRequestId.current) setActionDialog(current => current ? {
        ...current, destination: next, destinationDraft: undefined, browsing: false,
      } : null);
    }).catch(cause => {
      if (id === actionBrowseRequestId.current) setActionDialog(current => current ? { ...current, browsing: false, error: String(cause) } : null);
    });
  }, [windowsNative, linuxNative]);
  const checkedMoveSource = linuxNative && actionDialog?.kind === "move" ? actionDialog.item.path : undefined;
  const checkedMoveTarget = linuxNative && actionDialog?.kind === "move" ? actionDialog.destination?.path : undefined;
  const [mountReview, setMountReview] = useState<{ source: string; target: string; cross?: boolean; error?: string } | null>(null);
  const currentMountReview = mountReview?.source === checkedMoveSource && mountReview?.target === checkedMoveTarget ? mountReview : null;
  const checkingMoveMount = Boolean(checkedMoveSource && checkedMoveTarget && !currentMountReview);
  useEffect(() => {
    setMountReview(null);
    if (!checkedMoveSource || !checkedMoveTarget) return;
    let active = true;
    const source = checkedMoveSource, target = checkedMoveTarget;
    void invoke<boolean>("linux_move_mounts_differ", { path: source, targetFolder: target }).then(cross => {
      if (active) setMountReview({ source, target, cross });
    }).catch(error => {
      if (active) setMountReview({ source, target, error: String(error) });
    });
    return () => { active = false; };
  }, [checkedMoveSource, checkedMoveTarget]);
  function requestCrossDriveCancellation(run: CrossDriveRun) {
    const id = run.operationId;
    if (!id || run.cancelSent) return;
    run.cancelSent = true;
    void invoke<boolean>("cancel_cross_drive_move", { operationId: id }).then(accepted => {
      // A request just before registration can miss; retry on the next progress event.
      if (!accepted && run.operationId === id) run.cancelSent = false;
    }).catch(() => {
      if (run.operationId === id) run.cancelSent = false;
    });
  }
  function stopCrossDrive() {
    const run = crossDriveRun.current;
    if (!run || run.stopping) return;
    run.stopping = true;
    setCrossDriveView(current => current && { ...current, stopping: true });
    requestCrossDriveCancellation(run);
  }
  const submitAction = useCallback(async () => {
    if (crossDriveRun.current || !actionDialog || actionDialog.pending || actionDialog.browsing || actionDialog.destinationDraft !== undefined) return;
    const originTabId = tabWorkspaceRef.current.active;
    const { kind, item, items, name, destination, trashReview } = actionDialog;
    if (kind === "desktop-entry") {
      if (!destination || !name.trim() || !offersDesktopEntry(item)) return;
      setActionDialog(current => current ? { ...current, pending: true, error: null } : null);
      try {
        await invoke<string>("create_appimage_desktop", { path: item.path, targetFolder: destination.path, newName: name });
      } catch (cause) {
        setActionDialog(current => current?.kind === "desktop-entry" ? { ...current, pending: false, error: String(cause) } : current);
        return;
      }
      closeAction();
      if (folderRef.current?.path === destination.path) void navigateTab(originTabId, { mode: "refresh", path: destination.path });
      if (otherTransferRef.current?.path === destination.path) setRefreshOtherPane(version => version + 1);
      setClipboardStatus("Desktop entry created.");
      return;
    }
    if (kind === "trash" && windowsNative && !trashReview) return;
    const putInTrash = (source: Entry, index: number) => {
      if (!windowsNative) return invoke<void>("trash_file", { path: source.path });
      const identity = trashReview?.[index];
      if (!identity || typeof identity === "string") throw new Error(identity || "The selected item could not be checked");
      return invoke<void>("trash_file", { path: source.path, identity });
    };
    if (kind === "rename" && !name.trim()) { setActionDialog(current => current ? { ...current, error: "Enter a file name." } : null); return; }
    if (kind === "rename" && name === item.name) { closeAction(); return; }
    if (kind === "move" && (!destination || destination.path === folderRef.current?.path || items.some(entry => entry.kind === "folder" && (!folderMoveAvailable || blockedFolderMove(entry.path, destination!.path))))) return;
    if (kind === "copy" && (!destination || !name.trim())) return;
    if (kind === "move" && items.length === 1 && (!name.trim() || destinationHasName(destination, name))) return;
    if (kind === "move" && linuxNative && currentMountReview?.cross === undefined) return;
    const crossDrive = kind === "move" && destination && (windowsNative
      ? driveOf(item.path) !== driveOf(destination.path) : currentMountReview?.cross === true);
    setActionDialog(current => current ? { ...current, pending: true, error: null } : null);
    if (crossDrive && destination) {
      const run: CrossDriveRun = { operationId: null, stopping: false, cancelSent: false };
      crossDriveRun.current = run;
      const results: ActionResult[] = [];
      const history: OperationItem[] = [];
      let unsubscribe: (() => void) | undefined;
      setCrossDriveView({ name: item.name, index: 1, total: items.length, stopping: false });
      try {
        unsubscribe = await listen<CrossDriveProgress>("wanderer:cross-drive-move-progress", ({ payload }) => {
          if (payload.operationId !== run.operationId) return;
          setCrossDriveView(current => current && { ...current, progress: payload });
          if (run.stopping && payload.phase !== "publishing") requestCrossDriveCancellation(run);
        });
        for (const [index, source] of items.entries()) {
          if (run.stopping) {
            results.push({ name: source.name, ok: false, message: "Not started" });
            history.push({ name: source.name, from: source.path, status: "notStarted" });
            continue;
          }
          const operationId = newTagId();
          run.operationId = operationId;
          run.cancelSent = false;
          setCrossDriveView({ name: source.name, index: index + 1, total: items.length, stopping: false });
          try {
            const tags = nativeTags ? moveTagIdentities(source.path, source.kind === "folder") : [];
            const moved = await invoke<CrossDriveOutcome>(source.kind === "folder" ? "move_folder_across_drives" : "move_file_across_drives", {
              path: source.path, targetFolder: destination.path, name: items.length > 1 ? source.name : name, operationId, tags,
            });
            let tagWarning: string | undefined;
            if (moved.status === "moved_recoverable" && moved.tagRelocations?.length) {
              try { await noteCrossDriveTags(moved.tagRelocations); }
              catch { tagWarning = "Tags could not be saved"; }
            }
            const detail = [moved.warning, tagWarning, `Destination: ${displayPath(moved.destinationPath)}`,
              moved.recoveryPath && `Recovery: ${displayPath(moved.recoveryPath)}`].filter(Boolean).join(" · ");
            results.push({ name: source.name, ok: moved.status === "moved_recoverable", message: detail });
            history.push({ name: source.name, from: source.path, to: moved.destinationPath,
              status: moved.status === "moved_recoverable" ? "completed" : "review", detail });
          } catch (cause) {
            results.push({ name: source.name, ok: false, message: String(cause) });
            history.push({ name: source.name, from: source.path, status: "unverified", detail: String(cause) });
          } finally {
            run.operationId = null;
          }
        }
        setActionDialog(current => current ? { ...current, pending: false, results } : null);
        const activeFolder = folderRef.current;
        if (activeFolder && tabWorkspaceRef.current.active === originTabId) {
          const retained = items.filter((_, index) => !results[index]?.ok).map(source => source.path);
          selectPaths(retained, retained[0] || null, retained[0] || null);
          void navigateTab(originTabId, { mode: "refresh", path: activeFolder.path });
        }
      } catch (cause) {
        setActionDialog(current => current ? { ...current, pending: false, error: String(cause) } : null);
      } finally {
        addOperation("move", history, destination.path);
        unsubscribe?.();
        crossDriveRun.current = null;
        setCrossDriveView(null);
      }
      return;
    }
    if (items.length > 1) {
      const results: ActionResult[] = [];
      const history: OperationItem[] = [];
      for (const [index, source] of items.entries()) {
        let output: string | undefined;
        try {
          if (kind === "move") {
            output = await invoke<string>(source.kind === "folder" ? "move_folder" : "move_file", { path: source.path, targetFolder: destination?.path });
            if (nativeTags) {
              const tracking = noteTaggedMove(source.path, output, source.kind === "folder");
              if (linuxNative) await tracking;
            }
          }
          else await putInTrash(source, index);
          results.push({ name: source.name, ok: true, message: kind === "move" ? "Moved" : `In ${trashName}` });
          history.push({ name: source.name, from: source.path, to: output, status: "completed" });
        } catch (cause) {
          results.push({ name: source.name, ok: false, message: String(cause) });
          history.push({ name: source.name, from: source.path, to: output, status: output ? "completed" : "unverified", detail: String(cause) });
        }
        setActionDialog(current => current ? { ...current, results: [...results] } : null);
      }
      const currentFolder = folderRef.current;
      if (currentFolder) {
        try {
          const next = await invoke<Folder>("list_folder", { path: currentFolder.path });
          if (tabWorkspaceRef.current.active === originTabId && folderRef.current?.path === currentFolder.path) { folderRef.current = next; setFolder(next); }
        } catch { if (tabWorkspaceRef.current.active === originTabId) setError("The file actions completed, but this folder could not refresh."); }
      }
      addOperation(kind, history, destination?.path);
      const failed = items.filter((_, index) => !results[index].ok).map(source => source.path);
      if (tabWorkspaceRef.current.active === originTabId) selectPaths(failed, failed[0] || null, failed[0] || null);
      setActionDialog(current => current ? { ...current, pending: false, results } : null);
      return;
    }
    let resultingPath: string | null = null;
    try {
      if (kind === "rename") resultingPath = await invoke<string>("rename_file", { path: item.path, newName: name });
      else if (kind === "move") {
        const sourceFolder = folderRef.current?.path;
        let reviewedMove = false;
        if (nativeFileBatches && item.kind === "file" && name === item.name && sourceFolder && destination) {
          const request: BatchRequest = {
            mode: "move", scopePath: sourceFolder, selectedPaths: [],
            destinations: [{ kind: "existing", id: "move", path: destination.path }],
            moves: [{ sourcePath: item.path, destinationId: "move", directory: false }],
          };
          // The prepare command only reads the source and destination. Existing
          // Move remains available when the volume cannot provide an Undo receipt.
          const plan = await invoke<PreparedBatch>("prepare_file_batch", { request }).catch(() => null);
          if (tabWorkspaceRef.current.active !== originTabId || folderRef.current?.path !== sourceFolder) {
            throw new Error("The current folder changed. Review the move again.");
          }
          if (plan) {
            let batch: BatchResult;
            try {
              setActivityRetry(null);
              batch = await invoke<BatchResult>("execute_file_batch", { planId: plan.planId });
            } catch (cause) {
              setBatchUndoId(null);
              addOperation("move", [{ name: item.name, from: item.path, status: "unverified", detail: String(cause) }], destination.path);
              setActionDialog(current => current ? { ...current, pending: false, results: [{
                name: item.name, ok: false,
                message: `Move not verified. Check ${displayPath(sourceFolder)} and ${displayPath(destination.path)}.`,
              }] } : null);
              void navigateTab(originTabId, { mode: "refresh", path: sourceFolder });
              return;
            }
            if (!batch.moveNotStarted) {
              reviewedMove = true;
              setBatchUndoId(batch.undoId);
              const entry = batch.items[0];
              if (entry?.status !== "moved" || !entry.destinationPath) {
                if (!entry || entry.status === "unverified" || entry.status === "moved") {
                  addOperation("move", [{ name: item.name, from: item.path, to: entry?.destinationPath ?? undefined, status: "unverified", detail: entry?.message ?? batch.warning ?? undefined }], destination.path);
                  setActionDialog(current => current ? { ...current, pending: false, results: [{
                    name: item.name, ok: false,
                    message: `Location not verified. From: ${displayPath(entry?.sourcePath ?? item.path)} · Expected at: ${displayPath(entry?.destinationPath ?? destination.path)}`,
                  }], error: batch.warning } : null);
                  void navigateTab(originTabId, { mode: "refresh", path: sourceFolder });
                  return;
                }
                throw new Error(entry?.message ?? batch.warning ?? "The move did not complete.");
              }
              resultingPath = entry.destinationPath;
              if (batch.warning) {
                addOperation("move", [{ name: item.name, from: item.path, to: resultingPath, status: "completed", detail: batch.warning }], destination.path);
                if (nativeTags) {
                  const tracking = noteTaggedMove(item.path, resultingPath, false);
                  try { if (linuxNative) await tracking; } catch { /* The confirmed move still stands. */ }
                }
                setActionDialog(current => current ? { ...current, pending: false, results: [{
                  name: item.name, ok: true, message: "Moved. Undo isn’t available.",
                }], error: batch.warning } : null);
                void navigateTab(originTabId, { mode: "refresh", path: sourceFolder });
                return;
              }
            }
          }
        }
        if (!reviewedMove) {
          resultingPath = await invoke<string>(item.kind === "folder" ? "move_folder" : "move_file", {
            path: item.path, targetFolder: destination?.path, newName: name === item.name ? undefined : name,
          });
          setBatchUndoId(null);
        }
      }
      else if (kind === "copy") resultingPath = await invoke<string>("copy_file", { path: item.path, targetFolder: destination?.path, newName: name });
      else if (kind === "duplicate") resultingPath = await invoke<string>("duplicate_file", { path: item.path });
      else await putInTrash(item, 0);
    } catch (cause) {
      addOperation(kind, [{ name: item.name, from: item.path, status: "unverified", detail: String(cause) }], destination?.path);
      setActionDialog(current => current ? { ...current, pending: false, error: String(cause) } : null);
      return;
    }
    addOperation(kind, [{ name: item.name, from: item.path, to: resultingPath ?? undefined, status: "completed" }], destination?.path);
    if (nativeTags && resultingPath && (kind === "rename" || kind === "move")) {
      const tracking = noteTaggedMove(item.path, resultingPath, item.kind === "folder");
      if (linuxNative) await tracking;
    }
    closeAction();
    const currentFolder = folderRef.current;
    if (!currentFolder) return;
    const [started, refreshToken] = beginRead(tabWorkspaceRef.current, originTabId, { mode: "refresh", path: currentFolder.path });
    if (!refreshToken) return;
    commitTabs(started);
    try {
      const next = await invoke<Folder>("list_folder", { path: currentFolder.path });
      const current = tabWorkspaceRef.current;
      const finished = finishRead(current, refreshToken, { folder: next });
      if (finished === current) return;
      commitTabs(finished);
      const keep = resultingPath && next.entries.some(entry => entry.path === resultingPath) ? resultingPath : "";
      if (finished.active !== originTabId) {
        const saved = tabUiRef.current.get(originTabId);
        tabUiRef.current.set(originTabId, { selection: keep ? [keep] : [], focusPath: keep || null, anchor: keep || null, query: saved?.query || "", types: saved?.types, scroll: saved?.scroll || 0, sort: saved?.sort || defaultSort });
        return;
      }
      if (folderRef.current?.path !== currentFolder.path) return;
      folderRef.current = next;
      setFolder(next);
      choose(keep);
      requestAnimationFrame(() => {
        if (tabWorkspaceRef.current.active !== originTabId || ![document.body, canvasRef.current].includes(document.activeElement as HTMLElement) && !canvasRef.current?.contains(document.activeElement)) return;
        const selectedButton = Array.from(canvasRef.current?.querySelectorAll<HTMLButtonElement>(".file-item") || [])
          .find(button => button.dataset.path === keep);
        (selectedButton || canvasRef.current)?.focus();
      });
    } catch {
      const current = tabWorkspaceRef.current;
      const finished = finishRead(current, refreshToken, { error: "The file action completed, but this folder could not refresh." });
      if (finished === current) return;
      commitTabs(finished);
      if (finished.active === originTabId) { choose(""); setError("The file action completed, but this folder could not refresh."); }
      else {
        const saved = tabUiRef.current.get(originTabId);
        tabUiRef.current.set(originTabId, { selection: [], focusPath: null, anchor: null, query: saved?.query || "", types: saved?.types, scroll: saved?.scroll || 0, sort: saved?.sort || defaultSort });
      }
    }
  }, [actionDialog, addOperation, choose, closeAction, selectPaths, commitTabs, folderMoveAvailable, navigateTab, noteTaggedMove, currentMountReview, moveTagIdentities, noteCrossDriveTags, setBatchUndoId, setActivityRetry]);

  useEffect(() => {
    if (newFolderDialog) requestAnimationFrame(() => newFolderDialogRef.current?.querySelector<HTMLInputElement>(".action-input")?.focus());
  }, [Boolean(newFolderDialog)]);
  useLayoutEffect(() => {
    const cursor = previewCursorRef.current;
    if (cursor && !previewContextCurrent(cursor)) closePreview();
  }, [tabWorkspace.active, folder?.path, closePreview, previewContextCurrent]);
  useLayoutEffect(() => {
    const panel = previewDialogRef.current;
    if (!previewCursorRef.current || !panel) return;
    const cancelEntrance = animatePreviewEntrance(panel, previewEntranceRef.current);
    panel.querySelector<HTMLButtonElement>(".preview-close")?.focus({ preventScroll: true });
    return cancelEntrance;
  }, [Boolean(quickPreview)]);
  useLayoutEffect(() => {
    const dialog = previewDialogRef.current;
    dialog?.querySelector(".quick-preview-content")?.scrollTo(0, 0);
    if (dialog && !dialog.contains(document.activeElement)) {
      dialog.querySelector<HTMLButtonElement>(".preview-close")?.focus({ preventScroll: true });
    }
  }, [quickPreview?.item.path]);
  useEffect(() => {
    if (actionDialog?.kind !== "rename") return;
    const resize = () => setRenameLayoutTick(tick => tick + 1);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, [actionDialog?.kind]);
  useLayoutEffect(() => {
    if (actionDialog?.kind !== "rename") return;
    const canvas = canvasRef.current;
    const layer = renameLayerRef.current;
    const input = renameInputRef.current;
    if (!canvas || !layer || !input) return;
    const index = visible.findIndex(item => item.path === actionDialog.item.path);
    if (index < 0) { actionOpenerRef.current = canvas; closeAction(); return; }
    const row = Array.from(canvas.querySelectorAll<HTMLElement>(".file-item")).find(item => item.dataset.path === actionDialog.item.path);
    if (!row) {
      if (renameFocusedRef.current) { actionOpenerRef.current = canvas; closeAction(); return; }
      const top = Math.floor(index / columns) * rowHeight + (view === "list" ? 36 : 0);
      canvas.scrollTop = Math.max(0, top - 36);
      setCanvasMetrics(current => current.scroll === canvas.scrollTop ? current : { ...current, scroll: canvas.scrollTop });
      return;
    }
    const name = row.querySelector<HTMLElement>(".file-name");
    if (!name) return;
    const bounds = name.getBoundingClientRect();
    const viewport = canvas.getBoundingClientRect();
    if (!renameFocusedRef.current && (bounds.bottom < viewport.top || bounds.top > viewport.bottom)) {
      canvas.scrollTop = Math.max(0, Math.floor(index / columns) * rowHeight + (view === "list" ? 36 : 0) - 36);
      setCanvasMetrics(current => current.scroll === canvas.scrollTop ? current : { ...current, scroll: canvas.scrollTop });
      return;
    }
    if (renameFocusedRef.current && (bounds.bottom < viewport.top || bounds.top > viewport.bottom)) {
      actionOpenerRef.current = canvas; closeAction(); return;
    }
    layer.style.left = `${bounds.left}px`;
    layer.style.top = `${bounds.top + (bounds.height - input.offsetHeight) / 2}px`;
    layer.style.width = `${bounds.width}px`;
    layer.style.visibility = "visible";
    if (!renameFocusedRef.current) {
      renameFocusedRef.current = true;
      input.focus({ preventScroll: true });
      input.select();
    }
  }, [actionDialog?.kind, actionDialog?.item.path, canvasMetrics.scroll, canvasMetrics.height, virtualWindow, view, columns, rowHeight, visible, renameLayoutTick, closeAction]);
  useEffect(() => {
    if (actionDialog && actionDialog.kind !== "rename") requestAnimationFrame(() => (actionDialogRef.current?.querySelector<HTMLElement>(".action-initial-focus") || actionDialogRef.current?.querySelector<HTMLElement>("button"))?.focus());
  }, [actionDialog?.kind]);
  const crossDriveActive = crossDriveView !== null;
  useEffect(() => {
    if (crossDriveActive) actionDialogRef.current?.querySelector<HTMLButtonElement>(".action-cancel")?.focus({ preventScroll: true });
  }, [crossDriveActive]);
  useEffect(() => {
    if (actionDialog?.results && !actionDialog.pending) requestAnimationFrame(() => actionDialogRef.current?.querySelector<HTMLButtonElement>(".action-cancel")?.focus());
  }, [actionDialog?.results?.length, actionDialog?.pending]);

  const hideTerminal = useCallback(() => {
    setTerminalState("hidden");
    requestAnimationFrame(() => {
      if (!document.querySelector('.terminal-slot[data-open="true"]')) terminalButtonRef.current?.focus();
    });
  }, []);
  const endTerminal = useCallback(() => {
    setTerminalState("closed");
    requestAnimationFrame(() => {
      if (!document.querySelector('.terminal-slot[data-open="true"]')) terminalButtonRef.current?.focus();
    });
  }, []);
  const closeSystemSearch = useCallback((restore = true) => {
    ++systemSearchEpoch.current;
    const opener = folderSearchRef.current ? subfolderSearchButton : systemSearchButton;
    folderSearchRef.current = null;
    setFolderSearchContext(null);
    setSystemSearchOpen(false);
    if (restore) requestAnimationFrame(() => opener.current?.focus({ preventScroll: true }));
  }, []);
  const openSubfolderSearch = () => {
    const current = folderRef.current;
    if (!current || systemSearchOpen) return;
    closePath(false);
    const context = { tabId: tabWorkspaceRef.current.active, path: current.path, name: current.name, revision: sessionRevisionRef.current };
    folderSearchRef.current = context;
    setFolderSearchContext(context);
    setSystemSearchOpen(true);
  };
  useEffect(() => {
    if (folderSearchContext && (folderSearchContext.tabId !== tabWorkspace.active || folderSearchContext.path !== folder?.path)) {
      closeSystemSearch(false);
    }
  }, [folderSearchContext, tabWorkspace.active, folder?.path, closeSystemSearch]);
  const revealSubfolderResult = async (hit: FolderSearchHit) => {
    const context = folderSearchRef.current;
    if (!context) return;
    const unchanged = () => folderSearchRef.current === context && tabWorkspaceRef.current.active === context.tabId &&
      folderRef.current?.path === context.path && sessionRevisionRef.current === context.revision;
    if (!unchanged()) throw new Error("This search folder changed. Start a new search.");
    // Reveal only: list the checked parent and select the name if it still
    // exists. Do not launch the hit or pass it to a file action.
    const next = await invoke<Folder>("list_folder", { path: hit.parent })
      .catch(() => { throw new Error("This search result is no longer available."); });
    if (!unchanged()) return;
    const match = next.path === hit.parent && next.entries.find(item => item.path === hit.path &&
      item.kind === (hit.directory ? "folder" : "file"));
    if (!match) throw new Error("This search result is no longer available.");
    if (match.hidden && !showHidden) throw new Error("Turn on hidden files before showing this result.");
    ++sessionRevisionRef.current;
    closeSystemSearch(false);
    commitPreparedFolder(context.tabId, next, true);
    choose(match.path);
    requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active !== context.tabId || folderRef.current !== next) return;
      canvasRef.current?.focus({ preventScroll: true });
      const index = visibleRef.current.findIndex(item => item.path === match.path);
      if (index >= 0) focusIndexRef.current(index);
    });
  };
  const revealSearchResult = async (hit: SystemSearchHit) => {
    const tab = tabWorkspaceRef.current.active;
    const epoch = ++systemSearchEpoch.current;
    const generation = ++sessionRevisionRef.current;
    const resolved = await invoke<{ folder: Folder; selected: string | null }>(linuxNative ? "reveal_system_search_item" : "reveal_tag_item", { identity: hit.identity })
      .catch(() => { throw new Error("This search result is no longer available."); });
    if (systemSearchEpoch.current !== epoch || tabWorkspaceRef.current.active !== tab || sessionRevisionRef.current !== generation) return;
    const match = resolved.folder.entries.find(entry => entry.path === resolved.selected && entry.kind === hit.kind);
    if (!match) throw new Error("This search result is no longer available.");
    if (match.hidden && !showHidden) throw new Error("Turn on hidden files before showing this result.");
    closeTagView(false);
    closeSystemSearch(false);
    commitPreparedFolder(tab, resolved.folder, true);
    choose(match.path);
    requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active !== tab || folderRef.current !== resolved.folder) return;
      canvasRef.current?.focus({ preventScroll: true });
      const index = visibleRef.current.findIndex(item => item.path === match.path);
      if (index >= 0) focusIndexRef.current(index);
    });
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || systemSearchOpen || externalDropOpen || batchDialog || tagDialog
        || sidebarFolderMenu || comparison || historyOpen
        || document.activeElement?.closest("#terminal-dock, #other-folder-pane, .folder-composition > .dock-divider, .dock-placement-menu, .pane-transfer-menu")) return;
      if (editorItem || zipCreate) return;
      if (zipItem) { if (event.key === "Escape") { event.preventDefault(); setZipItem(null); requestAnimationFrame(() => (zipOpenerRef.current?.isConnected ? zipOpenerRef.current : canvasRef.current)?.focus()); } return; }
      if (dragRef.current) return;
      const typing = shortcutEditingTarget(event.target);
      const action = typing ? undefined : shortcutActionFor(event, shortcutOverrides, macShortcuts);
      const tabShortcut = action === "newTab" || action === "closeTab" || action === "nextTab" || action === "previousTab";
      if (fileMenu && !tabShortcut) { if (event.key === "Escape") { event.preventDefault(); closeFileMenu(); } return; }
      if (fileMenu) setFileMenu(null);
      if (actionDialog) { if (event.key === "Escape" && !actionDialog.pending) { event.preventDefault(); closeAction(); } return; }
      if (newFolderDialog) { if (event.key === "Escape" && !newFolderDialog.pending) { event.preventDefault(); closeNewFolder(); } return; }
      if (quickPreview) {
        if (event.key === "Escape") {
          event.preventDefault();
          if (editingPhoto) endPhotoEdit(); else closePreview();
        }
        return;
      }
      if (settingsOpen && settingsDialogRef.current?.querySelector(".shortcut-recorder")) return;
      if (action === "settings") {
        event.preventDefault();
        if (!event.repeat) { if (settingsOpen) closeSettings(); else setSettingsOpen(true); }
        return;
      }
      if (settingsOpen) { if (event.key === "Escape") { event.preventDefault(); closeSettings(); } return; }
      if (activeTag && (event.key === "Escape" || action === "back" || action === "parent")) {
        event.preventDefault();
        if (!event.repeat) closeTagView();
        return;
      }
      if (activeTag && (action === "path" || action === "find" || action === "list" || action === "grid"
        || action === "forward" || action === "newFolder")) { event.preventDefault(); return; }
      if (pathEditing) { if (event.key === "Escape") { event.preventDefault(); closePath(); } return; }
      if (event.key === "Escape") {
        if (document.activeElement === searchRef.current) { setQuery(""); choose(""); canvasRef.current?.focus(); }
        else if (!typing) choose("");
        return;
      }
      if (!action || action === "terminal" || action === "systemSearch" && !indexedSearch) return;
      event.preventDefault();
      if (event.repeat) return;
      switch (action) {
        case "systemSearch": closePath(false); setSystemSearchOpen(true); break;
        case "path": editPath(); break;
        case "newTab": newTab(); break;
        case "newFolder": beginNewFolder(); break;
        case "closeTab": removeTab(tabWorkspaceRef.current.active); break;
        case "nextTab": case "previousTab": {
          const tabs = tabWorkspaceRef.current.tabs;
          const index = tabs.findIndex(tab => tab.id === tabWorkspaceRef.current.active);
          switchTab(tabs[(index + (action === "nextTab" ? 1 : -1) + tabs.length) % tabs.length].id);
          break;
        }
        case "find": searchRef.current?.focus(); searchRef.current?.select(); break;
        case "sidebar": toggleSidebar(); break;
        case "details": toggleInspector(); break;
        case "list": setView("list"); break;
        case "grid": setView("grid"); break;
        case "back": goHistory(-1); break;
        case "forward": goHistory(1); break;
        case "parent": goUp(); break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [shortcutOverrides, goHistory, goUp, choose, settingsOpen, closeSettings, quickPreview, closePreview, editingPhoto,
    endPhotoEdit, actionDialog, closeAction, newFolderDialog, closeNewFolder, beginNewFolder, pathEditing, closePath,
    editPath, newTab, removeTab, switchTab, toggleSidebar, toggleInspector, fileMenu, closeFileMenu, sidebarFolderMenu,
    zipItem, zipCreate, editorItem, externalDropOpen, batchDialog, tagDialog, activeTag, closeTagView, systemSearchOpen,
    comparison, historyOpen, indexedSearch]);
  useEffect(() => {
    if (!terminalAvailable) return;
    const toggle = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || shortcutActionFor(event, shortcutOverrides, macShortcuts) !== "terminal") return;
      // xterm consumes its own key events. Only the chosen terminal toggle
      // bypasses it; other editing fields and modals keep their input.
      if (shortcutEditingTarget(event.target) && !(event.target instanceof Element && event.target.closest("#terminal-dock"))) return;
      if (systemSearchOpen || externalDropOpen || batchDialog || tagDialog || settingsOpen || quickPreview || actionDialog
        || newFolderDialog || editorItem || zipItem || zipCreate || fileMenu || sidebarFolderMenu || pathEditing || comparison || historyOpen) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.repeat) return;
      if (terminalOpen) hideTerminal(); else showTerminal();
    };
    window.addEventListener("keydown", toggle, true);
    return () => window.removeEventListener("keydown", toggle, true);
  }, [shortcutOverrides, terminalAvailable, terminalOpen, hideTerminal, showTerminal, settingsOpen, quickPreview, actionDialog,
    newFolderDialog, editorItem, zipItem, zipCreate, fileMenu, sidebarFolderMenu, pathEditing, externalDropOpen, batchDialog,
    tagDialog, systemSearchOpen, comparison, historyOpen]);

  const onSettingsKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Tab") return;
    const focusable = Array.from(settingsDialogRef.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), summary") || [])
      .filter(element => element.getClientRects().length > 0 && !element.closest("[inert]"));
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
  };

  const focusVisibleIndex = (index: number) => {
    const canvas = canvasRef.current;
    const path = visible[index]?.path;
    if (!canvas || !path) return;
    if (virtualized) {
      pendingRowFocusRef.current = { tabId: tabWorkspaceRef.current.active, path };
      const top = Math.floor(index / columns) * rowHeight + (view === "list" ? 36 : 0);
      if (top < canvas.scrollTop + 36) canvas.scrollTop = Math.max(0, top - 36);
      else if (top + rowHeight > canvas.scrollTop + canvas.clientHeight) canvas.scrollTop = top + rowHeight - canvas.clientHeight;
      setCanvasMetrics(current => ({ ...current, scroll: canvas.scrollTop }));
    }
    const row = Array.from(canvas.querySelectorAll<HTMLButtonElement>(".file-item")).find(item => item.dataset.path === path);
    if (row) { pendingRowFocusRef.current = null; row.focus({ preventScroll: virtualized }); }
  };
  focusIndexRef.current = focusVisibleIndex;
  const onCanvasScroll = (event: React.UIEvent<HTMLDivElement>) => {
    const canvas = event.currentTarget;
    const scroll = canvas.scrollTop;
    if (virtualized && !pendingRowFocusRef.current && document.activeElement?.classList.contains("file-item")) {
      const index = Number((document.activeElement as HTMLElement).dataset.fileIndex);
      const firstRow = Math.max(0, Math.floor(Math.max(0, scroll - (view === "list" ? 36 : 0)) / rowHeight) - 5);
      const first = firstRow * columns;
      const last = (firstRow + Math.ceil(canvas.clientHeight / rowHeight) + 12) * columns;
      if (index < first || index >= last) canvas.focus({ preventScroll: true });
    }
    setCanvasMetrics(current => current.scroll === scroll ? current : { ...current, scroll });
  };
  const onCanvasKey = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.target instanceof HTMLInputElement || event.nativeEvent.isComposing) return;
    if (desktopClipboard && !event.shiftKey && !event.altKey && (event.ctrlKey || event.metaKey)) {
      switch (event.key.toLowerCase()) {
        case "x":
        case "c":
          if (canTrash(selectedEntries)) {
            event.preventDefault();
            if (!event.repeat) runClipboardAction(event.key.toLowerCase() === "x" ? "cut" : "copy", selectedEntries);
            return;
          }
          break;
        case "v":
          event.preventDefault(); if (!event.repeat) runClipboardAction("paste"); return;
      }
    }
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      const item = visible.find(entry => entry.path === selectedRef.current);
      event.preventDefault();
      if (item) {
        const row = Array.from(canvasRef.current?.querySelectorAll<HTMLElement>(".file-item") || []).find(entry => entry.dataset.path === item.path);
        const source = row || canvasRef.current!;
        const rect = source.getBoundingClientRect();
        openFileMenu(item, rect.left + 24, rect.top + Math.min(32, rect.height / 2), source);
      } else if (folderRef.current && canvasRef.current) { const rect = canvasRef.current.getBoundingClientRect(); openCanvasMenu(rect.left + 24, rect.top + 24, canvasRef.current); }
      return;
    }
    if (!visible.length) return;
    if (!event.altKey && (event.metaKey || event.ctrlKey || event.shiftKey && folderTypes.size > 0) && event.key.toLowerCase() === "a") {
      const first = visible[0]?.path ?? null;
      event.preventDefault(); selectPaths(visible.map(item => item.path), first, first); return;
    }
    if (["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft", "Home", "End"].includes(event.key) && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      const at = visible.findIndex(item => item.path === selectedRef.current);
      const grid = canvasRef.current?.querySelector<HTMLElement>(".file-items.grid");
      const arrowColumns = virtualized ? columns : grid ? Math.max(1, getComputedStyle(grid).gridTemplateColumns.split(/\s+/).filter(Boolean).length) : 1;
      let next = at;
      if (event.key === "Home") next = 0;
      else if (event.key === "End") next = visible.length - 1;
      else if (at < 0) next = 0;
      else next = Math.max(0, Math.min(visible.length - 1, at + (["ArrowDown", "ArrowRight"].includes(event.key) ? 1 : -1) * (["ArrowDown", "ArrowUp"].includes(event.key) ? arrowColumns : 1)));
      selectAt(visible[next].path, event.shiftKey, false);
      focusVisibleIndex(next);
    } else if (!event.metaKey && !event.ctrlKey && !event.altKey && !event.nativeEvent.isComposing && event.key.length === 1 && event.key !== " ") {
      const now = Date.now();
      const previous = typeaheadRef.current;
      const typed = (now - previous.at < 750 ? previous.text : "") + event.key.toLocaleLowerCase();
      const start = visible.findIndex(item => item.path === selectedRef.current);
      const findMatch = (prefix: string) => Array.from({ length: visible.length }, (_, step) => visible[(Math.max(start, -1) + step + 1) % visible.length])
        .find(item => item.name.toLocaleLowerCase().startsWith(prefix));
      const match = findMatch(typed) || findMatch(event.key.toLocaleLowerCase());
      typeaheadRef.current = { text: match && match.name.toLocaleLowerCase().startsWith(typed) ? typed : event.key.toLocaleLowerCase(), at: now };
      if (match) {
        event.preventDefault();
        selectAt(match.path, false, false);
        focusVisibleIndex(visible.findIndex(item => item.path === match.path));
      }
    } else if (event.key === " " && (event.metaKey || event.ctrlKey) && selectedRef.current) {
      event.preventDefault(); selectAt(selectedRef.current, false, true);
    } else if (event.key === " " && selectionRef.current.length === 1 && selectedRef.current && !event.metaKey && !event.ctrlKey) {
      const item = visible.find(entry => entry.path === selectedRef.current);
      if (item?.kind === "file") { event.preventDefault(); showPreview(item); }
    } else if (event.key === "Enter" && selectionRef.current.length === 1 && selectedRef.current) {
      event.preventDefault();
      const item = visible.find(item => item.path === selectedRef.current);
      if (item) open(item);
    } else if (event.key === "F2" && !event.repeat && nativeFileBatches && fileActions.renameMove && selectionRef.current.length > 1 && folderRef.current) {
      const paths = new Set(selectionRef.current);
      const items = visible.filter(item => paths.has(item.path));
      if (items.length === paths.size && items.every(item => item.kind === "file")) {
        event.preventDefault();
        batchOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current;
        setBatchDialog({ mode: "rename", tabId: tabWorkspaceRef.current.active, folderPath: folderRef.current.path, items });
      }
    } else if (event.key === "Delete" && selectionRef.current.length > 1 && fileActions.trash) {
      event.preventDefault(); beginBatchAction("trash");
    } else if ((event.key === "F2" || event.key === "Delete") && selectionRef.current.length === 1 && selectedRef.current) {
      const item = visible.find(entry => entry.path === selectedRef.current);
      if (item && (event.key === "F2" ? item.kind === "file" && fileActions.renameMove : fileActions.trash && canTrash([item]))) { event.preventDefault(); beginAction(event.key === "F2" ? "rename" : "trash", item); }
    } else if (event.key === "Backspace" && !(event.target instanceof HTMLInputElement)) { event.preventDefault(); goUp(); }
  };

  const closeZip = () => { setZipItem(null); requestAnimationFrame(() => (zipOpenerRef.current?.isConnected ? zipOpenerRef.current : canvasRef.current)?.focus()); };
  const closeZipCreate = (createdPath: string | null) => {
    const context = zipCreate;
    setZipCreate(null);
    const opener = zipCreateOpenerRef.current;
    zipCreateOpenerRef.current = null;
    requestAnimationFrame(() => (opener?.isConnected ? opener : canvasRef.current)?.focus({ preventScroll: true }));
    if (createdPath && context && tabWorkspaceRef.current.active === context.tabId && folderRef.current?.path === context.folderPath) {
      void navigateTab(context.tabId, { mode: "refresh", path: context.folderPath });
    }
  };
  const inlineRenaming = actionDialog?.kind === "rename";
  const moveDestinationText = actionDialog?.destinationDraft ?? "";
  const awaitingMoveDestination = actionDialog?.destinationDraft !== undefined;
  const crossDriveMove = Boolean(!awaitingMoveDestination && actionDialog?.kind === "move" && actionDialog.destination && (windowsNative
    ? driveOf(actionDialog.item.path) !== driveOf(actionDialog.destination.path) : currentMountReview?.cross === true));
  const moveReview = !awaitingMoveDestination && actionDialog?.kind === "move" && actionDialog.destination?.path !== folder?.path ? actionDialog : null;
  const moveConflicts = moveReview ? moveReview.items.filter(item => destinationHasName(moveReview.destination, item.name)).length : 0;
  const moveNameEditor = moveReview !== null && moveReview.items.length === 1 && (moveConflicts > 0 || moveReview.name !== moveReview.item.name || reportedMoveCollision(moveReview.error));
  const moveNameTaken = Boolean(moveNameEditor && moveReview && destinationHasName(moveReview.destination, moveReview.name));
  // Native Windows listings commit an extended DOS path. Keep the last drive
  // while a new tab has no committed listing so the Tree does not remount.
  const committedTreeDrive = windowsNative ? folder?.path.match(/^\\\\\?\\[A-Z]:\\/i)?.[0] : undefined;
  useLayoutEffect(() => {
    if (committedTreeDrive) lastTreeDriveRoot.current = committedTreeDrive;
  }, [committedTreeDrive]);
  const treeDriveRoot = committedTreeDrive ?? lastTreeDriveRoot.current;
  const treeRoot = treeDriveRoot ?? (linuxNative ? "/" : places[0]?.path ?? demoStart);
  const crumbs = location?.ancestors ?? [];
  const openingRequest = activeTab.pending && activeTab.pending.mode !== "refresh" ? activeTab.pending.requestId : null;
  const loading = openingRequest !== null;
  const awaitingFolder = loading || (!folder && !error);
  const [delayedOpeningRequest, setDelayedOpeningRequest] = useState<number | null>(null);
  useEffect(() => {
    if (openingRequest === null) return;
    const timer = window.setTimeout(() => setDelayedOpeningRequest(openingRequest), 200);
    return () => window.clearTimeout(timer);
  }, [openingRequest]);
  const showOpeningStatus = openingRequest !== null && delayedOpeningRequest === openingRequest;
  const status = awaitingFolder ? (showOpeningStatus ? "Opening folder" : "") : error ? error : searchTerm || folderTypes.size ? `${visible.length} of ${shownEntries.length} items` : `${visible.length} ${visible.length === 1 ? "item" : "items"}`;
  const primaryTransferPane = !activeTag && !loading && !error && folder && folder.path === committedPath ? folder : null;
  const transferBlocked = Boolean(comparison || historyOpen || systemSearchOpen || activeTag || settingsOpen || quickPreview || zipItem || zipCreate ||
    editorItem || actionDialog || newFolderDialog || batchDialog || tagDialog || pathEditing || pathPending ||
    fileMenu || marqueeBusyRef.current || dockBusyRef.current);
  const installBlocked = useRef(false);
  installBlocked.current = Boolean(
    terminalState !== "closed" || editorItem || editorDraftsRef.current.size || editingPhoto || savingPhoto
    || actionDialog || newFolderDialog || batchDialog || zipItem || zipCreate || externalDropOpen
    || crossDriveRun.current || clipboardBusy.current || paneOfferBusy.current || externalDragRunning.current
  );
  const mayInstallUpdate = () => !installBlocked.current && !crossDriveRun.current
    && !clipboardBusy.current && !paneOfferBusy.current && !externalDragRunning.current;
  const updateInProgress = updater.state.kind === "downloading" || updater.state.kind === "installing";
  const settingsLabel = updater.version ? "Settings, update available" : "Settings";
  const workspaceTabs = tabWorkspace.tabs.flatMap(tab =>
    tab.folder && !tab.error ? [{ id: tab.id, path: tab.folder.path, label: tab.folder.path === homePath ? "Home" : tab.folder.name }] : []);
  const workspaceOther = otherTransferPane ? { path: otherTransferPane.path, label: otherTransferPane.name } : null;
  const workspacesBlocked = !sessionReady || updateInProgress || Boolean(externalDropOpen || actionDialog || batchDialog || zipCreate);
  function openNamedWorkspace(saved: NamedWorkspace, useLayout: boolean): string {
    if (workspacesBlocked || updaterBusy() || dockBusyRef.current || crossDriveRun.current || clipboardBusy.current || paneOfferBusy.current) {
      return "Finish the current operation before opening a workspace.";
    }
    const keepOtherPane = Boolean(otherFolder);
    const openOtherPane = saved.other && !keepOtherPane;
    const fallback = saved.other && keepOtherPane && otherTransferRef.current?.path !== saved.other.path ? saved.other : null;
    const current = tabWorkspaceRef.current;
    const next = appendFolderTabs(current, fallback ? [...saved.tabs, fallback] : saved.tabs);
    const count = next.tabs.length - current.tabs.length;
    if (count) commitTabs(next);
    if (openOtherPane && saved.other) setOtherFolder(saved.other.path);
    if (useLayout) {
      updateDockTarget(null);
      setDockLayout(saved.dock);
      setFolderSplitPreference(saved.folderSplit);
    }
    const opened = count ? `${count} ${count === 1 ? "tab" : "tabs"} added.` : "";
    const other = openOtherPane ? (activeTag ? "Leave Tags to see the other pane." : "Opening the other pane.")
      : fallback ? "The saved other folder is available as a tab; your other pane stayed open." : "";
    return [opened, other, useLayout ? "Dock layout applied." : ""].filter(Boolean).join(" ") || "These folders are already open.";
  }
  const paneTransfersAvailable = desktopClipboard && fileActions.copy && fileActions.renameMove;
  function getPrimaryTransferFolder() {
    const workspace = tabWorkspaceRef.current;
    const tab = workspace.tabs.find(tab => tab.id === workspace.active);
    const shownFolder = folderRef.current;
    return tab?.folder && !tab.error && (!tab.pending || tab.pending.mode === "refresh")
      && shownFolder?.path === tab.folder.path ? shownFolder : null;
  }
  function transferContentsCurrent(path: string, items: Entry[], current: InternalDrag["current"]) {
    const listing = current();
    if (!listing || listing.path !== path) return false;
    const liveKinds = new Map(listing.entries.map(entry => [entry.path, entry.kind]));
    return items.every(item => item.kind !== "link" && liveKinds.get(item.path) === item.kind);
  }
  function offerPaneTransfer(mode: PaneTransferMode, source: TransferPane, destination: TransferPane | null,
    items: Entry[], sourceCurrent: InternalDrag["current"], destinationCurrent: InternalDrag["current"], opener: HTMLElement | null) {
    const tab = tabWorkspaceRef.current.active;
    const valid = () => tabWorkspaceRef.current.active === tab && !!destination
      && destinationCurrent()?.path === destination.path && transferContentsCurrent(source.path, items, sourceCurrent);
    if (!paneTransfersAvailable || paneOfferBusy.current || clipboardBusy.current
      || interactionBusyRef.current || dragRef.current || marqueeBusyRef.current || dockBusyRef.current
      || externalDragRunning.current || !destination || source.path === destination.path || !items.length || !valid()) return;
    const context = { offer: { source: source.path, destination: destination.path, moving: mode === "move" }, destination, valid, opener };
    paneContext.current = context;
    paneOfferBusy.current = true;
    setClipboardStatus(null);
    void invoke<boolean>("offer_pane_transfer", {
      ...context.offer, paths: items.map(item => item.path),
    }).then(offered => {
      if (!offered && paneContext.current === context) { paneContext.current = null; setClipboardStatus("No items to transfer"); }
    }).catch(reason => {
      if (paneContext.current === context) { paneContext.current = null; setClipboardStatus(String(reason)); }
    }).finally(() => { paneOfferBusy.current = false; });
  }
  function resolvePaneOffer(offer: PaneOffer) {
    const context = paneContext.current;
    return context && context.offer.source === offer.source && context.offer.destination === offer.destination
      && context.offer.moving === offer.moving && context.valid() ? context : null;
  }
  const folderAnnouncement = awaitingFolder ? status : error ? `Unable to open folder: ${error}` : query ? `${visible.length} matching ${visible.length === 1 ? "item" : "items"} in ${folder?.name || "Files"}` : `${folder?.name || "Files"}: ${status}`;
  const shown = virtualized ? visible.slice(virtualWindow.first, virtualWindow.last) : visible;
  const fileRows = shown.map((item, offset) => {
    const index = virtualized ? virtualWindow.first + offset : offset;
    return <FileItem key={item.path} item={item} folderMeasure={folderMeasures.get(item.path)} thumbnail={thumbnails.get(item.path)} index={index} total={visible.length} view={view} selected={(marquee.frame?.paths ?? selectedSet).has(item.path)} dropTarget={dragFeedback?.targetPath === item.path} locked={Boolean(inlineRenaming)} renaming={Boolean(inlineRenaming && actionDialog?.item.path === item.path)} onDragStart={beginInternalDrag} onSuppressClick={event => { if (event.detail > 0 && suppressDragClickRef.current) { event.preventDefault(); event.stopPropagation(); suppressDragClickRef.current = false; } }} onMenu={onFileContextMenu} focused={focusPath === item.path || (!focusPath && index === 0)} onFocus={focusItem} onSelect={selectAt} onOpen={open}/>;
  });
  const revealTaggedItem = async (tagId: string, referenceId: string) => {
    const from = tabWorkspaceRef.current.active;
    const revision = ++sessionRevisionRef.current;
    const tagEpoch = ++tagNavEpoch.current;
    const resolved = await tagLibrary.reveal(tagId, referenceId);
    if (tagNavEpoch.current !== tagEpoch || sessionRevisionRef.current !== revision || tabWorkspaceRef.current.active !== from) return;
    setTagView(null);
    commitPreparedFolder(from, resolved.folder, true);
    const entry = resolved.selected && resolved.folder.entries.find(item => item.path === resolved.selected);
    if (entry && (!entry.hidden || showHidden)) choose(entry.path);
    requestAnimationFrame(() => {
      if (tabWorkspaceRef.current.active !== from || tagNavEpoch.current !== tagEpoch) return;
      canvasRef.current?.focus({ preventScroll: true });
      if (entry && (!entry.hidden || showHidden)) {
        const index = visibleRef.current.findIndex(item => item.path === entry.path);
        if (index >= 0) focusIndexRef.current(index);
      }
    });
  };
  const showTaggedFromDetails = async () => {
    if (!activeTag || !selectedTagItem || tagDetailsOpening) return;
    const id = selectedTagItem.referenceId;
    setTagDetailsOpening(true);
    setTagDetailsError(null);
    try { await revealTaggedItem(activeTag.id, id); }
    catch { setTagDetailsError({ id, message: "Could not show this item. It may have moved or become unavailable." }); }
    finally { setTagDetailsOpening(false); }
  };
  const dockShown = useMemo(() => ({
    places: sidebarOpen, tree: treeOpen, details: inspectorOpen, terminal: terminalAvailable && terminalOpen,
    "other-folder": splitDocks && Boolean(otherFolder && !activeTag),
  }), [sidebarOpen, treeOpen, inspectorOpen, terminalAvailable, terminalOpen, splitDocks, otherFolder, activeTag]);
  const dockShape = useMemo(() => dockGeometry(dockLayout, dockShown, dockSize.width, dockSize.height, dockGap), [dockLayout, dockShown, dockSize, dockGap]);
  const dockPlans = useMemo(() => Object.fromEntries(dockIds.map(id => {
    const source = dockShape.panels[id];
    return [id, splitDocks && source ? planDockDrag(dockLayout, id, dockShown, dockSize.width, dockSize.height, dockGap, source) : null];
  })) as Record<DockId, ReturnType<typeof planDockDrag> | null>, [dockLayout, dockShape, dockShown, dockSize, dockGap, splitDocks]);
  const activeDockPlan = dockPreview ? dockPlans[dockPreview.panel] : null;
  const previewPlacement = dockPreview?.placement;
  const previewSnap = previewPlacement ? activeDockPlan?.candidates.find(candidate =>
    sameDockPlacement(candidate.placement, previewPlacement)) : undefined;
  const visibleDockShape = previewSnap?.geometry ?? activeDockPlan?.vacant ?? dockShape;
  const rectStyle = (rect?: DockRect): React.CSSProperties | undefined => splitDocks && rect
    ? { "--dock-x": `${rect.x}px`, "--dock-y": `${rect.y}px`, "--dock-w": `${rect.width}px`, "--dock-h": `${rect.height}px` } as React.CSSProperties : undefined;
  const dockProps = (id: DockLeaf) => {
    const lifted = activeDockPlan && dockPreview?.panel === id;
    // Keep the pointer-capturing pane mounted (and Terminal's size intact
    // until there's a snap). It is invisible only while floating.
    const position = lifted && !previewSnap ? dockShape.panels[id] : visibleDockShape.panels[id];
    return { "data-dock": id, "data-dock-shown": Boolean(position),
      "data-dock-lifted": lifted ? previewSnap ? "snapped" : "floating" : undefined,
      style: rectStyle(position) };
  };
  const dockHandle = (id: DockId) => splitDocks && dockShown[id] && <DockHandle id={id}
    placements={dockPlans[id]?.candidates ?? []} onTarget={updateDockTarget}
    getOrigin={() => {
      const bounds = dockFrame.current?.getBoundingClientRect();
      const slot = dockShape.panels[id];
      return bounds && slot ? { ...slot, x: bounds.left + slot.x, y: bounds.top + slot.y } : undefined;
    }}
    resolve={(x, y) => {
      const bounds = dockFrame.current?.getBoundingClientRect();
      const plan = dockPlans[id];
      if (!bounds || !plan) return null;
      const px = x - bounds.left, py = y - bounds.top;
      const previous = dockTargetStore.snapshot();
      const priorSnap = previous?.panel === id && previous.snap
        ? plan.candidates.find(candidate => sameDockPlacement(candidate.placement, previous.snap?.placement)) : undefined;
      if (!previous && containsDockPoint(dockShape.panels[id], px, py)) return null;
      // The snap itself is a drop target until the pointer leaves it.
      // This prevents its own reflow from immediately cancelling it.
      const previousAnchor = previous?.panel === id ? previous.snap?.anchor : undefined;
      const keepSnap = priorSnap && (containsDockPoint(priorSnap.rect, px, py, 3) ||
        (previousAnchor && Math.hypot(previousAnchor.x - x, previousAnchor.y - y) <= 12));
      const snap = keepSnap ? priorSnap
        : dockTargetAt(plan.candidates, priorSnap?.geometry.panels ?? plan.vacant.panels, bounds.width, bounds.height, id, px, py);
      if (!snap) return null;
      return { placement: snap.placement, anchor: keepSnap && previousAnchor ? previousAnchor : { x, y },
        rect: { ...snap.rect, x: bounds.left + snap.rect.x, y: bounds.top + snap.rect.y } };
    }}
    onMove={placement => {
      const planned = dockPlans[id]?.candidates.find(candidate => sameDockPlacement(candidate.placement, placement));
      if (planned) setDockLayout(current => current === dockLayout ? planned.layout : current);
    }}/>;
  const toolbar = <header className="toolbar" inert={settingsOpen || Boolean(quickPreview) || Boolean(zipItem) || Boolean(zipCreate) || Boolean(editorItem) || Boolean(actionDialog) || Boolean(newFolderDialog)}>
      <div className="toolbar-leading">
        <IconButton icon="sidebar" buttonRef={sidebarToggleRef} label={withShortcut(`${sidebarOpen ? "Hide" : "Show"} sidebar`, "sidebar")} pressed={sidebarOpen} onClick={toggleSidebar}/>
        <IconButton icon="tree" buttonRef={treeToggleRef} label={treeOpen ? "Close folder tree" : "Open folder tree"} pressed={treeOpen} disabled={!places.length} onClick={() => treeOpen ? closeTree() : setTreeOpen(true)}/>
        <span className="toolbar-divider"/>
        <IconButton icon="back" label={activeTag ? "Back to folder" : withShortcut("Back", "back")} disabled={!activeTag && historyIndex <= 0} onClick={() => activeTag ? closeTagView() : goHistory(-1)}/>
        <IconButton icon="forward" label={withShortcut("Forward", "forward")} disabled={Boolean(activeTag) || historyIndex >= history.length - 1} onClick={() => goHistory(1)}/>
        <IconButton icon="up" label={withShortcut("Parent folder", "parent")} disabled={Boolean(activeTag) || !folder?.parent} onClick={goUp}/>
      </div>
      <div className={`path-area ${pathEditing ? "editing" : ""}`}>
        {activeTag ? <nav className="breadcrumbs" aria-label="Current tag">
          <span className="crumb-wrap"><span className="crumb tag-location-crumb"><Icon name="tag" size={15}/>Tags</span></span>
          <span className="crumb-wrap"><Icon name="forward" size={12}/><span className="crumb current" aria-current="location">{activeTag.name}</span></span>
        </nav> : !committedPath ? null : pathEditing ? <form className="path-entry" onSubmit={event => { event.preventDefault(); void submitPath(); }}>
          <input ref={pathInputRef} role="combobox" aria-autocomplete="list" aria-expanded={pathSuggestions.length > 0} aria-controls={pathSuggestions.length ? "path-suggestions" : undefined} aria-activedescendant={pathSuggestionIndex >= 0 ? `path-suggestion-${pathSuggestionIndex}` : undefined} aria-label="Folder path" aria-invalid={Boolean(pathError)} aria-describedby={pathError ? "path-entry-error" : undefined} value={pathDraft} onChange={event => { setPathDraft(event.target.value); setPathSuggestions([]); setPathSuggestionIndex(-1); setPathError(null); }} onKeyDown={event => {
            if ((event.key === "ArrowDown" || event.key === "ArrowUp") && pathSuggestions.length) { event.preventDefault(); event.stopPropagation(); setPathSuggestionIndex(current => event.key === "ArrowDown" ? (current + 1) % pathSuggestions.length : current < 0 ? pathSuggestions.length - 1 : (current - 1 + pathSuggestions.length) % pathSuggestions.length); }
            else if (event.key === "Enter" && pathSuggestionIndex >= 0 && pathSuggestions[pathSuggestionIndex]) { event.preventDefault(); event.stopPropagation(); setPathDraft(pathSuggestions[pathSuggestionIndex].value); setPathSuggestions([]); setPathSuggestionIndex(-1); }
            else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (pathSuggestions.length) { setPathSuggestions([]); setPathSuggestionIndex(-1); ++pathSuggestionRequestId.current; } else closePath(); }
          }} spellCheck={false} autoComplete="off" readOnly={pathPending}/>
          <button type="submit" disabled={pathPending} aria-label="Open folder">{pathPending ? "Opening…" : "Go"}</button>
          <button type="button" aria-label="Cancel path editing" onClick={() => closePath()}><Icon name="close" size={14}/></button>
          {pathSuggestions.length > 0 && <div className="path-suggestions" id="path-suggestions" role="listbox" aria-label="Child folders">{pathSuggestions.map((suggestion, index) => <button type="button" role="option" tabIndex={-1} id={`path-suggestion-${index}`} aria-selected={pathSuggestionIndex === index} key={suggestion.value} onMouseDown={event => event.preventDefault()} onClick={() => { setPathDraft(suggestion.value); setPathSuggestions([]); setPathSuggestionIndex(-1); pathInputRef.current?.focus(); }}><Icon name="folder" size={15}/><span>{suggestion.label}</span></button>)}</div>}
          {pathError && <div className="path-entry-error"><span id="path-entry-error" role="alert">{pathError === homePathBoundaryError ? "The path bar opens folders inside Home on this platform." : pathError}</span></div>}
        </form> : <>
        <FolderBreadcrumbs key={tabWorkspace.active} crumbs={crumbs} path={committedPath} displayPath={location?.displayPath}
          native={native} showHidden={showHidden} disabled={loading} onNavigate={path => { void navigate(path); }}
          arrow={<Icon name="forward" size={13}/>} folderIcon={<Icon name="folder" size={15}/>}/>
        <button type="button" className="path-edit-button" aria-label={withShortcut("Edit path", "path")} title={location?.displayPath || "Edit path"} onClick={editPath} disabled={!folder}><Icon name="folder" size={15}/><span>Path</span></button></>}
      </div>
      <div className="toolbar-trailing">
        {indexedSearch && <button type="button" className="system-search-toggle" ref={systemSearchButton}
          aria-haspopup="dialog" aria-label={withShortcut(linuxNative ? "Search indexed files" : "Search this PC", "systemSearch")}
          title={withShortcut(linuxNative ? "Search indexed files" : "Search this PC", "systemSearch")}
          onClick={() => { closePath(false); setSystemSearchOpen(true); }}><Icon name="search" size={16}/><span>{linuxNative ? "Search indexed files" : "Search this PC"}</span></button>}
        <span className="toolbar-divider optional"/>
        {!activeTag && <div className="view-switch" aria-label="View mode"><IconButton icon="list" label={withShortcut("List view", "list")} pressed={view === "list"} onClick={() => setView("list")}/><IconButton icon="grid" label={withShortcut("Grid view", "grid")} pressed={view === "grid"} onClick={() => setView("grid")}/></div>}
        {!activeTag && <IconButton icon="split-folders" buttonRef={splitFolderButton} label={otherFolder && !otherFolderClosing ? "Close split view" : "Open split view"}
          pressed={Boolean(otherFolder && !otherFolderClosing)} disabled={!folder} onClick={() => {
            if (otherFolderClosing) { setOtherFolderClosing(false); return; }
            if (otherFolder) { closeOtherFolder(); return; }
            if (!folder) return;
            const other = tabWorkspace.tabs.find(tab => tab.id !== tabWorkspace.active && tab.folder?.path !== folder.path && tab.folder);
            setOtherFolder(other?.folder?.path ?? folder.path);
          }}/>}
        <IconButton icon="info" buttonRef={inspectorToggleRef} label={withShortcut(`${inspectorOpen ? "Hide" : "Show"} details`, "details")} pressed={inspectorOpen} onClick={toggleInspector}/>
        {terminalAvailable && <IconButton icon="terminal" buttonRef={terminalButtonRef} label={withShortcut("Terminal", "terminal")} pressed={terminalOpen} onClick={() => terminalOpen ? hideTerminal() : showTerminal()} className="terminal-toggle"/>}
        {(windowsNative || linuxNative) && <IconButton icon="history" buttonRef={historyButton} label="File activity" onClick={() => setHistoryOpen(true)} disabled={Boolean(externalDropOpen || batchDialog || tagDialog || systemSearchOpen || fileMenu || pathEditing || pathPending)}/> }
        <button type="button" className="icon-button settings-button" ref={settingsButtonRef} aria-haspopup="dialog" aria-expanded={settingsOpen} aria-label={withShortcut(settingsLabel, "settings")} title={withShortcut(settingsLabel, "settings")} onClick={() => setSettingsOpen(true)}><Icon name="settings" size={17}/>{updater.version && <span className="settings-update-dot" aria-hidden="true"/>}</button>
      </div>
    </header>;
  const moveFolderTab = (source: TabId, target: TabId, after: boolean) => {
    const current = tabWorkspaceRef.current;
    const next = reorderTab(current, source, target, after);
    if (next === current) return false;
    ++sessionRevisionRef.current;
    commitTabs(next);
    const position = next.tabs.findIndex(tab => tab.id === source) + 1;
    setTabReorderStatus(`Tab moved to position ${position} of ${next.tabs.length}`);
    return true;
  };
  const clearTabDrag = useCallback(() => {
    const drag = tabDrag.current;
    tabDrag.current = null;
    drag?.motion?.clear();
    if (drag?.handle.hasPointerCapture(drag.pointer)) drag.handle.releasePointerCapture(drag.pointer);
  }, []);
  useEffect(() => {
    const cancelOnEscape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !tabDrag.current?.motion) return;
      event.preventDefault();
      event.stopPropagation();
      clearTabDrag();
    };
    window.addEventListener("keydown", cancelOnEscape, true);
    window.addEventListener("blur", clearTabDrag);
    window.addEventListener("resize", clearTabDrag);
    return () => {
      window.removeEventListener("keydown", cancelOnEscape, true);
      window.removeEventListener("blur", clearTabDrag);
      window.removeEventListener("resize", clearTabDrag);
      clearTabDrag();
    };
  }, [clearTabDrag]);
  useLayoutEffect(() => {
    const settle = settleTabDrop.current;
    const close = settleTabClose.current;
    const pinRemoval = settlePinRemoval.current;
    settleTabDrop.current = settleTabClose.current = settlePinRemoval.current = undefined;
    settle?.();
    close?.();
    pinRemoval?.();
  });
  const folderTabs = <div className="tab-strip" ref={tabStripRef} role="tablist" aria-label="Folder tabs" aria-describedby="folder-tab-reorder-help"
    inert={settingsOpen || Boolean(quickPreview) || Boolean(zipItem) || Boolean(zipCreate) || Boolean(editorItem) || Boolean(actionDialog) || Boolean(newFolderDialog)}
    onPointerMove={event => {
      const drag = tabDrag.current;
      if (!drag || drag.pointer !== event.pointerId) return;
      if (!drag.motion && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 5) return;
      drag.motion ??= startPointerReorder(event.currentTarget, drag.shell, "[data-tab-reorder-id]", "x", drag.x) ?? undefined;
      if (!drag.motion) return;
      suppressTabClick.current = drag.id;
      event.preventDefault();
      event.stopPropagation();
      const strip = event.currentTarget;
      const { left, right, top, bottom } = strip.getBoundingClientRect();
      if (event.clientY >= top && event.clientY < bottom) {
        if (event.clientX >= left && event.clientX < left + 22) strip.scrollLeft -= 14;
        else if (event.clientX <= right && event.clientX > right - 22) strip.scrollLeft += 14;
      }
      drag.motion.move(event.clientX, event.clientY);
    }}
    onPointerUp={event => {
      const drag = tabDrag.current;
      if (!drag || drag.pointer !== event.pointerId) return;
      const target = drag.motion?.target(event.clientX, event.clientY);
      if (drag.motion) {
        event.preventDefault();
        event.stopPropagation();
      }
      const settle = drag.motion?.prepareSettle();
      clearTabDrag();
      if (target?.item.dataset.tabReorderId) {
        settleTabDrop.current = settle;
        if (moveFolderTab(drag.id, Number(target.item.dataset.tabReorderId), target.after)) return;
        settleTabDrop.current = undefined;
      }
      settle?.();
    }}
    onPointerCancel={event => { if (tabDrag.current?.pointer === event.pointerId) clearTabDrag(); }}
    onLostPointerCapture={event => { if (tabDrag.current?.pointer === event.pointerId) clearTabDrag(); }}
    onKeyDown={event => {
      if (!(event.target instanceof HTMLElement) || event.target.getAttribute("role") !== "tab") return;
      const { active, tabs } = tabWorkspaceRef.current;
      const index = tabs.findIndex(tab => tab.id === active);
      const arrow = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
      if (arrow && (event.ctrlKey || event.metaKey) && event.shiftKey && !event.altKey) {
        event.preventDefault();
        event.stopPropagation();
        const target = tabs[index + arrow];
        if (target) {
          moveFolderTab(active, target.id, arrow > 0);
          requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(`[data-tab-id="${active}"]`)?.focus());
        }
        return;
      }
      if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key) || event.metaKey || event.ctrlKey) return;
      event.preventDefault();
      const next = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : (index + arrow + tabs.length) % tabs.length;
      const id = tabs[next].id;
      switchTab(id);
      requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(`[data-tab-id="${id}"]`)?.focus());
    }}>
      <span id="folder-tab-reorder-help" className="sr-only">Drag to reorder, or use Control or Command plus Shift and an arrow key.</span>
      <span className="sr-only" role="status">{tabReorderStatus}</span>
      {tabWorkspace.tabs.map(tab => {
        const active = tab.id === tabWorkspace.active;
        const tag = active ? activeTag : undefined;
        const folderLabel = homePath && tab.folder?.path === homePath ? "Home" : tab.folder?.name ?? tab.restore?.label ?? "Home";
        const title = tag?.name ?? (tab.folder ? displayPath(tab.folder.path) : undefined);
        return <div className={`tab-shell ${active ? "active" : ""}`} key={tab.id}
          data-tab-reorder-id={tab.id}>
          <button type="button" role="tab" id={`folder-tab-${tab.id}`} aria-controls={`folder-panel-${tab.id}`} data-tab-id={tab.id}
            aria-selected={active} tabIndex={active ? 0 : -1} title={title} aria-busy={Boolean(tab.pending && tab.pending.mode !== "refresh")}
            onPointerDown={event => {
              suppressTabClick.current = null;
              if (tabWorkspace.tabs.length < 2 || !event.isPrimary || event.button !== 0 || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
              clearTabDrag();
              const handle = event.currentTarget;
              const shell = handle.parentElement;
              if (!shell) return;
              try { handle.setPointerCapture(event.pointerId); } catch { return; }
              tabDrag.current = { id: tab.id, pointer: event.pointerId, x: event.clientX, y: event.clientY, shell, handle };
            }}
            onClick={event => {
              if (event.detail > 0 && suppressTabClick.current === tab.id) {
                suppressTabClick.current = null;
                return;
              }
              switchTab(tab.id);
            }}><Icon name={tag ? "tag" : "folder"} size={15}/><span className="tab-label">{tag?.name ?? folderLabel}</span></button>
          {tabWorkspace.tabs.length > 1 && <button type="button" className="tab-close" aria-label={`Close ${tag?.name ?? folderLabel} tab`} title={withShortcut("Close tab", "closeTab")} onClick={() => removeTab(tab.id)}><Icon name="close" size={12}/></button>}
        </div>;
      })}
      <button type="button" className="tab-new" aria-label={withShortcut("New tab", "newTab")} title={withShortcut("New tab", "newTab")} onClick={newTab}>+</button>
    </div>;
  return <div className={`app-shell ${appearance.islands ? "islands" : ""} ${sidebarOpen ? "" : "sidebar-collapsed"} ${treeOpen ? "sidebar-tree-active" : ""} ${inspectorOpen ? "" : "inspector-collapsed"}`} data-palette={palette} data-theme-preset={themePreset} data-theme={appearance.theme} style={palette === "custom" ? custom.styles : undefined} data-islands={appearance.islands} data-thumbnails={showThumbnails} data-tags-open={nativeTags && tagsOpen && sidebarOpen} data-split-docks={splitDocks} data-folder-docks={dockShown["other-folder"]} onPointerDownCapture={() => {
    ++interactionEpochRef.current;
    if (!dragRef.current?.active && !externalDragRunning.current) { dragRef.current = null; suppressDragClickRef.current = false; }
  }} onPointerMove={moveInternalDrag} onPointerUp={endInternalDrag}
    onPointerCancel={event => { if (dragRef.current?.pointerId === event.pointerId) cancelInternalDrag(); }}
    onLostPointerCapture={event => { if (event.target === event.currentTarget && dragRef.current?.pointerId === event.pointerId) cancelInternalDrag(); }}
    onPointerLeave={event => { if (dragRef.current?.pointerId === event.pointerId && !dragRef.current.active) cancelInternalDrag(); }}
    onKeyDownCapture={() => { ++interactionEpochRef.current; }}>
    <WindowChrome enabled={windowsNative} toolbar={toolbar} tabs={folderTabs} logo={logoColor}/>
    {tabWorkspace.tabs.filter(tab => tab.id !== tabWorkspace.active).map(tab => <div key={tab.id} id={`folder-panel-${tab.id}`} role="tabpanel" aria-labelledby={`folder-tab-${tab.id}`} hidden/>)}
    <div className="split-dock-frame" ref={dockFrame} data-resizing={dockResizing} data-linux-resizing={linuxNative && dockResizing}>
    <div className="workspace" inert={settingsOpen || Boolean(quickPreview) || Boolean(zipItem) || Boolean(zipCreate) || Boolean(editorItem) || Boolean(actionDialog && !inlineRenaming) || Boolean(newFolderDialog)}>
      <aside className="sidebar" {...dockProps("places")} ref={sidebarRef} aria-label="Folder navigation" aria-hidden={!sidebarOpen} inert={!sidebarOpen || inlineRenaming}
        onContextMenu={event => {
          if (event.defaultPrevented || !(event.target instanceof Element)
            || event.target.closest("input, textarea, [contenteditable]:not([contenteditable=false])")) return;
          event.preventDefault();
          closeSidebarFolderMenu(false);
        }}>
        <div className="sidebar-inner">
          <div className="sidebar-heading"><span>{tagsOpen ? "Navigation" : "Places"}</span><span className="sidebar-rule"/>{dockHandle("places")}</div>
          {nativeTags && <button type="button" className="place tag-pane-toggle"
            aria-pressed={tagsOpen} aria-label={tagsOpen ? "Show Places" : "Show Tags"}
            onClick={() => setTagsOpen(value => !value)}>
            <Icon name={tagsOpen ? "folder" : "tag"} size={18}/><span>{tagsOpen ? "Places" : "Tags"}</span>
          </button>}
          <div className="sidebar-tab-panel">
          {nativeTags && tagsOpen ? <TagsPane tags={tagLibrary.tags} activeTagId={activeTag?.id ?? null}
            onSelectTag={id => {
              ++tagNavEpoch.current;
              closePath(false);
              closeFileMenu(false);
              if (activeTag?.id !== id) {
                setTagPicked(null);
                setTagVisible(null);
                setTagDetailsError(null);
              }
              setTagView({ tabId: tabWorkspace.active, fromPath: folder?.path });
              tagLibrary.setTagId(id);
            }} onCreateTag={tagLibrary.add}/> : <>
          <SidebarOrder label="Places" visible={sidebarOpen} onReorder={reorderPlace}
            items={orderedPlaces.filter(place => !place.mount || !drivePathsSeen.has(place.path)).map(place => ({ ...place, label: place.name }))}>
            {place => <button type="button" className={`place ${folder?.path === place.path ? "active" : ""} ${dragFeedback?.targetPath === place.path ? "drop-target" : ""}`} data-drop-folder={native ? place.path : undefined} data-drop-kind="place"
              {...sidebarFolderMenuTrigger({ kind: "place", path: place.path, label: place.name }, openSidebarFolderMenu)}
              onClick={() => void navigate(place.path)} title={place.path} aria-label={place.name} tabIndex={sidebarOpen ? 0 : -1}><Icon name={place.name === "Home" ? "home" : place.name === "Documents" ? "documents" : place.name === "Downloads" ? "downloads" : "folder"} size={18}/><span>{place.name}</span></button>}
          </SidebarOrder>
          {(windowsNative || linuxNative) && <DrivePlaces visible={sidebarOpen} activePath={folder?.path} windows={windowsNative}
            exclude={places.filter(place => !place.mount).map(place => place.path)} notePaths={noteDrivePaths}
            prepareRemoval={prepareSidebarRemoval}
            onOpen={path => void navigate(path)} onFolderMenu={openSidebarFolderMenu}/>}
          <div className="sidebar-heading pins-heading"><span>Pinned</span><span className="sidebar-rule"/><button type="button" className="pin-add" onClick={pinCurrent} disabled={!location || location.path !== folder?.path || pins.some(pin => pin.path === location?.path) || pins.length >= maxPins} title="Pin current folder" aria-label="Pin current folder" tabIndex={sidebarOpen ? 0 : -1}>+</button></div>
          <SidebarOrder label="Pinned folders" visible={sidebarOpen} items={pins} onReorder={reorderPin}
            empty={<p className="pins-empty">Pin a folder to keep it here.</p>}>
            {pin => <div className={`pin-row ${pin.available ? "" : "unavailable"}`}>
              <button type="button" className={`place pin-place ${folder?.path === pin.path ? "active" : ""} ${dragFeedback?.targetPath === pin.path ? "drop-target" : ""}`} data-drop-folder={native && pin.available ? pin.path : undefined} data-drop-kind="pin"
                {...sidebarFolderMenuTrigger({ kind: "pin", path: pin.path, label: pin.label }, openSidebarFolderMenu)}
                onClick={() => void openPin(pin)} title={pin.label} aria-label={`${pin.label}${pin.available ? "" : ", unavailable"}`} tabIndex={sidebarOpen ? 0 : -1}><Icon name="pin" size={16}/><span>{pin.label}</span></button>
              <button type="button" className="pin-remove" aria-label={`Remove ${pin.label} pin`} title="Remove pin" onClick={() => removePin(pin.path)} tabIndex={sidebarOpen ? 0 : -1}><Icon name="close" size={12}/></button>
            </div>}
          </SidebarOrder>
          {pinError && <p className="pin-error" role="alert">{pinError}</p>}
          </>}
          </div>
        </div>
      </aside>
      <div className="tree-slot" data-open={treeOpen} {...dockProps("tree")}>
        <aside className="tree-island" aria-label="Folder tree" aria-hidden={!treeOpen} inert={!treeOpen || inlineRenaming} onKeyDown={event => {
          if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); closeTree(); }
        }}>
          <div className="tree-island-header"><h2>Tree</h2><div className="dock-heading-actions">{dockHandle("tree")}<IconButton icon="close" label="Close folder tree" onClick={closeTree}/></div></div>
          <div className="tree-island-body">
            <TreeView key={treeRoot} root={treeRoot} rootLabel={treeDriveRoot?.slice(4) ?? (linuxNative ? "File System" : "Home")} enabled={treeOpen} dropTarget={dragFeedback?.targetPath} native={native} showHidden={showHidden} activeFolder={folder} onOpen={open}
              transferRefresh={treeTransferRefresh} onSuppressClick={() => suppressDragClickRef.current}
              onDragStart={(event, item, source, current) => {
                if (paneTransfersAvailable) beginGesture(event, "tree", source, [item], current);
              }}/>
          </div>
        </aside>
      </div>
      <FolderSplitLayout split={!splitDocks && Boolean(otherFolder && !activeTag)} islands={appearance.islands} preference={folderSplitPreference} setPreference={setFolderSplitPreference}>
      <main className="main-pane" data-transfer-target={dragFeedback?.pane === "primary"} {...dockProps("files")}>
        {activeTag && <TagFolder key={activeTag.id} tag={activeTag}
          panelId={`folder-panel-${tabWorkspace.active}`} tabLabel={`folder-tab-${tabWorkspace.active}`}
          results={tagResults} selectedId={tagPicked} photos={thumbnails} onSelect={pickTaggedItem} onVisible={onTagVisible}
          onOpenReference={revealTaggedItem} onFindMoved={tagLibrary.findMoved}
          onRemoveReference={tagLibrary.removeReference} onDeleteTag={tagLibrary.delete}/>}
        <div className="normal-file-view" data-covered={Boolean(activeTag)} inert={Boolean(activeTag)} aria-hidden={activeTag ? true : undefined}>
        <div className="content-header" inert={inlineRenaming || awaitingFolder}><h1 className="sr-only">{folder?.name || "Your files"}</h1>{!native && <span className="content-kicker">SAMPLE FILES</span>}<div className="content-actions"><div className="folder-search"><Icon name="search" size={16}/><input ref={searchRef} value={query} onChange={event => { setQuery(event.target.value); choose(""); }} placeholder="Find in folder" aria-label="Find in this folder" title={withShortcut("Find in folder", "find")}/>{query && <button className="clear-search" aria-label="Clear search" onClick={() => setQuery("")}><Icon name="close" size={13}/></button>}</div>{nativeFileManager && <button type="button" className="system-search-toggle" ref={subfolderSearchButton} disabled={!folder && !awaitingFolder}
          title="Search this folder and its subfolders" aria-label="Search subfolders" onClick={openSubfolderSearch}><Icon name="search" size={15}/><span>Search subfolders</span></button>}<FolderTypeFilter choices={extensionChoices} selected={folderTypes} onChange={setFolderTypes}/>{!appearance.automaticFolderSizes && sizeScope && sizePaths.length > 0 &&
          <FolderSizeAction scanning={scanningSizes} onToggle={() => { if (scanningSizes) stopSizes(); else calculateSizes(); }}/>}{fileActions.newFolder && <button type="button" className="new-folder-button folder-toolbar-action" onClick={beginNewFolder} title={withShortcut("New folder", "newFolder")}><Icon name="folder" size={15}/>New folder</button>}<div className="sort-controls"><SortMenu key={`${tabWorkspace.active}:${committedPath ?? ""}`} value={sort.key} onChange={chooseSort}/><IconButton icon={sort.direction === "ascending" ? "up" : "down"} label={`Sort ${sort.direction === "ascending" ? "descending" : "ascending"}`} onClick={() => chooseSort(sort.key)}/></div><IconButton icon={showHidden ? "eye" : "eyeOff"} label={showHidden ? "Hide hidden files" : "Show hidden files"} pressed={showHidden} onClick={() => setShowHidden(value => !value)}/></div></div>
        <div className="file-canvas" ref={fileZoom.bind} style={fileZoom.style} id={activeTag ? undefined : `folder-panel-${tabWorkspace.active}`} role="tabpanel" aria-labelledby={`folder-tab-${tabWorkspace.active}`} tabIndex={inlineRenaming ? -1 : 0} onKeyDown={onCanvasKey} onContextMenu={event => { if (event.target instanceof Element && event.target.closest("button, input, .inline-rename-layer")) return; event.preventDefault(); openCanvasMenu(event.clientX, event.clientY, event.currentTarget); }} onScroll={event => { onCanvasScroll(event); if (fileMenu) closeFileMenu(); }} onPointerDown={event => {
          if (dragRef.current || externalDragRunning.current) return;
          marquee.start(event);
        }} onPointerMove={event => { if (marquee.move(event)) event.stopPropagation(); }}
        onPointerUp={event => { if (marquee.end(event)) event.stopPropagation(); }}
        onPointerCancel={event => { if (marquee.cancel(event)) event.stopPropagation(); }}
        onLostPointerCapture={marquee.cancel} aria-busy={awaitingFolder}>
          {view === "list" && !loading && !error && visible.length > 0 && <div className="file-columns">{([['name','Name'],['modified','Date modified'],['size','Size']] as const).map(([key,label]) => <button type="button" key={key} className={`sort-column ${sort.key === key ? "active" : ""}`} aria-label={`Sort by ${label}`} aria-pressed={sort.key === key} title={`Sort by ${label}${sort.key === key ? `, ${sort.direction}` : ""}`} onClick={() => chooseSort(key)}>{label}{sort.key === key && <span className="sort-indicator" aria-hidden="true">{sort.direction === "ascending" ? "↑" : "↓"}</span>}</button>)}</div>}
          {awaitingFolder ? null : error ? <div className="state-view"><div className="state-icon"><Icon name="folder" size={30}/></div><h2>Unable to open folder</h2><p>{error}</p><button className="state-action" onClick={goUp} disabled={!folder?.parent}>Go to parent folder</button></div> : !visible.length ? <div className="state-view"><div className="state-icon"><Icon name={searchTerm || folderTypes.size ? "search" : "folder"} size={30}/></div><h2>{searchTerm || folderTypes.size ? "No matching items" : "This folder is empty"}</h2>{(searchTerm || folderTypes.size > 0) && <button className="state-action" onClick={() => { setQuery(""); setFolderTypes(new Set()); canvasRef.current?.focus(); }}>{searchTerm && folderTypes.size ? "Clear search and filters" : searchTerm ? "Clear search" : "Clear filters"}</button>}</div> : <div className={`file-items ${view} ${virtualized ? "virtualized" : ""}`} role="listbox" aria-multiselectable="true" aria-label="Files and folders" style={virtualized ? { height: virtualWindow.height } : undefined}>{virtualized ? <div className={`virtual-window ${view}`} style={{ top: virtualWindow.top }}>{fileRows}</div> : fileRows}</div>}
          {marquee.frame && <div className="marquee-selection" style={marquee.frame.rect} aria-hidden="true"/>}
          {inlineRenaming && <div className="inline-rename-layer" ref={renameLayerRef} onContextMenu={event => event.stopPropagation()}><input ref={renameInputRef} className="inline-rename-input" aria-label={`Rename ${actionDialog?.item.name || "file"}`} aria-invalid={Boolean(actionDialog?.error)} aria-describedby={actionDialog?.error ? "inline-rename-error" : undefined} value={actionDialog?.name || ""} readOnly={actionDialog?.pending} onChange={event => setActionDialog(current => current?.kind === "rename" ? { ...current, name: event.target.value, error: null } : current)} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); void submitAction(); } else if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!actionDialog?.pending) closeAction(); } }} onBlur={() => { if (!actionDialog?.pending) closeAction(); }}/>{actionDialog?.error && <span className="inline-rename-error" id="inline-rename-error" role="alert">{actionDialog.error}</span>}</div>}
        </div>
        <div className="statusbar" data-opening={showOpeningStatus || undefined}><span role={awaitingFolder ? undefined : pinError || externalOpenError || (!inspectorOpen && openError) ? "alert" : clipboardStatus ? "status" : undefined}>{awaitingFolder ? status : externalOpenError || (!inspectorOpen && openError) || pinError || clipboardStatus || (selection.length ? `${selection.length} selected · ${status}` : status)}</span>{sizeSummary && <span className="folder-sizes-status" role="status" title={sizeSummary}>{sizeSummary}</span>}{fileZoom.percent !== 100 && <button type="button" className="folder-pane-zoom-reset" aria-label={"Reset file zoom, currently " + fileZoom.percent + "%"} title="Reset file zoom" onClick={fileZoom.reset}>{fileZoom.percent}%</button>}</div>
        <div className="sr-only" role="status" aria-atomic="true">{folderAnnouncement}</div><div className="sr-only" role="status" aria-atomic="true">{dragFeedback?.targetPath ? `Release to review ${dragFeedback.mode === "copy" ? "copying" : "moving"} ${dragFeedback.count} ${dragFeedback.icon === "folder" ? dragFeedback.count === 1 ? "folder" : "folders" : dragFeedback.count === 1 ? "file" : "files"} to ${dragFeedback.targetName}` : ""}</div>
        </div>
      </main>
        {otherFolder && <SideFolderPane start={otherFolder} primaryPath={folder?.path ?? null} native={native} hidden={Boolean(activeTag)} closing={otherFolderClosing} showHidden={showHidden}
          sizesAvailable={nativeThumbnails} automaticFolderSizes={appearance.automaticFolderSizes}
          dock={splitDocks ? dockProps("other-folder") : undefined} dockHandle={dockHandle("other-folder")}
          transferEnabled={paneTransfersAvailable} transferBlocked={transferBlocked || externalDropOpen}
          transferDestination={primaryTransferPane} refreshVersion={refreshOtherPane} onTransferPaneChange={changeOtherTransferPane}
          onCompare={primaryTransferPane && otherTransferPane && primaryTransferPane.path !== otherTransferPane.path && (comparison || !transferBlocked) && !otherFolderClosing
            ? opener => {
              if (folderRef.current !== primaryTransferPane || otherTransferRef.current !== otherTransferPane) return;
              comparisonOpener.current = opener;
              setComparison({ left: primaryTransferPane, right: otherTransferPane, showHidden });
            } : undefined}
          transferTarget={dragFeedback?.pane === "other"} onSuppressClick={() => suppressDragClickRef.current}
          onDragStart={(event, source, items, current, activate) => beginGesture(event, "other", source, items, current, activate)}
          onDesktopEntry={linuxNative ? beginDesktopEntry : undefined}
          onTransfer={(mode, source, items, opener) => offerPaneTransfer(mode, source, primaryTransferPane, items,
            () => otherTransferRef.current, getPrimaryTransferFolder, opener)}
          resolve={resolveLocation} onClose={closeOtherFolder} icon={(name, size) => <Icon name={name} size={size}/>}/>}
        </FolderSplitLayout>
      <aside className="inspector" {...dockProps("details")} ref={inspectorRef} aria-label="Details" aria-hidden={!inspectorOpen} inert={!inspectorOpen || inlineRenaming}><div className="inspector-inner"><div className="inspector-top"><span>Details</span><div className="dock-heading-actions">{dockHandle("details")}<IconButton icon="close" label="Close details" onClick={toggleInspector}/></div></div>{activeTag ? <><InspectorTagSelection item={selectedTagItem} tag={activeTag.name}
          thumbnail={selectedTagItem ? detailImage ?? thumbnails.get(selectedTagItem.identity.path) : undefined}
          pending={tagDetailsOpening} error={tagDetailsError?.id === selectedTagItem?.referenceId ? tagDetailsError?.message : undefined}
          onReveal={() => void showTaggedFromDetails()}/></> : selection.length > 1 ? <div className="multi-details"><div className="multi-symbol"><Icon name="file" size={36}/></div><h2>{selection.length} items selected</h2>{detailsTags}{batchEligible && fileActions.renameMove && <button type="button" className="file-action primary" onClick={() => beginBatchAction("move")}>Move {selection.length} files</button>}{selectedEntries.length === selection.length && canTrash(selectedEntries) && (desktopClipboard || fileActions.trash) && <div className="inspector-icon-actions" role="group" aria-label="Selection actions">
          {desktopClipboard && <IconButton icon="copy" label={`Copy ${selection.length} items to clipboard`} onClick={() => runClipboardAction("copy", selectedEntries)}/>}
          {fileActions.trash && <IconButton icon="trash" label={`Delete ${selection.length} items`} className="trash-action" onClick={() => beginBatchAction("trash")}/>}
        </div>}<p className="inspector-foot">Shift selects a range. Ctrl or Command toggles an item.</p></div> : selectedEntry ? <><InspectorVisual key={selectedEntry.path} item={selectedEntry} thumbnail={showThumbnails ? detailImage ?? thumbnails.get(selectedEntry.path) : undefined}/><h2 title={selectedEntry.name}>{selectedEntry.name}</h2><div className="inspector-subtitle">{typeLabel(selectedEntry)}</div>{detailsTags}{selectedEntry.kind === "file" && <div className="file-actions"><button type="button" className="file-action primary" onClick={() => showPreview(selectedEntry)}>Quick Preview <span>Space</span></button>{offersTextEditor(selectedEntry) && <button type="button" className="file-action" onClick={() => { editorOpenerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : canvasRef.current; setEditorItem(selectedEntry); }}>Edit text</button>}{native && <button type="button" className="file-action" onClick={() => openFile(selectedEntry)}>{zipBrowseAvailable && selectedEntry.name.toLowerCase().endsWith(".zip") ? "Browse ZIP" : "Open with default app"}</button>}{offersAppChooser(selectedEntry) && <button type="button" className="file-action" onClick={() => openWith(selectedEntry)}>Open With</button>}{fileActions.renameMove && <div className="file-action-pair"><button type="button" className="file-action" onClick={() => beginAction("rename", selectedEntry)}>Rename</button><button type="button" className="file-action" onClick={() => beginAction("move", selectedEntry)}>Move</button></div>}{fileActions.copy && <div className="file-action-pair"><button type="button" className="file-action" onClick={() => beginAction("copy", selectedEntry)}>Copy to Folder</button><button type="button" className="file-action" onClick={() => beginAction("duplicate", selectedEntry)}>Duplicate</button></div>}{openError && <p className="file-action-error" role="alert">{openError}</p>}</div>}{canTrash([selectedEntry]) && (desktopClipboard || fileActions.trash) && <div className="inspector-icon-actions" role="group" aria-label="Item actions">
          {desktopClipboard && <IconButton icon="copy" label="Copy to clipboard" onClick={() => runClipboardAction("copy", [selectedEntry])}/>}
          {fileActions.trash && <IconButton icon="trash" label="Delete" className="trash-action" onClick={() => beginAction("trash", selectedEntry)}/>}
        </div>}<div className="metadata"><div><span>Kind</span><strong>{typeLabel(selectedEntry)}</strong></div><div><span>Size</span>{nativeFileManager && selectedEntry.kind === "folder" && selectedEntry.size === null
          ? <FolderSize key={JSON.stringify([tabWorkspace.active, selectedEntry.path, selectedEntry.modified])} path={selectedEntry.path}/>
          : <strong>{sizeLabel(selectedEntry.size)}</strong>}</div><div><span>Modified</span><strong>{dateLabel(selectedEntry.modified)}</strong></div><div><span>Location</span><strong title={folder ? displayPath(folder.path) : undefined}>{folder?.name}</strong></div></div></> : <div className="inspector-empty"><div className="empty-symbol"><Icon name="info" size={28}/></div><h2>Nothing selected</h2><p>Choose a file or folder to see its details here.</p></div>}</div></aside>
    </div>
    {terminalAvailable && <TerminalDock linux={linuxNative} windowsShell={windowsNative ? terminalSessionShell : undefined} folderPath={loading ? undefined : committedPath} dividerResizing={dockResizing} placement={dockProps("terminal")} handle={dockHandle("terminal")} visible={terminalOpen} sessionOpen={terminalState !== "closed"} onHide={hideTerminal} onEnd={endTerminal} palette={terminalPalette} inactive={externalDropOpen || settingsOpen || Boolean(quickPreview) || Boolean(zipItem) || Boolean(zipCreate) || Boolean(editorItem) || Boolean(actionDialog) || Boolean(newFolderDialog)}/>}
    {splitDocks && !settingsOpen && !quickPreview && !zipItem && !zipCreate && !editorItem && !actionDialog && !newFolderDialog && !batchDialog && !externalDropOpen &&
      visibleDockShape.splitters.map(split => activeDockPlan
        ? <div key={split.id} className="dock-divider" aria-hidden="true" data-fixed="true" data-axis={split.axis}
            style={{ left: split.rect.x, top: split.rect.y, width: split.rect.width, height: split.rect.height }}/>
        : <DockDivider key={split.id} split={split} onResize={onDockResize} onBusy={setDividerBusy}/>)}
    </div>
    {splitDocks && <DockOverlay store={dockTargetStore}/>}
    {dragFeedback && <div className={`internal-drag-feedback ${dragFeedback.targetPath ? "valid" : ""}`} style={{ left: dragFeedback.x, top: dragFeedback.y }} aria-hidden="true"><span className={`file-symbol ${dragFeedback.icon}`}><Icon name={dragFeedback.icon} size={27}/></span><span className="drag-name">{dragFeedback.count > 1 ? `${dragFeedback.count} ${dragFeedback.icon === "folder" ? "folders" : "files"}` : dragFeedback.name}</span>{dragFeedback.targetName && <span className="drag-target">{dragFeedback.pane ? dragFeedback.mode === "copy" ? "Copy to " : "Move to " : "→ "}{dragFeedback.targetName}</span>}</div>}
    {zipItem && <ZipBrowser item={zipItem.entry} startWithExtractAll={zipItem.extractAll} onClose={closeZip}/>}
    {zipCreate && <ZipCreateDialog items={zipCreate.items} onClose={closeZipCreate}/>}
    {systemSearchOpen && (folderSearchContext
      ? <SubfolderSearch folder={folderSearchContext} showHidden={showHidden} onClose={() => closeSystemSearch()} onReveal={revealSubfolderResult}/>
      : <SystemSearch linux={linuxNative} thumbnailsEnabled={showThumbnails} onClose={() => closeSystemSearch()} onReveal={revealSearchResult}/>)}
    {tagDialog && tagDialogCurrent && <TagEditor tags={tagLibrary.tags} target={tagLibrary.target}
      selectionLabel={tagDialog.label} selectionError={tagLibrary.selectionError}
      onSetTag={tagLibrary.assign} onCreateTag={tagLibrary.createForSelection} onClose={closeTags}/>}
    {batchDialog && batchDialog.tabId === tabWorkspace.active && batchDialog.folderPath === folder?.path &&
      (batchDialog.mode === "retry-rename"
        ? <BatchRenameRetryDialog review={batchDialog.review} apply={planId => changeBatch({ planId })} close={closeBatchDialog}/>
        : batchDialog.mode === "rename"
        ? <BatchRenameDialog scopePath={batchDialog.folderPath} selected={batchDialog.items} windows={windowsNative}
            listFolder={listBatchFolder} prepare={prepareBatch} execute={planId => changeBatch({ planId })}
            undo={undoId => changeBatch({ undoId })} onClose={closeBatchDialog}/>
        : <OrganizeDialog mode={batchDialog.mode} scopePath={batchDialog.folderPath} selected={batchDialog.items}
            extensionChoices={extensionChoices} platform={linuxNative ? "posix" : "windows"} listFolder={listBatchFolder} prepare={prepareBatch} execute={planId => changeBatch({ planId })}
            undo={undoId => changeBatch({ undoId })} initialUndoId={batchDialog.undoId}
            initialUndoActivity={batchDialog.activityUndo?.record} onClose={closeBatchDialog}/>)}
    {editorItem && <TextEditor key={editorItem.path} item={editorItem} native={native} saveAsAvailable={editorSaveAsAvailable} saveOriginalAvailable={editorSaveOriginalAvailable} sessionDraft={editorDraftsRef.current.get(editorItem.path) ?? null} onKeepDraft={value => { const drafts = editorDraftsRef.current; drafts.delete(editorItem.path); drafts.set(editorItem.path, value); if (drafts.size > 12) drafts.delete(drafts.keys().next().value!); }} onDiscard={() => editorDraftsRef.current.delete(editorItem.path)} onSavedDraft={expected => { if (expected !== null && editorDraftsRef.current.get(editorItem.path) === expected) editorDraftsRef.current.delete(editorItem.path); }} onClose={() => { setEditorItem(null); requestAnimationFrame(() => (editorOpenerRef.current?.isConnected ? editorOpenerRef.current : canvasRef.current)?.focus()); }}/>}
    {sidebarFolderMenu && sidebarFolderMenuAllowed && <SidebarFolderMenu request={sidebarFolderMenu} actions={sidebarMenuActions}
      onChoose={chooseSidebarFolderAction} onClose={closeSidebarFolderMenu}/>}
    {fileMenu && <div className="file-context-menu" ref={fileMenuRef} role="menu" aria-label={fileMenu.scope === "canvas" ? `Actions for ${folder?.name || "current folder"}` : fileMenu.items.length > 1 ? `${fileMenu.items.length} selected items` : `Actions for ${fileMenu.items[0].name}`} onKeyDown={event => {
      if (event.key === "Tab") { event.preventDefault(); closeFileMenu(); return; }
      if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
      event.preventDefault();
      const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]:not(:disabled)'));
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : (at + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
      items[next]?.focus();
    }}>
      <div className="file-context-label" title={fileMenu.scope === "item" && fileMenu.items.length === 1 ? fileMenu.items[0].name : undefined}>{fileMenu.scope === "canvas" ? folder?.name || "Current folder" : fileMenu.items.length > 1 ? `${fileMenu.items.length} selected` : fileMenu.items[0].name}</div>
      {fileMenu.scope === "canvas" && <>{desktopClipboard && <button type="button" role="menuitem" onClick={() => activateFileMenu("paste")}>Paste<span className="file-context-hint" aria-hidden="true">Ctrl+V</span></button>}{fileActions.newFolder && <button type="button" role="menuitem" onClick={() => activateFileMenu("new-folder")}>New folder</button>}<button type="button" role="menuitem" onClick={() => activateFileMenu("refresh")}>Refresh folder</button>{externalTerminalAvailable && native && <button type="button" role="menuitem" onClick={() => activateFileMenu("terminal")}>Open in Terminal</button>}{nativeFileManager && <button type="button" role="menuitem" onClick={() => activateFileMenu("file-manager")}>{fileManagerLabel}</button>}{location?.path === fileMenu.folderPath && <><div className="file-context-rule" role="separator"/><button type="button" role="menuitem" disabled={!pins.some(pin => pin.path === fileMenu.folderPath) && pins.length >= maxPins} onClick={() => activateFileMenu(pins.some(pin => pin.path === fileMenu.folderPath) ? "unpin" : "pin")}>{pins.some(pin => pin.path === fileMenu.folderPath) ? "Unpin folder" : "Pin folder"}</button></>}</>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind !== "link" && <button type="button" role="menuitem" onClick={() => activateFileMenu("open")}>{fileMenu.items[0].kind === "folder" ? "Open folder" : native ? zipBrowseAvailable && fileMenu.items[0].name.toLowerCase().endsWith(".zip") ? "Browse ZIP" : "Open with default app" : "Open sample preview"}<span className="file-context-hint" aria-hidden="true">Enter</span></button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && offersAppChooser(fileMenu.items[0]) && <button type="button" role="menuitem" onClick={() => activateFileMenu("open-with")}>Open With</button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && offersDesktopEntry(fileMenu.items[0]) && <button type="button" role="menuitem" onClick={() => activateFileMenu("desktop-entry")}>Create .desktop file</button>}
      {fileMenu.scope === "item" && zipExtractAllAvailable && fileMenu.items.length === 1 && fileMenu.items[0].kind === "file" && fileMenu.items[0].name.toLowerCase().endsWith(".zip") && <button type="button" role="menuitem" onClick={() => activateFileMenu("extract-all")}>Extract All</button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind === "folder" && externalTerminalAvailable && native && <button type="button" role="menuitem" onClick={() => activateFileMenu("terminal")}>Open in Terminal</button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind === "folder" && nativeFileManager && <button type="button" role="menuitem" onClick={() => activateFileMenu("file-manager")}>{fileManagerLabel}</button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind === "file" && <button type="button" role="menuitem" onClick={() => activateFileMenu("preview")}>Quick Preview <span className="file-context-hint" aria-hidden="true">Space</span></button>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind === "folder" && <><div className="file-context-rule" role="separator"/><button type="button" role="menuitem" disabled={!pins.some(pin => pin.path === fileMenu.items[0].path) && pins.length >= maxPins} onClick={() => activateFileMenu(pins.some(pin => pin.path === fileMenu.items[0].path) ? "unpin" : "pin")}>{pins.some(pin => pin.path === fileMenu.items[0].path) ? "Unpin folder" : "Pin folder"}</button></>}
      {fileMenu.scope === "item" && fileMenu.items.length > 1 && nativeFileBatches && fileActions.renameMove && fileMenu.items.every(item => item.kind === "file") &&
        <button type="button" role="menuitem" onClick={() => activateFileMenu("batch-rename")}>Batch rename <span className="file-context-hint" aria-hidden="true">F2</span></button>}
      {fileMenu.scope === "item" && fileMenu.items.every(item => item.kind === "file") && fileActions.renameMove && <><div className="file-context-rule" role="separator"/>{fileMenu.items.length === 1 && <button type="button" role="menuitem" onClick={() => activateFileMenu("rename")}>Rename <span className="file-context-hint" aria-hidden="true">F2</span></button>}<button type="button" role="menuitem" onClick={() => activateFileMenu("move")}>{fileMenu.items.length > 1 ? `Move ${fileMenu.items.length} files` : "Move"}</button></>}
      {fileMenu.scope === "item" && canCreateZip && fileMenu.items.length > 0 && fileMenu.items.every(item => item.kind === "file") && <button type="button" role="menuitem" onClick={() => activateFileMenu("compress")}>Compress</button>}
      {nativeFileBatches && fileActions.renameMove && fileMenu.scope === "canvas" && <>
        <div className="file-context-rule" role="separator"/>
        <button type="button" role="menuitem" onClick={() => activateFileMenu("organize")}>Organize</button>
        {batchUndoId && <button type="button" role="menuitem" onClick={() => activateFileMenu("undo-batch")}>Undo previous file batch</button>}
      </>}
      {nativeTags && fileMenu.scope === "item" && canTagSelection(fileMenu.items) &&
        <button type="button" role="menuitem" onClick={() => activateFileMenu("tags")}>Tags</button>}
      {nativeFileBatches && fileActions.renameMove && fileMenu.scope === "item" && canMerge(fileMenu.items) &&
        <button type="button" role="menuitem" onClick={() => activateFileMenu("merge")}>Merge</button>}
      {fileMenu.scope === "item" && desktopClipboard && canTrash(fileMenu.items) && <>
        <button type="button" role="menuitem" onClick={() => activateFileMenu("cut-clipboard")}>Cut<span className="file-context-hint" aria-hidden="true">Ctrl+X</span></button>
        <button type="button" role="menuitem" onClick={() => activateFileMenu("copy-clipboard")}>Copy<span className="file-context-hint" aria-hidden="true">Ctrl+C</span></button>
      </>}
      {fileMenu.scope === "item" && fileMenu.items.length === 1 && fileMenu.items[0].kind === "file" && fileActions.copy && <><div className="file-context-rule" role="separator"/><button type="button" role="menuitem" onClick={() => activateFileMenu("copy")}>Copy to Folder</button><button type="button" role="menuitem" onClick={() => activateFileMenu("duplicate")}>Duplicate</button></>}
      {fileMenu.scope === "item" && paneTransfersAvailable && otherTransferPane && otherTransferPane.path !== fileMenu.folderPath && fileMenu.items.every(item => item.kind !== "link") && <>
        <button type="button" role="menuitem" onClick={() => activateFileMenu("copy-pane")}>Copy to other pane</button>
        <button type="button" role="menuitem" onClick={() => activateFileMenu("move-pane")}>Move to other pane</button>
      </>}
      {fileMenu.scope === "item" && canTrash(fileMenu.items) && fileActions.trash && <button type="button" role="menuitem" className="file-context-danger" onClick={() => activateFileMenu("trash")}>Delete</button>}
      {(fileMenu.items.some(item => item.kind === "link") || fileMenu.items.length > 1 && fileMenu.items.some(item => item.kind !== "file") && !(desktopClipboard && canTrash(fileMenu.items) || nativeTags && canTagSelection(fileMenu.items) || nativeFileBatches && fileActions.renameMove && canMerge(fileMenu.items))) && <><div className="file-context-empty">No actions for this selection</div><button type="button" role="menuitem" onClick={() => closeFileMenu()}>Close menu</button></>}
    </div>}
    {(windowsNative || linuxNative) && <ExternalDropDialog folder={folder}
      blockDesktopDrop={Boolean(otherFolder)} resolvePaneOffer={resolvePaneOffer}
      outboundActive={() => externalDragRunning.current}
      blocked={transferBlocked}
      paneGestureActive={() => Boolean(dragRef.current || marqueeBusyRef.current || dockBusyRef.current || externalDragRunning.current)}
      onOpenChange={open => { if (!open) paneContext.current = null; setExternalDropOpen(open); }}
      onTransferResult={(kind, folder, rows, failure) => {
        addOperation(kind, rows.map(row => ({
          name: row.name, status: row.skipped ? "skipped" : row.ok ? "completed" : "failed",
          from: row.source_path ?? undefined, to: row.destination_path ?? undefined, detail: row.message,
        })), folder, failure ? `Transfer result not verified: ${failure}` : undefined);
      }}
      onTransferred={(path, results, source) => {
        if (source) setTreeTransferRefresh(source === path ? [path] : [source, path]);
        if (nativeTags) {
          const moves = results.flatMap(result =>
            result.ok && result.source_path && result.destination_path && typeof result.is_directory === "boolean"
              ? [{ source: result.source_path, destination: result.destination_path, folder: result.is_directory }]
              : []);
          if (moves.length) void tagLibrary.noteMoves(moves).catch(() => {});
        }
        const primaryPath = folderRef.current?.path;
        if (primaryPath && (primaryPath === path || primaryPath === source)) {
          const tab = tabWorkspaceRef.current.tabs.find(tab => tab.id === tabWorkspaceRef.current.active);
          if (!tab?.pending || tab.pending.mode === "refresh") {
            void navigateTab(tabWorkspaceRef.current.active, { mode: "refresh", path: primaryPath });
          }
        }
        if (otherTransferPane && (otherTransferPane.path === path || otherTransferPane.path === source)) {
          setRefreshOtherPane(version => version + 1);
        }
      }}/>}
    {comparison && <FolderComparison {...comparison} onClose={closeComparison}/>}
    {historyOpen && <OperationHistory records={operationRecords} saved={historySaved} onClose={closeHistory}
      onClear={clearActivity} onFolder={path => { closeHistory(); void navigate(path); }}
      undoRecord={historyUndoRecord} onReviewUndo={openActivityUndo}
      retryRecord={historyRetryRecord} onReviewRetry={openActivityRetry}/>}
    {settingsOpen && <PopupBackdrop className="settings-backdrop" panel={settingsDialogRef} dismiss={closeSettings}>
      <section className="settings-dialog settings-sheet" ref={settingsDialogRef} role="dialog" aria-modal="true" aria-labelledby="settings-title" onKeyDown={onSettingsKeyDown}>
        <div className="settings-header">
          <div className="settings-identity"><span className="settings-mark"><Icon name="settings" size={19}/></span><h2 id="settings-title">Settings</h2></div>
          <IconButton icon="close" label="Close settings" disabled={updateInProgress} onClick={closeSettings}/>
        </div>
        <div className="settings-content">
          <fieldset className="theme-fieldset">
            <legend className="settings-section-label">Theme</legend>
            <div className="theme-options">
              {themeChoices.map(choice => <label className={`theme-option ${appearance.theme === choice.id ? "chosen" : ""}`} key={choice.id}>
                <input type="radio" name="appearance-theme" value={choice.id} checked={appearance.theme === choice.id} onChange={() => setAppearance(current => ({ ...current, theme: choice.id }))}/>
                <span className={`theme-swatch theme-swatch-${choice.id}`} data-theme-preset={themePresets.find(preset => preset.id === choice.id)?.id} style={choice.id === "custom" ? custom.styles : undefined} aria-hidden="true"><span/><span/><span/></span>
                <span className="theme-label">{choice.label}</span>
                {appearance.theme === choice.id && <span className="settings-theme-check" aria-hidden="true"><svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="m2.5 6 2.2 2.2 4.8-4.8"/></svg></span>}
              </label>)}
            </div>
          </fieldset>
          {appearance.theme === "custom" && <CustomThemeSettings colors={appearance.custom} adjusted={custom.adjusted}
            onChange={(key, value) => setAppearance(current => current.custom[key] === value ? current : { ...current, custom: { ...current.custom, [key]: value } })}
            onReset={() => setAppearance(current => ({ ...current, custom: defaultCustomColors }))}/>}
          <fieldset className="settings-logo-fieldset">
            <legend className="settings-section-label">Logo color</legend>
            <div className="settings-logo-options">
              {logoColors.map(({ id, label }) => <label key={id} className="settings-logo-option" title={label}>
                <input type="radio" name="logo-color" value={id} aria-label={label} checked={logoColor === id}
                  onClick={() => { if (logoColor === id) chooseShortcutColor(id); }}
                  onChange={() => { setLogoColor(id); saveLogoColor(id); chooseShortcutColor(id); }}/>
                <span><BrandIcon color={id} size={28}/></span>
              </label>)}
            </div>
            <ShortcutLogoStatus result={shortcutLogoResult}/>
          </fieldset>
          <section className="settings-group" aria-labelledby="settings-workspace-title">
            <h3 className="settings-section-label" id="settings-workspace-title">Workspace</h3>
            <div className="settings-group-card">
              <label className="islands-setting settings-row"><span className="islands-copy"><strong>Islands</strong><span>Separated panels</span></span><input type="checkbox" role="switch" checked={appearance.islands} onChange={event => setAppearance(current => ({ ...current, islands: event.target.checked }))}/><span className="switch-track" aria-hidden="true"><span/></span></label>
              {nativeThumbnails && <label className="islands-setting settings-row"><span className="islands-copy"><strong>Thumbnails</strong><span>PNG and JPEG previews</span></span><input type="checkbox" role="switch" checked={appearance.thumbnails} onChange={event => setAppearance(current => ({ ...current, thumbnails: event.target.checked }))}/><span className="switch-track" aria-hidden="true"><span/></span></label>}
              {nativeThumbnails && <label className="islands-setting settings-row"><span className="islands-copy">
                <strong>Automatic folder sizes</strong><span>Visible folders in either pane</span></span>
                <input type="checkbox" role="switch" checked={appearance.automaticFolderSizes}
                  onChange={event => setAppearance(current => ({ ...current, automaticFolderSizes: event.target.checked }))}/>
                <span className="switch-track" aria-hidden="true"><span/></span>
              </label>}
              <div className="terminal-setting settings-row"><strong>Dock layout</strong><button type="button"
                onClick={() => { updateDockTarget(null); setDockLayout(defaultDockLayout()); setFolderSplitPreference(defaultFolderSplitPreference); }}>Reset layout</button></div>
              <div className="settings-row"><WorkspaceSettings native={native} tabs={workspaceTabs} other={workspaceOther}
                layout={{ dock: dockLayout, folderSplit: folderSplitPreference }} disabled={workspacesBlocked} onOpen={openNamedWorkspace}/></div>
            </div>
          </section>
          <ShortcutSettings overrides={shortcutOverrides} mac={macShortcuts} onChange={updateShortcuts}
            available={{ newFolder: fileActions.newFolder, terminal: terminalAvailable, systemSearch: indexedSearch }}
            systemSearchLabel={linuxNative ? "Search indexed files" : "Search this PC"}/>
          {native && <section className="settings-group" aria-labelledby="settings-system-title">
            <h3 className="settings-section-label" id="settings-system-title">System</h3>
            <div className="settings-group-card">
              {windowsNative && terminalAvailable && <section className="settings-row terminal-settings-card" aria-labelledby="terminal-settings-title">
                <div className="terminal-settings-header">
                  <h4 id="terminal-settings-title"><span className="terminal-settings-mark" aria-hidden="true"><Icon name="terminal" size={15}/></span>Terminal</h4>
                  <button className="terminal-wsl-link" type="button" title="Open the WSL setup guide" onClick={() => {
                    setTerminalSetupError(null);
                    void invoke("open_wsl_setup_guide").catch(error => setTerminalSetupError(String(error)));
                  }}>WSL setup<svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M8.5 3H13v4.5M13 3 6.5 9.5M13 9v3a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h3"/></svg></button>
                </div>
                <fieldset className="terminal-shell-setting" aria-label="Shell for new terminal sessions">
                  {([["powershell", "PowerShell"], ["cmd", "Command Prompt"]] as const).map(([shell, label]) =>
                    <label key={shell}><input type="radio" name="windows-terminal-shell" value={shell}
                      checked={windowsTerminalShell === shell} onChange={() => {
                        setWindowsTerminalShell(shell);
                        saveWindowsTerminalShell(shell);
                      }}/><span>{label}</span></label>)}
                </fieldset>
                {terminalState !== "closed" && terminalSessionShell !== windowsTerminalShell &&
                  <p className="terminal-setting-note" role="status">Applies to the next terminal session.</p>}
                {terminalSetupError && <p className="terminal-setting-note" role="alert">{terminalSetupError}</p>}
              </section>}
              <div className="settings-row"><UpdateSettings updater={updater} blocked={!mayInstallUpdate()} safeToInstall={mayInstallUpdate}/></div>
            </div>
          </section>}
        </div>
      </section>
    </PopupBackdrop>}
    {quickPreview && <PopupBackdrop className="quick-preview-backdrop" panel={previewDialogRef} dismiss={() => { if (!editingPhoto) closePreview(); }}>
      <section className="quick-preview-dialog" ref={previewDialogRef} role="dialog" aria-modal="true" aria-labelledby="quick-preview-title" aria-describedby="quick-preview-description" onKeyDown={event => {
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault(); event.stopPropagation();
          if (editingPhoto) { if (!savingPhoto) endPhotoEdit(); }
          else closePreview();
          return;
        }
        if (!editingPhoto && !document.activeElement?.closest(".quick-preview-media-player")
          && !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey &&
          (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
          event.preventDefault(); event.stopPropagation(); stepPreview(event.key === "ArrowLeft" ? "previous" : "next"); return;
        }
        if (event.key !== "Tab") return;
        const focusable = Array.from(previewDialogRef.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), .quick-preview-image-viewport, .pdf-quick-preview-page, .quick-preview-media-player:not([hidden])") || []);
        if (!focusable.length) return;
        if (event.shiftKey && document.activeElement === focusable[0]) { event.preventDefault(); focusable[focusable.length - 1].focus(); }
        else if (!event.shiftKey && document.activeElement === focusable[focusable.length - 1]) { event.preventDefault(); focusable[0].focus(); }
      }}>
        <div className="quick-preview-header"><div><span className="quick-preview-eyebrow">{native ? "QUICK PREVIEW" : "SYNTHETIC SAMPLE PREVIEW"}</span><h2 id="quick-preview-title" aria-live="polite">{quickPreview.item.name}</h2><p id="quick-preview-description">{typeLabel(quickPreview.item)} · {sizeLabel(quickPreview.item.size)}</p></div>
          <div className="quick-preview-controls">
            {!editingPhoto && previewAdjacent && (previewAdjacent.previous || previewAdjacent.next) && <div role="group" aria-label="Browse previews" className="quick-preview-navigation">
              <button type="button" className="icon-button" title="Previous preview (Left arrow)" aria-label="Previous preview" aria-keyshortcuts="ArrowLeft" aria-disabled={!previewAdjacent.previous} onClick={() => stepPreview("previous")}><Icon name="back"/></button>
              <button type="button" className="icon-button" title="Next preview (Right arrow)" aria-label="Next preview" aria-keyshortcuts="ArrowRight" aria-disabled={!previewAdjacent.next} onClick={() => stepPreview("next")}><Icon name="forward"/></button>
            </div>}
            {!editingPhoto && nativeFileManager && quickPreview.result?.status === "image" && quickPreview.result.dataUrl &&
              <button type="button" className="quick-preview-edit-photo" onClick={startPhotoEdit}>Edit photo</button>}
            {nativeThumbnails && isPdfPreview(quickPreview.item.name) &&
              <button type="button" className="quick-preview-edit-photo" onClick={() => {
                const item = quickPreview.item;
                closePreview();
                openFile(item);
              }}>Open in default app</button>}
            <IconButton icon="close" label={editingPhoto ? "Back to preview (Escape)" : "Close preview (Escape)"}
              className="preview-close" disabled={savingPhoto} onClick={editingPhoto ? endPhotoEdit : closePreview}/>
          </div>
        </div>
        <div className="quick-preview-content" aria-busy={!quickPreview.result && !quickPreview.error}>{quickPreview.error ? <div className="quick-preview-state" role="status"><strong>Preview unavailable</strong><span>{quickPreview.error}</span></div> : !quickPreview.result ? <div className="quick-preview-state"><div className="loading-mark"/><span>Opening preview…</span></div> : quickPreview.result.status === "image" && quickPreview.result.dataUrl ? (editingPhoto ? <PhotoEditor key={quickPreview.item.path} path={quickPreview.item.path} src={quickPreview.result.dataUrl} name={quickPreview.item.name} onCancel={endPhotoEdit} onBusy={setSavingPhoto}/> : <QuickPreviewImage key={quickPreview.item.path} src={quickPreview.result.dataUrl} name={quickPreview.item.name}/>) : quickPreview.result.status === "media"
          ? <MediaQuickPreview key={quickPreview.item.path} bytes={quickPreview.result.mediaBytes} format={quickPreview.result.format}/>
          : quickPreview.result.status === "pdf" && quickPreview.result.pdfBytes
          ? <PdfQuickPreview key={quickPreview.item.path} bytes={quickPreview.result.pdfBytes}/>
          : (quickPreview.result.status === "text" || quickPreview.result.status === "truncated") ? <>{quickPreview.result.status === "truncated" && <div className="quick-preview-limit" role="status">Showing the first 64 KB. The rest stays unopened.</div>}<pre className="quick-preview-text">{quickPreview.result.text || "This file is empty."}</pre></> : <div className="quick-preview-state" role="status"><Icon name={fileIcon(quickPreview.item)} size={36}/><strong>No preview available</strong></div>}</div>
        {nativeThumbnails && ["audio", "video"].includes(fileIcon(quickPreview.item)) &&
          <div className="quick-preview-media-footer">
            <button type="button" className="quick-preview-edit-photo" onClick={() => {
              const item = quickPreview.item;
              closePreview();
              openFile(item);
            }}>Open in default app</button>
          </div>}
      </section>
    </PopupBackdrop>}
    {actionDialog && !inlineRenaming && <PopupBackdrop className="action-backdrop" panel={actionDialogRef} dismiss={() => { if (!actionDialog.pending) closeAction(); }}>
      <section className="action-dialog" ref={actionDialogRef} role="dialog" aria-modal="true" aria-labelledby="action-title" aria-describedby="action-description" onKeyDown={event => {
        if (event.key !== "Tab") return;
        const focusable = Array.from(actionDialogRef.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)") || []);
        if (!focusable.length) return;
        if (event.shiftKey && document.activeElement === focusable[0]) { event.preventDefault(); focusable[focusable.length - 1].focus(); }
        else if (!event.shiftKey && document.activeElement === focusable[focusable.length - 1]) { event.preventDefault(); focusable[0].focus(); }
      }}>
        <div className="action-heading"><div><h2 id="action-title">{actionDialog.results ? "Action results" : actionDialog.kind === "rename" ? "Rename file" : actionDialog.kind === "desktop-entry" ? "Create .desktop file" : actionDialog.kind === "copy" ? "Copy file" : actionDialog.kind === "duplicate" ? "Duplicate file" : actionDialog.kind === "move" ? (actionDialog.items.length > 1 ? "Move items" : actionDialog.item.kind === "folder" ? "Move folder" : "Move file") : `Move to ${trashName}`}</h2></div><IconButton icon="close" label="Cancel file action" onClick={closeAction} disabled={actionDialog.pending}/></div>
        <p id="action-description" className="action-description">{actionDialog.results ? `${actionDialog.results.filter(result => result.ok).length} of ${actionDialog.items.length} completed.` : actionDialog.items.length > 1 ? actionDialog.kind === "trash" ? `Move ${actionDialog.items.length} items to the ${trashName}?` : `Choose a destination for ${actionDialog.items.length} items. Conflicts stay at the source.` : actionDialog.kind === "desktop-entry" ? <>Points to <strong>{actionDialog.item.name}</strong> at its current path.</> : actionDialog.kind === "copy" ? <>Choose a name and destination for <strong>{actionDialog.item.name}</strong>.</> : actionDialog.kind === "duplicate" ? <>Create a copy of <strong>{actionDialog.item.name}</strong> in this folder.</> : actionDialog.kind === "trash" ? <>Move <strong>{actionDialog.item.name}</strong> to the {trashName}?</> : <>Choose a new {actionDialog.kind === "rename" ? "name" : "folder"} for <strong>{actionDialog.item.name}</strong>.</>}</p>
        {actionDialog.kind === "trash" && !actionDialog.results && actionDialog.items.length > 1 &&
          <ul className="action-results" aria-label="Items to delete">{actionDialog.items.map((item, index) => {
            const check = actionDialog.trashReview?.[index];
            return <li key={item.path} className={typeof check === "string" ? "failed" : undefined}><strong>{item.name}</strong><span>{typeof check === "string" ? check : typeLabel(item)}</span></li>;
          })}</ul>}
        {actionDialog.kind === "trash" && !actionDialog.results && actionDialog.items.length === 1 && typeof actionDialog.trashReview?.[0] === "string" &&
          <p className="action-error" role="alert">{actionDialog.trashReview[0]}</p>}
        {!actionDialog.results && (actionDialog.kind === "rename" || actionDialog.kind === "copy" || actionDialog.kind === "desktop-entry") && <label className="action-label">File name<input className="action-input action-initial-focus" value={actionDialog.name} disabled={actionDialog.pending} onChange={event => setActionDialog(current => current ? { ...current, name: event.target.value, error: null } : null)} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); void submitAction(); } }}/></label>}
        {!actionDialog.results && (windowsNative || linuxNative) && (actionDialog.kind === "move" || actionDialog.kind === "desktop-entry") && <div className="cross-move-path">
          <label htmlFor="move-destination-path">Go to destination</label>
          <input id="move-destination-path" className="action-input" placeholder={windowsNative ? "D:\\Folder" : "/mnt/Drive/Folder"}
            value={moveDestinationText} onChange={event => {
              const destinationDraft = event.currentTarget.value;
              setActionDialog(current => current && (current.kind === "move" || current.kind === "desktop-entry") ? { ...current, destinationDraft, error: null } : current);
            }}
            disabled={actionDialog.pending || actionDialog.browsing} spellCheck={false}
            onKeyDown={event => {
              if (event.key === "Enter" && moveDestinationText.trim()) {
                event.preventDefault(); event.stopPropagation(); browseMoveFolder(moveDestinationText.trim());
              }
            }}/>
          <button type="button" className="action-cancel" disabled={!moveDestinationText.trim() || actionDialog.pending || actionDialog.browsing}
            onClick={() => browseMoveFolder(moveDestinationText.trim())}>Go</button>
        </div>}
        {!actionDialog.results && actionDialog.kind === "move" && !awaitingMoveDestination && currentMountReview?.error &&
          <p className="file-action-error" role="alert">{currentMountReview.error}</p>}
        {!actionDialog.results && crossDriveMove && !crossDriveView && <p className="cross-move-note">
          Originals are kept in a recovery folder on the source drive after verification.
        </p>}
        {crossDriveView && <TransferProgress item={crossDriveView.name} index={crossDriveView.index} total={crossDriveView.total}
          stage={crossDriveView.stopping ? "Stopping" : crossDriveView.progress?.phase === "publishing" ? "Finishing" :
            crossDriveView.progress?.phase === "verifying" ? "Verifying" : "Copying"}
          percent={crossDriveView.stopping ? undefined : crossDrivePercent(crossDriveView.progress)}/>}
        {!actionDialog.results && (actionDialog.kind === "move" || actionDialog.kind === "copy" || actionDialog.kind === "desktop-entry") && <div className="destination-picker"><div className="destination-heading"><span>{awaitingMoveDestination ? "Previous destination" : "Destination"}</span><button type="button" onClick={() => homePath && browseMoveFolder(homePath)} disabled={actionDialog.pending || actionDialog.browsing}>Home</button></div><div className="destination-path" title={actionDialog.destination ? displayPath(actionDialog.destination.path) : undefined}>{actionDialog.destination ? displayPath(actionDialog.destination.path) : "No folder selected"}</div>{awaitingMoveDestination && actionDialog.destination &&
          <button type="button" className="destination-row" onClick={() => browseMoveFolder(actionDialog.destination!.path)}
            disabled={actionDialog.pending || actionDialog.browsing}>Use previous folder</button>}<div className="destination-list">{actionDialog.destination?.parent && <button type="button" className="destination-row action-initial-focus" onClick={() => browseMoveFolder(actionDialog.destination!.parent!)} disabled={actionDialog.pending || actionDialog.browsing}><Icon name="up" size={16}/> Parent folder</button>}{actionDialog.destination?.entries.filter(entry => entry.kind === "folder").map(entry => <button type="button" className="destination-row" data-folder-name={entry.name} key={entry.path} onClick={() => browseMoveFolder(entry.path)} disabled={actionDialog.pending || actionDialog.browsing}><Icon name="folder" size={16}/><span>{entry.name}</span><Icon name="forward" size={13}/></button>)}{!actionDialog.destination?.entries.some(entry => entry.kind === "folder") && !actionDialog.destination?.parent && <p className="destination-empty">No folders here.</p>}</div></div>}
        {!actionDialog.results && moveNameEditor && <label className="action-label">{moveNameTaken ? "That name is taken. Move with a different name:" : "New name"}
          <input className="action-input" value={actionDialog.name} disabled={actionDialog.pending || actionDialog.browsing}
            onChange={event => setActionDialog(current => current ? { ...current, name: event.target.value, error: null } : null)}
            onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); void submitAction(); } }}/>
        </label>}
        {!actionDialog.results && moveConflicts > 0 && actionDialog.items.length > 1 && <p className="action-description" role="status">{moveConflicts} {moveConflicts === 1 ? "name is" : "names are"} already taken in this folder. Those items will stay where they are.</p>}
        {actionDialog.results && <ul className="action-results" aria-live="polite">{actionDialog.results.map(result => <li key={result.name} className={result.ok ? "ok" : "failed"}><strong>{result.name}</strong><span>{result.message}</span></li>)}</ul>}{actionDialog.error && <p className="action-error" role="alert">{actionDialog.error}</p>}
        <div className="action-footer"><button type="button" className={`action-cancel ${actionDialog.kind === "trash" ? "action-initial-focus" : ""}`} onClick={crossDriveView ? stopCrossDrive : closeAction} disabled={crossDriveView
          ? crossDriveView.stopping || (crossDriveView.index === crossDriveView.total && crossDriveView.progress?.phase === "publishing")
          : actionDialog.pending}>{actionDialog.results ? "Done" : "Cancel"}</button>{!actionDialog.results && <button type="button" className={`action-submit ${actionDialog.kind === "trash" ? "action-submit-trash" : ""}`} onClick={() => void submitAction()} disabled={actionDialog.pending || actionDialog.browsing || (actionDialog.kind === "trash" && windowsNative && !actionDialog.trashReview?.some(check => typeof check !== "string")) || awaitingMoveDestination || (actionDialog.kind === "move" && (checkingMoveMount || Boolean(currentMountReview?.error))) || (actionDialog.kind === "rename" && (!actionDialog.name.trim() || actionDialog.name === actionDialog.item.name)) || (actionDialog.kind === "move" && (!actionDialog.destination || actionDialog.destination.path === folder?.path || actionDialog.items.some(entry => entry.kind === "folder" && blockedFolderMove(entry.path, actionDialog.destination!.path)))) || ((actionDialog.kind === "copy" || actionDialog.kind === "desktop-entry") && (!actionDialog.destination || !actionDialog.name.trim())) || (moveNameEditor && (moveNameTaken || !actionDialog.name.trim()))}>{actionDialog.pending ? "Working…" : actionDialog.kind === "rename" ? "Rename" : actionDialog.kind === "desktop-entry" ? "Create file" : actionDialog.kind === "copy" ? "Copy here" : actionDialog.kind === "duplicate" ? "Duplicate" : actionDialog.kind === "move" ? (actionDialog.items.length > 1 ? actionDialog.items.every(item => item.kind === "folder") ? "Move non-conflicting folders" : actionDialog.items.every(item => item.kind === "file") ? "Move non-conflicting files" : "Move non-conflicting items" : moveNameEditor ? "Move with this name" : "Move here") : windowsNative && !actionDialog.trashReview ? "Checking…" : `Move to ${trashName}`}</button>}</div>
      </section>
    </PopupBackdrop>}
    {newFolderDialog && <PopupBackdrop className="action-backdrop" panel={newFolderDialogRef} dismiss={() => { if (!newFolderDialog.pending) closeNewFolder(); }}>
      <section className="action-dialog" ref={newFolderDialogRef} role="dialog" aria-modal="true" aria-labelledby="new-folder-title" aria-describedby="new-folder-description" onKeyDown={event => {
        if (event.key !== "Tab") return;
        const focusable = Array.from(newFolderDialogRef.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)") || []);
        if (!focusable.length) return;
        if (event.shiftKey && document.activeElement === focusable[0]) { event.preventDefault(); focusable[focusable.length - 1].focus(); }
        else if (!event.shiftKey && document.activeElement === focusable[focusable.length - 1]) { event.preventDefault(); focusable[0].focus(); }
      }}>
        <div className="action-heading"><div><h2 id="new-folder-title">New folder</h2></div><IconButton icon="close" label="Cancel new folder" onClick={closeNewFolder} disabled={newFolderDialog.pending}/></div>
        <p id="new-folder-description" className="action-description">In <strong>{folder?.name}</strong></p>
        <label className="action-label">Folder name<input className="action-input" value={newFolderDialog.name} disabled={newFolderDialog.pending} onChange={event => setNewFolderDialog(current => current ? { ...current, name: event.target.value, error: null } : null)} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); void submitNewFolder(); } }}/></label>
        {newFolderDialog.error && <p className="action-error" role="alert">{newFolderDialog.error}</p>}
        <div className="action-footer"><button type="button" className="action-cancel" onClick={closeNewFolder} disabled={newFolderDialog.pending}>Cancel</button><button type="button" className="action-submit" onClick={() => void submitNewFolder()} disabled={newFolderDialog.pending || !newFolderDialog.name.trim()}>{newFolderDialog.pending ? "Creating…" : "Create folder"}</button></div>
      </section>
    </PopupBackdrop>}
  </div>;
}
export default App;
