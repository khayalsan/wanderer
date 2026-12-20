import "./FolderSize.css";

export function FolderSizeAction({ scanning, onToggle, otherPane = false }: {
  scanning: boolean;
  onToggle: () => void;
  otherPane?: boolean;
}) {
  const label = `${scanning ? "Stop calculating" : "Calculate"} folder sizes${otherPane ? " in other pane" : ""}`;
  return <button type="button" className="new-folder-button folder-toolbar-action folder-list-sizes"
    data-scanning={scanning} aria-label={label} title={label} onClick={onToggle}>
    <span className="folder-size-action-symbol" aria-hidden="true">
      <svg className="folder-size-action-idle" viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round">
        <rect x="3.5" y="1.8" width="9" height="12.4" rx="1.7"/><path d="M6 5h4M6 8h.25M9.75 8H10M6 11h.25M9.75 11H10"/>
      </svg>
      <svg className="folder-size-action-active" viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round">
        <path className="folder-size-action-spinner" d="M8 2A6 6 0 1 1 2 8"/><rect x="6.2" y="6.2" width="3.6" height="3.6" rx=".45"/>
      </svg>
    </span>
    <span>Sizes</span>
  </button>;
}
