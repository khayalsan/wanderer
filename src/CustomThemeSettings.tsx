import { useId, useState } from "react";
import { parseHexColor, type CustomColors } from "./appearance";
import "./CustomThemeSettings.css";

const fields = [
  ["workspace", "Workspace"], ["panels", "Panels"], ["text", "Text"], ["accent", "Accent"],
] as const;

function ColorField({ label, value, onChange }: {
  label: string; value: string; onChange: (color: string) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const errorId = useId();
  const pick = (color: string) => {
    setDraft(null);
    setInvalid(false);
    const parsed = parseHexColor(color);
    if (parsed) onChange(parsed);
  };
  const finish = () => {
    if (draft !== null && !parseHexColor(draft)) {
      setInvalid(true);
      return;
    }
    setDraft(null);
    setInvalid(false);
  };
  return <div className="custom-color">
    <span>{label}</span>
    <div className="custom-color-controls">
      <input type="color" value={value} aria-label={`${label} color`}
        onInput={event => pick(event.currentTarget.value)} onChange={event => pick(event.currentTarget.value)}/>
      <input type="text" value={draft ?? value.toUpperCase()} maxLength={7} spellCheck={false}
        autoComplete="off" aria-label={`${label} hex`} aria-invalid={invalid} aria-describedby={invalid ? errorId : undefined}
        title="Enter a six-digit hex color." onChange={event => {
          const next = event.currentTarget.value;
          setDraft(next);
          setInvalid(false);
          const parsed = parseHexColor(next);
          if (parsed) onChange(parsed);
        }} onBlur={finish} onKeyDown={event => { if (event.key === "Enter") { event.preventDefault(); finish(); } }}/>
    </div>
    {invalid && <small id={errorId} role="status">Use six hex digits.</small>}
  </div>;
}

export function CustomThemeSettings({ colors, onChange, onReset, adjusted }: {
  colors: CustomColors; onChange: (color: keyof CustomColors, value: string) => void;
  onReset: () => void; adjusted: boolean;
}) {
  const [reset, setReset] = useState(0);
  return <fieldset className="custom-theme-settings">
    <legend>Custom colors</legend>
    <div className="custom-color-grid" key={reset}>
      {fields.map(([key, label]) => <ColorField key={key} label={label} value={colors[key]} onChange={value => onChange(key, value)}/>)}
    </div>
    <div className="custom-color-footer">
      <button type="button" onClick={() => { onReset(); setReset(current => current + 1); }}>Reset colors</button>
      {adjusted && <span>Some colors adjusted for contrast.</span>}
    </div>
  </fieldset>;
}
