type TransferProgressProps = {
  item: string;
  stage: "Copying" | "Moving" | "Verifying" | "Finishing" | "Stopping";
  index: number;
  total: number;
  percent?: number;
};

export function TransferProgress({ item, stage, index, total, percent }: TransferProgressProps) {
  return <div className="transfer-progress">
    <div role="status">
      <strong title={item}>{item}</strong>
      <span>{stage}{total > 1 && ` · ${index} of ${total}`}</span>
    </div>
    <progress aria-label={`${stage} current item`} max={100} value={percent}/>
  </div>;
}
