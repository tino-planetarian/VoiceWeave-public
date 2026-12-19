import { useState } from "react";
import { progressPercent, type CudaOutcome, type CudaProgress } from "./GpuPanel";
import { modelName, modelSize } from "./shared/modelPresets";

export type ModelAvailability = { preset: string; files_present: boolean; location: "managed" | "development" | null };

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
  progress: CudaProgress | null;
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

type Props = {
  standard: ModelAvailability | undefined;
  installing: boolean;
  /** The model being installed (null: not known). */
  installingPreset?: string | null;
  progress: CudaProgress | null;
  outcome: CudaOutcome;
  onDownload: () => void;
  onImport: (folder: string) => void;
  onCancel: () => void;
  /** No NVIDIA GPU was found: the standard model is slow here (review 2026-12-17, A5-05). */
  noNvidiaGpu?: boolean;
};

export function ModelPanel({ standard, installing, installingPreset = "standard", progress, outcome, onDownload, onImport, onCancel, noNvidiaGpu = false }: Props) {
  const [folder, setFolder] = useState("");
  let body;
  if (installing) {
    body = <>
      <ModelProgress preset={installingPreset} progress={progress} onCancel={onCancel} />
      {installingPreset === "standard" && <p className="detail">完了すると、自動で認識エンジンを準備します。</p>}
    </>;
  } else if (standard?.files_present && standard.location === "managed") {
    body = <p role="status" className="status ok">標準モデル（turbo）は導入済みです。</p>;
  } else {
    body = <>
      {standard?.files_present
        ? <p>いまは開発用フォルダーのモデルを使っています。アプリ専用の保存先に導入すると、開発用フォルダーがなくても使えます。</p>
        : <p>音声認識には標準モデル（turbo、約1.6GB）が必要です。配布元から取得するか、同じモデルが入ったフォルダーからコピーして導入します。どちらの場合も、ファイルを検査してから使います。</p>}
      {!standard?.files_present && noNvidiaGpu && <p className="detail warning">このPCにはNVIDIAのGPUが見つからないため、標準モデルは話し終えてから入力されるまで十数秒かかります。CPU向けの「Parakeet 日本語」（約0.6GB、この下の「認識プリセット」から導入）か、「クラウドで認識（Groq）」がおすすめです。</p>}
      <button type="button" onClick={onDownload}>ダウンロードして導入する</button>
      <label className="folder-import">
        コピー元のフォルダー
        <input type="text" value={folder} placeholder="例: D:\models\standard\…" spellCheck={false}
          onChange={(event) => setFolder(event.target.value)} />
      </label>
      <button type="button" disabled={!folder.trim()} onClick={() => onImport(folder.trim())}>このフォルダーからコピーして導入する</button>
    </>;
  }
  return (
    <section className="panel" aria-labelledby="model-title">
      <h2 id="model-title">認識モデル</h2>
      {body}
      {outcome === "failed" && <p role="alert" className="status">導入できませんでした。通信状況・空き容量・コピー元のフォルダーを確認して、もう一度お試しください。</p>}
      {outcome === "cancelled" && <p className="detail">導入を取り消しました。何も変更していません。</p>}
      {outcome === "installed" && <p className="detail">導入しました。認識エンジンを準備しています。</p>}
    </section>
  );
}
