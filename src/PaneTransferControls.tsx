import "./PaneTransferControls.css";

export type TransferPane = { path: string; name: string };
export type PaneTransferMode = "copy" | "move";

export function PaneTransferControls({ destination, disabled, onTransfer }: {
  destination: TransferPane | null;
  disabled: boolean;
  onTransfer: (mode: PaneTransferMode) => void;
}) {
  return <div className="pane-transfer-controls" role="group" aria-label="Transfer to other pane">
    <button type="button" className="new-folder-button" aria-haspopup="dialog" disabled={disabled}
      aria-label="Copy to other pane" title={destination ? `Copy to ${destination.name}` : "Copy to other pane"}
      onClick={() => onTransfer("copy")}>Copy to other pane</button>
    <button type="button" className="new-folder-button" aria-haspopup="dialog" disabled={disabled}
      aria-label="Move to other pane" title={destination ? `Move to ${destination.name}` : "Move to other pane"}
      onClick={() => onTransfer("move")}>Move to other pane</button>
  </div>;
}
