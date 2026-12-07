import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { checkForUpdate, type UpdateResult } from "./updateCheck";
import "./UpdateSettings.css";

type State = { kind: "idle" } | { kind: "checking" } | { kind: "result"; result: UpdateResult } | { kind: "error"; message: string };

export function UpdateSettings() {
  const [state, setState] = useState<State>({ kind: "idle" });
  const [openError, setOpenError] = useState<string | null>(null);
  const pending = useRef<AbortController | null>(null);

  useEffect(() => () => { const controller = pending.current; pending.current = null; controller?.abort(); }, []);

  const check = async () => {
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    setOpenError(null);
    setState({ kind: "checking" });
    const timeout = window.setTimeout(() => controller.abort(), 8000);
    try {
      const result = await checkForUpdate(await getVersion(), controller.signal);
      if (!controller.signal.aborted) setState({ kind: "result", result });
    } catch {
      if (pending.current === controller) setState({ kind: "error", message: "Couldn’t check for updates. Try again." });
    } finally {
      window.clearTimeout(timeout);
      if (pending.current === controller) pending.current = null;
    }
  };

  const openRelease = (tag: string) => {
    setOpenError(null);
    void invoke<void>("open_update_release", { tag }).catch(() => setOpenError("Couldn’t open the release page."));
  };

  const result = state.kind === "result" ? state.result : null;

  return <section aria-labelledby="updates-settings-title" className="update-settings">
    <div className="update-settings-row">
      <h3 id="updates-settings-title">Updates</h3>
      <button type="button" disabled={state.kind === "checking"} onClick={() => void check()}>{state.kind === "checking" ? "Checking…" : "Check for updates"}</button>
    </div>
    {result && <div role="status" className="update-settings-result">
      {result.kind === "available" ? <><span>Version {result.version} is available.</span><button type="button" onClick={() => openRelease(result.tag)}>View release</button></>
        : result.kind === "current" ? <span>Version {result.version} is up to date.</span>
          : <span>Version {result.version} can’t be compared with tagged releases.</span>}
    </div>}
    {state.kind === "error" && <p role="alert">{state.message}</p>}
    {openError && <p role="alert">{openError}</p>}
  </section>;
}
