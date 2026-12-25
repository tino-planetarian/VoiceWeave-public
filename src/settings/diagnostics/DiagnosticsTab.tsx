import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import { retryEngine } from "../../shared/commands";
import { presetLabel } from "../../shared/modelPresets";
import { Help } from "../fields/Help";
import type { Recognition } from "../state/recognition";
import type { WorkerCheck } from "../state/useWorkerCheck";
import { DiagnosticsPanel } from "./DiagnosticsPanel";

/** What to look at when something does not work. */
export function DiagnosticsTab({ worker, engine, recognition, lastNotice, captureEnabled, snapshot }: {
  worker: WorkerCheck;
  engine: EngineStatus | null;
  recognition: Recognition;
  lastNotice: string;
  captureEnabled: boolean;
  snapshot: DiagnosticsSnapshot | null;
}) {
  return <>
    <p className="page-note">うまく動かないときに確認するページです。ふだんは見る必要はありません。</p>
    <section className="panel" aria-labelledby="worker-title">
      <div className="section-heading">
        <h2 id="worker-title">認識ワーカー</h2>
        <button type="button" disabled={worker.busy} onClick={worker.check}>再確認</button>
      </div>
      <p className={worker.version ? "status ok" : "status"}>{worker.text}</p>
      {worker.version && <p className="detail">バージョン {worker.version}</p>}
      {engine?.enabled && <>
        <p role="status">音声入力エンジン: {recognition.label}</p>
        {recognition.ready && <p className="detail">使用中: {presetLabel(engine.active_preset)}</p>}
        {!recognition.ready && !recognition.loading && <Help title={
          <button type="button" onClick={() => void retryEngine()}>認識エンジンを再準備</button>
        }>モデルが導入済みなのに利用できない場合や、認識中に問題が起きた後は、エンジンを準備し直すと復旧できることがあります。</Help>}
      </>}
    </section>
    {lastNotice && <section className="panel" aria-labelledby="last-notice-title">
      <Help as="h2" id="last-notice-title" title="最後のお知らせ">画面上部や小画面のお知らせは少し経つと消えます。最後のものをここに残します（アプリ終了で消えます）。</Help>
      <p>{lastNotice}</p>
    </section>}
    {captureEnabled && <DiagnosticsPanel snapshot={snapshot} />}
  </>;
}
