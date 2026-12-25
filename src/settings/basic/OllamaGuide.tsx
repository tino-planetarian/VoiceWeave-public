import type { ReactNode } from "react";
import type { OllamaState } from "../../shared/bindings/OllamaState";
import { cancelOllamaInstall, cancelOllamaPull } from "../../shared/commands";
import { useOllama } from "./useOllama";

// "qwen2.5" and "qwen2.5:latest" are the same model.
export const hasModel = (models: string[], wanted: string) => {
  const withTag = (name: string) => (name.includes(":") ? name : `${name}:latest`);
  return models.some((model) => withTag(model) === withTag(wanted));
};

const stateLabels: Record<OllamaState, string> = {
  ready: "使える", busy: "動いているが返事がない", not_running: "起動していない",
  not_installed: "見つからない", unexpected: "Ollamaではない応答",
};

const installErrors: Record<string, string> = {
  no_curl: "ダウンロードの道具（Windows標準のcurl）が見つかりません",
  download_failed: "ダウンロードできませんでした。ネットワークを確認して、もう一度お試しください",
  signature_invalid: "ダウンロードしたファイルの署名が、Ollamaの発行元のものではなかったため、起動せずに削除しました。公式サイト（ollama.com）から手動で入れてください",
  launch_failed: "インストーラーを起動できませんでした",
};
const pullErrors: Record<string, string> = {
  not_installed: "Ollamaが見つかりません",
  launch_failed: "ダウンロードを始められませんでした",
  pull_failed: "モデルをダウンロードできませんでした。Ollamaが起動しているか、ネットワークを確認してください",
};
const modelSizes: Record<string, string> = { "qwen2.5:7b": "約4.7GB", "gemma3:4b": "約3.3GB" };

/** What to know about Ollama before its models can be used, and what can be done about it. */
export function OllamaGuide({ endpoint, model }: { endpoint: string; model: string }) {
  const { status, error, checking, checkedAt, starting, note, install, pull, launched, recheck, start, startInstall, startPull } =
    useOllama(endpoint, model);
  const fallback = "このままでは句読点は「規則」で補います。";
  const again = <button type="button" onClick={() => recheck()} disabled={starting}>もう一度確認</button>;
  const startButton = <button type="button" onClick={() => void start()} disabled={starting}>{starting ? "起動しています…" : "Ollamaを起動する"}</button>;
  let message: ReactNode = null;
  if (error) {
    message = <p className="detail warning">Ollamaの確認ができませんでした（{error}）。 {again}</p>;
  } else if (!status) {
    message = <p className="detail">Ollamaを確認しています…</p>;
  } else if (status.state === "ready") {
    const pulling = pull?.phase === "pulling";
    message = hasModel(status.models, model)
      ? <p className="detail">Ollamaは使えます（モデル {model} あり）。 {again}</p>
      : <>
        <p className="detail warning">Ollamaは動いていますが、AIモデル「{model}」が入っていません。{fallback} {again}</p>
        <p className="detail">
          {pulling
            ? <>モデルをダウンロードしています{pull?.percent != null ? `（${pull.percent}%）` : "…"}（{modelSizes[model] ?? "数GB"}。数分〜数十分かかります）。 <button type="button" onClick={() => void cancelOllamaPull()}>取り消す</button></>
            : <button type="button" onClick={() => void startPull()}>モデル「{model}」をダウンロードする（{modelSizes[model] ?? "数GB"}）</button>}
          {pull?.phase === "failed" && <> {pullErrors[pull.code ?? ""] ?? "ダウンロードできませんでした"}</>}
          {pull?.phase === "cancelled" && " 取り消しました。"}
        </p>
      </>;
  } else if (status.state === "busy") {
    message = <p className="detail warning">Ollamaは動いていますが、返事がありません（起動した直後か、PCのメモリが足りないときに起こります）。{fallback} {again}</p>;
  } else if (status.state === "not_running") {
    message = <p className="detail warning">Ollamaは入っていますが、起動していません。{fallback} {startButton} {again}</p>;
  } else if (status.state === "not_installed") {
    const installing = install?.phase === "downloading" || install?.phase === "verifying";
    message = <>
      <p className="detail warning">Ollamaが見つかりません（このPCに入っていないようです）。{fallback} {again}</p>
      <p className="detail">
        {installing
          ? <>{install?.phase === "verifying" ? "ダウンロードしたファイルの署名を確認しています…" : `ダウンロードしています（${install?.megabytes ?? 0} MB / 約1GB以上）…`} <button type="button" onClick={() => void cancelOllamaInstall()}>取り消す</button></>
          : launched
            ? "インストーラーを起動しました。表示された画面の案内に沿って進めてください。終わると、自動で検出します。"
            : <button type="button" onClick={() => void startInstall()}>Ollamaをインストールする</button>}
        {install?.phase === "failed" && <> {installErrors[install.code ?? ""] ?? "インストールできませんでした"}</>}
        {install?.phase === "cancelled" && " 取り消しました。"}
      </p>
      {!installing && !launched && <p className="detail">公式サイト（ollama.com）から、インストーラー（約1GB以上）をダウンロードし、発行元（Ollama Inc.）の署名を確認してから起動します。署名が合わないファイルは、開かずに削除します。インストーラーの画面は、ご自身で進めてください。セキュリティソフトの確認が出ることがあります。入れたあと、AIモデル（数GB）も、この画面からダウンロードできます。</p>}
    </>;
  } else {
    message = <p className="detail warning">この接続先は、Ollamaではない別のソフトが使っているようです。{fallback} {again}</p>;
  }
  return <>
    {message}
    {note && <p className="detail" role="status">{note}</p>}
    {status && checkedAt && <p className="detail">最後の確認: {checkedAt.toLocaleTimeString("ja-JP")}（{stateLabels[status.state]}）{checking && " · 確認中…"}</p>}
  </>;
}
