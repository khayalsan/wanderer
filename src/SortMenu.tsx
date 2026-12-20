import { StyledSelect } from "./StyledSelect";
import type { SortKey } from "./sortEntries";
import "./SortMenu.css";

const choices = [
  { value: "name", label: "Name" }, { value: "modified", label: "Modified" },
  { value: "size", label: "Size" }, { value: "kind", label: "Kind" },
] as const;

export function SortMenu({ value, onChange }: { value: SortKey; onChange: (key: SortKey) => void }) {
  return <StyledSelect label="Sort files by" prefix="Sort" className="sort-picker"
    value={value} onChange={onChange} options={choices}/>;
}
