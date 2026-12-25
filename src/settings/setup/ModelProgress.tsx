import type { InstallEvent } from "../../shared/bindings/InstallEvent";
import { modelName, modelSize } from "../../shared/modelPresets";
import { progressPercent } from "../state/installation";

function phaseLabel(phase: string, preset: string | null): string {
  const size = preset ? modelSize(preset) : undefined;
  switch (phase) {
    case "starting": return "準備しています";
    case "downloading": return `ダウンロード中（${size ? `${size}。` : ""}回線によっては数分〜数十分かかります）`;
    case "copying": return "モデルをコピー中";
    case "verifying": return "ファイルを検査中";
    default: return "処理中";
  }
}

/** The progress of the model being installed, wherever its button is (review 2026-12, G-18).
 *  `preset`: the model being installed, or null when not known (after a restart). */
export function ModelProgress({ preset, progress, onCancel }: {
  preset: string | null;
  progress: InstallEvent | null;
  onCancel: () => void;
}) {
  const percent = progressPercent(progress);
  const name = preset ? modelName(preset) : undefined;
  return <>
    <p role="status">{name ? `${name}: ` : ""}{phaseLabel(progress?.phase ?? "starting", preset)}{percent === null ? "…" : `（${percent}%）`}</p>
    <progress max={100} value={percent ?? undefined} aria-label="モデル導入の進み具合" />
    <p className="detail">取り消しても、ダウンロード中の通信はすぐには止まりません。ダウンロードが終わった時点で取り消しが効き、モデルは導入されません。</p>
    <button type="button" onClick={onCancel}>導入を取り消す</button>
  </>;
}
