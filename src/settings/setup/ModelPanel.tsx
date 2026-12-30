import { useState } from "react";
import type { ModelAvailability } from "../../shared/bindings/ModelAvailability";
import { Group } from "../fields/Group";
import type { Installation } from "../state/installation";
import { ModelProgress } from "./ModelProgress";

type Props = {
  standard: ModelAvailability | undefined;
  installation: Installation;
  /** The model being installed (null: not known). */
  installing: string | null;
  onDownload: () => void;
  onImport: (folder: string) => void;
  onCancel: () => void;
  /** No NVIDIA GPU was found: the standard model is slow here (review 2026-12-17, A5-05). */
  noNvidiaGpu: boolean;
};

/** The standard model: downloaded, or copied from a folder that already has it. */
export function ModelPanel({ standard, installation, installing, onDownload, onImport, onCancel, noNvidiaGpu }: Props) {
  const { running, progress, outcome } = installation;
  const [folder, setFolder] = useState("");
  let body;
  if (running) {
    body = <>
      <ModelProgress preset={installing} progress={progress} onCancel={onCancel} />
      {installing === "standard" && <p className="detail">完了すると、自動で認識エンジンを準備します。</p>}
    </>;
  } else if (standard?.files_present && standard.location === "managed") {
    body = <p role="status" className="status ok">標準モデル（turbo）は導入済みです。</p>;
  } else {
    body = <>
      {standard?.files_present
        ? <p>いまは開発用フォルダーのモデルを使っています。アプリ専用の保存先に導入すると、開発用フォルダーがなくても使えます。</p>
        : <p>音声認識には標準モデル（turbo、約1.6GB）が必要です。配布元から取得するか、同じモデルが入ったフォルダーからコピーして導入します。どちらの場合も、ファイルを検査してから使います。</p>}
      {!standard?.files_present && noNvidiaGpu && <p className="detail warning">このPCにはNVIDIAのGPUが見つからないため、標準モデルは話し終えてから入力されるまで十数秒かかります。CPU向けの「Parakeet 日本語」（約0.6GB、この下の「認識プリセット」から導入）か、「クラウドで認識（Groq）」がおすすめです。</p>}
      <button type="button" className={standard?.files_present ? undefined : "primary"} onClick={onDownload}>ダウンロードして導入する</button>
      <label className="stacked">
        コピー元のフォルダー
        <input type="text" value={folder} placeholder="例: D:\models\standard\…" spellCheck={false}
          onChange={(event) => setFolder(event.target.value)} />
      </label>
      <button type="button" disabled={!folder.trim()} onClick={() => onImport(folder.trim())}>このフォルダーからコピーして導入する</button>
    </>;
  }
  return (
    <Group id="model-title" title="認識モデル"><div className="row">
      {body}
      {outcome === "failed" && <p role="alert" className="field-error">導入できませんでした。通信状況・空き容量・コピー元のフォルダーを確認して、もう一度お試しください。</p>}
      {outcome === "cancelled" && <p className="detail">導入を取り消しました。何も変更していません。</p>}
      {outcome === "installed" && <p className="detail">導入しました。認識エンジンを準備しています。</p>}
    </div></Group>
  );
}
