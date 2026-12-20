import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { checkForUpdate, type UpdateResult } from "./updateCheck";
import type { AppUpdater } from "./useAppUpdater";
import "./UpdateSettings.css";

type State = { kind: "idle" } | { kind: "checking" } | { kind: "result"; result: UpdateResult } | { kind: "error"; message: string };

function ManualUpdateSettings() {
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

export function UpdateSettings({ updater, blocked, safeToInstall }: {
  updater: AppUpdater;
  blocked: boolean;
  safeToInstall: () => boolean;
}) {
  if (updater.enabled === false) return <ManualUpdateSettings/>;
  if (updater.enabled === null) return null;

  const { state } = updater;
  const busy = state.kind === "downloading" || state.kind === "installing";
  const showCheck = !busy && state.kind !== "restart";

  return <section aria-labelledby="updates-settings-title" className="update-settings">
    <div className="update-settings-row">
      <h3 id="updates-settings-title">Updates</h3>
      {showCheck && <button type="button" disabled={state.kind === "checking"}
        onClick={() => void updater.checkNow()}>{state.kind === "checking" ? "Checking…" : "Check for updates"}</button>}
    </div>
    <label className="update-settings-auto">
      <input type="checkbox" checked={updater.autoCheck} disabled={busy}
        onChange={event => updater.setAutomatic(event.target.checked)}/>
      Check automatically
    </label>
    {state.kind === "current" && <p role="status">Wanderer is up to date.</p>}
    {state.kind === "available" && <>
      <div className="update-settings-result">
        <span role="status">Version {state.version} is available.</span>
        <button type="button" disabled={blocked} onClick={() => void updater.install(safeToInstall)}>Update and restart</button>
      </div>
      {blocked && <p>Finish file operations, save edits, and close the terminal before updating.</p>}
    </>}
    {state.kind === "downloading" && <div className="update-settings-result">
      <span role="status">Downloading update</span>
      <progress aria-label="Update download" max={100} value={state.percent ?? undefined}/>
    </div>}
    {state.kind === "installing" && <p role="status">Installing update…</p>}
    {state.kind === "restart" && <div className="update-settings-result">
      <span role="status">Update installed.</span>
      <button type="button" disabled={blocked} onClick={() => { if (safeToInstall()) void updater.restart(); }}>Restart Wanderer</button>
    </div>}
    {state.kind === "error" && <p role="alert">{state.message}</p>}
  </section>;
}
