import { useEffect, useState } from "react";
import { apiKeyStatus, cloudModels, deleteApiKey, saveApiKey } from "../../shared/commands";
import { Help } from "../fields/Help";

/** Whether the key for cloud recognition is saved; null while not known. */
export function useGroqKey() {
  const [saved, setSaved] = useState<boolean | null>(null);
  const refresh = () => apiKeyStatus().then((keys) => setSaved(keys.groq)).catch(() => setSaved(null));
  useEffect(() => { void refresh(); }, []);
  return { saved, refresh };
}

/** The key for cloud recognition: saved, checked and deleted here, never shown. */
export function GroqKey({ saved, refresh }: ReturnType<typeof useGroqKey>) {
  const [key, setKey] = useState("");
  const [message, setMessage] = useState("");

  const connect = async () => {
    // Lists the speech models the key can use.
    const models = await cloudModels("groq");
    setMessage(models.length ? "接続できました" : "接続できましたが、音声認識のモデルが見つかりません");
  };
  const failed = (error: unknown) => setMessage(String(error));
  const save = async () => {
    setMessage("");
    await saveApiKey("groq", key);
    setKey("");
    await refresh();
    setMessage("保存しました。接続を確認しています…");
    await connect();
  };
  const check = async () => {
    setMessage("確認しています…");
    await connect();
  };

  return <div className="row mode-key">
    <Help as="p" title={<>GroqのAPIキー: {saved === null ? "確認中" : saved ? "登録済み（Windowsの資格情報に保存）" : "未登録"}</>}>キーは console.groq.com の「API Keys」で作れます（無料プランはカード登録なし）。キーは画面に戻らず、Windowsの資格情報にだけ保存します。</Help>
    <div className="inline">
      <input type="password" aria-label="GroqのAPIキー" placeholder={saved ? "新しいキーで置き換える" : "gsk_ で始まるキーを貼り付け"}
        value={key} autoComplete="off" onChange={(event) => setKey(event.target.value)} />
      <button type="button" disabled={!key.trim()} onClick={() => void save().catch(failed)}>保存</button>
      {saved && <button type="button" onClick={() => void check().catch(failed)}>接続を確認</button>}
      {saved && <button type="button" className="danger" onClick={() => {
        void deleteApiKey("groq").then(() => setMessage("削除しました"), failed).finally(refresh);
      }}>削除</button>}
    </div>
    {message && <p className="detail" role="status">{message}</p>}
  </div>;
}
