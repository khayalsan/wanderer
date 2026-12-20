import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, type ReactNode } from "react";

const devInspection = import.meta.env.DEV && import.meta.env.VITE_WANDERER_DEV_MAPPED_SHARE_INSPECTION === "1";

type Inspection =
  | { kind: "checking"; drive: string }
  | { kind: "checked" | "error"; drive: string; text: string };

export function MappedShareInspection({ rows, visible, checking, windows, inventoryRevision, glyph }: {
  rows: { name: string; detail: string }[];
  visible: boolean;
  checking: boolean;
  windows: boolean;
  inventoryRevision: number;
  glyph: ReactNode;
}) {
  const [inspection, setInspection] = useState<(Inspection & { inventoryRevision: number })>();
  const generation = useRef(0);
  const timeout = useRef<number | undefined>(undefined);
  const enabled = devInspection && windows;

  useEffect(() => {
    ++generation.current;
    window.clearTimeout(timeout.current);
    setInspection(undefined);
  }, [visible, inventoryRevision]);

  useEffect(() => () => {
    ++generation.current;
    window.clearTimeout(timeout.current);
  }, []);

  async function checkMapping(drive: string) {
    if (!enabled || !visible || checking || (inspection?.inventoryRevision === inventoryRevision && inspection.kind === "checking")) return;
    const attempt = ++generation.current;
    setInspection({ kind: "checking", drive, inventoryRevision });
    timeout.current = window.setTimeout(() => {
      if (generation.current !== attempt) return;
      ++generation.current;
      setInspection({ kind: "error", drive, inventoryRevision, text: "The mapping check timed out." });
    }, 5_000);
    try {
      const text = await invoke<string>("inspect_windows_mapping", { drive });
      if (generation.current === attempt) setInspection({ kind: "checked", drive, inventoryRevision, text });
    } catch (error: unknown) {
      if (generation.current === attempt) setInspection({
        kind: "error", drive, inventoryRevision, text: typeof error === "string" ? error : "Couldn’t check the mapping.",
      });
    } finally {
      if (generation.current === attempt) window.clearTimeout(timeout.current);
    }
  }

  return <ul className="mapped-shares" aria-label="Windows mapped drives">
    {rows.map(row => {
      const status = inspection?.inventoryRevision === inventoryRevision && inspection.drive === row.name ? inspection : undefined;
      return <li key={row.name} title={enabled ? undefined : row.name + " · " + row.detail}>
        {glyph}
        <span className="drive-place-copy">
          <span>{row.name}</span><small>{row.detail}</small>
          {enabled && <button className="mapped-share-inspect" type="button" tabIndex={visible ? 0 : -1}
            aria-label={"Check mapping for " + row.name} aria-disabled={checking || (inspection?.inventoryRevision === inventoryRevision && inspection.kind === "checking")}
            onClick={() => void checkMapping(row.name)}>Check mapping</button>}
          {enabled && visible && !checking && status && <small className="mapped-share-inspection-status" role="status">
            {status.kind === "checking" ? "Checking mapping…"
              : status.kind === "checked" ? <>Windows maps this drive to <bdi>{status.text}</bdi>.</>
              : status.text}
          </small>}
        </span>
      </li>;
    })}
  </ul>;
}
