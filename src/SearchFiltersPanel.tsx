import { useId, useState, type CSSProperties, type ReactNode } from "react";
import { countSearchFilters, emptyFilters, maxSearchExtensionInput, searchSizeUnits, type SearchFilterDraft, type SearchKind } from "./folderSearchFilters";
import { StyledSelect } from "./StyledSelect";
import { ThemedDatePicker } from "./ThemedDatePicker";
import "./SearchFiltersPanel.css";

const searchKinds = [["any", "Any"], ["files", "Files"], ["folders", "Folders"]] as const;
const unitOptions = searchSizeUnits.map(value => ({ value, label: value }));

export function SearchFiltersPanel({ draft, onChange, onReset, disabled, allowFolders = true, hiddenOption }: {
  draft: SearchFilterDraft;
  onChange: (draft: SearchFilterDraft) => void;
  onReset?: () => void;
  disabled: boolean;
  allowFolders?: boolean;
  hiddenOption?: { checked: boolean; changed: boolean; onChange: (checked: boolean) => void };
}) {
  const [expanded, setExpanded] = useState(false);
  const panel = useId();
  const type = useId();
  const count = countSearchFilters(draft) + Number(Boolean(hiddenOption?.changed));
  const foldersOnly = draft.kind === "folders";
  const kinds = allowFolders ? searchKinds : searchKinds.slice(0, 2);
  const selectedKind = Math.max(0, kinds.findIndex(([kind]) => kind === draft.kind));
  const chooseKind = (kind: SearchKind) => onChange(kind === "folders"
    ? { ...draft, kind, extension: "", minimumSize: "", maximumSize: "" } : { ...draft, kind });
  const sizeField = (label: string, size: "minimumSize" | "maximumSize", unit: "unit" | "maximumUnit"): ReactNode =>
    <div className="search-size-filter">
      <label>{label}
        <input inputMode="decimal" value={draft[size]} maxLength={24} placeholder="No limit" disabled={foldersOnly}
          autoComplete="off" onChange={event => onChange({ ...draft, [size]: event.currentTarget.value })}/>
      </label>
      <StyledSelect label={label + " unit"} className="search-size-unit" value={draft[unit]}
        disabled={disabled || foldersOnly} onChange={value => onChange({ ...draft, [unit]: value })} options={unitOptions}/>
    </div>;

  return <div className="search-filters">
    <SearchDisclosure label="Filters" count={count} panel={panel} expanded={expanded}
      onToggle={() => setExpanded(value => !value)}
      icon={<path d="M3 5h14M5.5 10h9M8 15h4"/>}/>
    <fieldset id={panel} className="search-filters-grid search-disclosure-content" hidden={!expanded} disabled={disabled}>
      <legend className="sr-only">Search filters</legend>
      <fieldset className="search-kind-filter">
        <legend>Type</legend>
        <div className="search-kind-options" style={{ "--kind-segments": kinds.length, "--kind-index": selectedKind } as CSSProperties}>
          {kinds.map(([kind, label]) =>
            <label key={kind}><input type="radio" name={type} value={kind} checked={draft.kind === kind}
              onChange={() => chooseKind(kind)}/><span>{label}</span></label>)}
        </div>
      </fieldset>
      <ThemedDatePicker label="Modified since" value={draft.modifiedSince} disabled={disabled}
        onChange={value => onChange({ ...draft, modifiedSince: value })}/>
      <label className="search-extensions-filter">Extensions
        <input value={draft.extension} maxLength={maxSearchExtensionInput} placeholder=".pdf, .png, .jpg"
          disabled={foldersOnly} autoComplete="off" spellCheck={false}
          onChange={event => onChange({ ...draft, extension: event.currentTarget.value })}/>
      </label>
      {sizeField("Minimum file size", "minimumSize", "unit")}
      {sizeField("Maximum file size", "maximumSize", "maximumUnit")}
      {(hiddenOption || count > 0) && <div className="search-filter-footer">
        {hiddenOption && <label><input type="checkbox" checked={hiddenOption.checked}
          onChange={event => hiddenOption.onChange(event.currentTarget.checked)}/>Include hidden items</label>}
        {count > 0 && <button type="button" className="folder-search-reset" onClick={() => {
          onChange(emptyFilters);
          onReset?.();
        }}>Clear filters</button>}
      </div>}
    </fieldset>
  </div>;
}

export function SearchDisclosure({ label, count, panel, expanded, onToggle, icon }: {
  label: string; count: number; panel: string; expanded: boolean; onToggle: () => void; icon: ReactNode;
}) {
  return <button type="button" className="search-filters-toggle" aria-expanded={expanded} aria-controls={panel}
    onClick={onToggle}>
    <svg aria-hidden="true" viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor"
      strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">{icon}</svg>
    {label}{count > 0 && <span className="search-filters-count">{count}</span>}
    <svg className="search-filters-chevron" aria-hidden="true" viewBox="0 0 12 12" width="12" height="12"
      fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round">
      <path d="m3 4.5 3 3 3-3"/>
    </svg>
  </button>;
}
