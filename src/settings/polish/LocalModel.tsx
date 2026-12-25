import type { PolishSettings } from "../../shared/bindings/PolishSettings";
import { Help } from "../fields/Help";
import type { ModelLookup } from "./useModelList";

/// The AI on this PC that writes the drafts. The saved model is offered before Ollama is
/// asked which ones it has.
export function LocalModel({ value, models: { list, check }, disabled, onChange }: {
  value: PolishSettings; models: ModelLookup; disabled: boolean; onChange: (model: string) => void;
}) {
  const known = list.state === "ok" ? list.models : [];
  const choices = known.includes(value.model) ? known : [value.model, ...known];
  return <div className="setup-item">
    <Help as="h3" title="このPC内のAIのモデル">ふだん使いは qwen2.5:7b（速い）。qwen2.5:14b はより正確ですが、1回に数十秒かかり、メモリを多く使います。初回は読み込みに数十秒かかることがあります。</Help>
    <div className="alias-row">
      <select aria-label="整形に使うモデル" value={value.model} disabled={disabled || !value.enabled}
        onChange={(event) => onChange(event.target.value)}>
        {choices.map((model) => <option key={model} value={model}>{model}</option>)}
      </select>
      <button type="button" disabled={disabled || list.state === "checking"} onClick={check}>
        {list.state === "checking" ? "確認中…" : "Ollama を確認"}
      </button>
    </div>
    {list.state === "ok" && <p className="detail" role="status">{list.models.length
      ? `Ollama に接続できました。導入済みのモデル: ${list.models.length} 個`
      : "Ollama に接続できましたが、モデルがありません。Ollama でモデルを取得してください"}</p>}
    {list.state === "error" && <p className="field-error" role="status">{list.message}</p>}
  </div>;
}
