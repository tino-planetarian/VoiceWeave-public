import { useState } from "react";
import type { AppMemory } from "../../shared/bindings/AppMemory";
import { memoryTopApps } from "../../shared/commands";
import { Help } from "../fields/Help";

/** The programs holding the most memory, read only when the user asks. Shown here only:
 * not kept, not logged, and not part of the copied diagnostics. */
export function MemoryApps() {
  const [apps, setApps] = useState<AppMemory[] | null>(null);
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    try {
      setApps(await memoryTopApps());
    } catch {
      setApps([]);
    } finally {
      setBusy(false);
    }
  };
  return <div className="diagnostic-summary">
    <Help as="p" title="メモリを多く使っているアプリ"><p>メモリの空きが少ないと、認識が遅くなったり録音が途切れたりします。使っていない大きなアプリを閉じると改善することがあります。</p>
    <p>数字は各アプリが確保しているメモリ（同じアプリの複数の処理は合計）で、閉じたときに空く量とは限りません。調べられないアプリは含みません。</p></Help>
    <button type="button" onClick={() => void look()} disabled={busy}>{busy ? "調べています…" : "今の状態を調べる"}</button>
    {apps && (apps.length
      ? <ol className="memory-apps">{apps.map((app) => <li key={app.name}>{app.name} · {(app.mb / 1024).toFixed(1)} GB</li>)}</ol>
      : <p className="detail">調べられませんでした。</p>)}
  </div>;
}
