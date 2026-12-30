import { useEffect, useState } from "react";
import type { SavedKeys } from "../../shared/bindings/SavedKeys";
import { apiKeyStatus, cloudModels, deleteApiKey, saveApiKey } from "../../shared/commands";
import { useModelList } from "./useModelList";

type Service = Exclude<keyof SavedKeys, "groq">;

/// The models tried for this app; the same names as in src-tauri/src/cloud/chat.rs (a Rust test
/// compares them). Shown, not chosen (user decision, 2026-12-21).
const services: Record<Service, { name: string; model: string; hint: string }> = {
  openai: { name: "OpenAI", model: "gpt-6-luna", hint: "sk-" },
  anthropic: { name: "Anthropic（Claude）", model: "claude-haiku-5-5", hint: "sk-ant-" },
};

/// Whether the account's list has the model, under its name or a dated one.
export const hasModel = (models: string[], model: string) =>
  models.some((name) => name === model || name.startsWith(`${model}-`));

/// The outside services that write the drafts: the chosen one, or both when comparing.
export function CloudServices({ provider, disabled }: { provider: Service | "compare"; disabled: boolean }) {
  const [saved, setSaved] = useState<SavedKeys>({ openai: false, anthropic: false, groq: false });
  const refresh = () => { void apiKeyStatus().then(setSaved).catch(() => undefined); };
  useEffect(refresh, []);
  return (["openai", "anthropic"] as const)
    .filter((service) => provider === "compare" || provider === service)
    .map((service) => <CloudService key={service} provider={service} disabled={disabled} saved={saved[service]} onSaved={refresh} />);
}

/// One cloud service: its API key (saved, never shown) and a check of the connection.
function CloudService({ provider, disabled, saved, onSaved }: {
  provider: Service; disabled: boolean; saved: boolean; onSaved: () => void;
}) {
  const service = services[provider];
  const [key, setKey] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const { list, check } = useModelList(() => cloudModels(provider));
  return <div className="row service">
    <h3>{service.name}</h3>
    <p className="detail">APIキー: {saved ? "登録済み（Windowsの資格情報に保存。画面には表示しません）" : "未登録"}</p>
    <div className="inline">
      <input type="password" autoComplete="off" spellCheck={false} aria-label={`${service.name}のAPIキー`}
        placeholder={saved ? "新しいキーに替えるときだけ貼り付け" : `${service.hint} で始まるキーを貼り付け`}
        value={key} disabled={disabled} onChange={(event) => setKey(event.target.value)} />
      <button type="button" disabled={disabled || !key.trim()} onClick={() => {
        saveApiKey(provider, key)
          .then(() => { setKey(""); setMessage("保存しました"); onSaved(); })
          .catch((error) => setMessage(String(error)));
      }}>保存</button>
      {saved && <button type="button" className="danger" disabled={disabled} onClick={() => {
        deleteApiKey(provider).then(() => setMessage("削除しました"), (error) => setMessage(String(error)))
          .finally(onSaved);
      }}>削除</button>}
    </div>
    {message && <p className="detail" role="status">{message}</p>}
    <p className="detail">使うモデル: {service.model}（VoiceWeaveで確認済み。新しいモデルには、VoiceWeaveの更新で切り替わります）</p>
    <div className="inline">
      <button type="button" disabled={disabled || !saved || list.state === "checking"} onClick={check}>
        {list.state === "checking" ? "確認中…" : "接続を確認"}
      </button>
    </div>
    {list.state === "ok" && (hasModel(list.models, service.model)
      ? <p className="detail" role="status">接続できました。このまま使えます</p>
      : <p className="field-error" role="status">接続できましたが、このAPIキーで使えるモデルの中に {service.model} が見つかりません。VoiceWeaveを新しい版に更新するか、APIキーの権限を確認してください</p>)}
    {list.state === "error" && <p className="field-error" role="status">{list.message}</p>}
  </div>;
}

