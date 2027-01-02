import { useState } from "react";
import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import { Group } from "../fields/Group";
import { Help } from "../fields/Help";
import { diagnosticsText } from "./copyText";
import { LastError } from "./LastError";
import { LatestRecording } from "./LatestRecording";
import { MemoryApps } from "./MemoryApps";
import { Summary } from "./Summary";
import { historyProblemLabels } from "./labels";
import {
  when, loudnessLine, gapLines, microphoneLines, escapeLine, correctionLine, echoStatsLine, replyStatsLine, punctuationStatsLine, errorLine,
  slowLine,
} from "./lines";

function CopyDiagnostics({ snapshot }: { snapshot: DiagnosticsSnapshot | null }) {
  const [result, setResult] = useState("");
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(diagnosticsText(snapshot));
      setResult("コピーしました。チャット欄に貼り付けてください。");
    } catch {
      setResult("コピーできませんでした。");
    }
  };
  // Above the numbers, so it works without opening them.
  return <div className="row side-row">
    <div>
      <p>数字をコピーして、チャットなどに貼り付けられます。</p>
      {result && <p className="detail" role="status">{result}</p>}
    </div>
    <button type="button" onClick={() => void copy()}>診断をまとめてコピー</button>
  </div>;
}

/** Speed and errors, in numbers: what the app measured, and a copy to paste into a chat. */
export function DiagnosticsPanel({ snapshot }: { snapshot: DiagnosticsSnapshot | null }) {
  const latest = snapshot?.latest;
  const failure = snapshot?.last_error;
  const empty = snapshot?.last_empty;
  return <Group id="numbers-title" title="速度・エラー診断" className="diagnostics">
    <CopyDiagnostics snapshot={snapshot} />
    <details>
    <summary>数字を見る</summary>
    <div className="diagnostic-summary"><Help as="p" className="detail" title="処理時間・エラー・件数の数字だけを記録します（音声・認識本文は含みません）。">最近のエラーと遅かった回（各5件まで）、音切れの集計、入力前のEscの返却とAIの句読点の回数は、起動し直しても残ります。そのほかはアプリ終了時に消えます。</Help></div>
    {snapshot?.history_problem && <p className="detail" role="status">{historyProblemLabels[snapshot.history_problem]}</p>}
    {snapshot?.summary && <Summary summary={snapshot.summary} />}
    {failure && <LastError failure={failure} />}
    {snapshot?.recent_errors?.length ? <div className="diagnostic-summary">
      <p>最近のエラー（新しい順・5件まで）</p>
      {snapshot.recent_errors.map((record) => <p className="detail" key={`${record.at}-${record.report.attempt}`}>{errorLine(record, snapshot.microphones)}</p>)}
    </div> : null}
    {snapshot?.recent_slow?.length ? <div className="diagnostic-summary">
      <p>最近の遅かった回（停止から2秒以上・5件まで）</p>
      {snapshot.recent_slow.map((record) => <p className="detail" key={`${record.at}-${record.attempt}`}>{slowLine(record, snapshot.microphones)}</p>)}
    </div> : null}
    {snapshot?.gaps && snapshot.gaps.since > 0 ? <div className="diagnostic-summary">
      <Help as="p" title={<>音切れの集計（{when(snapshot.gaps.since)} から）</>}>メモリの使用率が高いときほど音切れが多ければ、メモリ不足が原因と考えられます。</Help>
      {gapLines(snapshot.gaps).map((line) => <p className="detail" key={line}>{line}</p>)}
    </div> : null}
    {snapshot?.microphones?.since ? <div className="diagnostic-summary">
      <Help as="p" title={<>マイクごとの音切れの集計（{when(snapshot.microphones.since)} から）</>}>1つのマイクだけで音切れが多ければ、そのマイクや、つないでいる場所が原因と考えられます。マイクの名前は記録しません。同じ種類のマイクは、使い始めた順の番号で分けます。どれがどのマイクかは、最後に使った時刻で見分けられます。</Help>
      {microphoneLines(snapshot.microphones).map((line) => <p className="detail" key={line}>{line}</p>)}
    </div> : null}
    {escapeLine(snapshot?.escape) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={escapeLine(snapshot?.escape)}>入力はそのまま行っています。Escが入力先のアプリで効かないときの手がかりです。</Help>
    </div>}
    {punctuationStatsLine(snapshot?.punctuation) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={punctuationStatsLine(snapshot?.punctuation)}>PC内のAIに句読点を頼んだ部分の数（句読点のない部分は1録音でまとめて1回の通信で頼むので、通信の回数ではありません）と、その答えを使えたかの数字だけです（文章は残しません）。使えなかった回は規則で補っています。起動し直しても残ります。</Help>
    </div>}
    {replyStatsLine(snapshot?.replies) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={replyStatsLine(snapshot?.replies)}>文や区切りの最後に「はい。はい。」のような返事の繰り返しや、単独の「お願いします」が出たときは、その言葉が音声の中にあるかを調べ、なければ消します。数字だけで、文章は残しません。</Help>
    </div>}
    {echoStatsLine(snapshot?.echo) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={echoStatsLine(snapshot?.echo)}>話しながらの認識で、前の文と同じ言葉が8文字以上続いて出た区間は、前の文を渡さずに認識し直します。同じ言葉が出なくなれば、話していない繰り返しとみて差し替えます。数字だけで、文章は残しません。</Help>
    </div>}
    {correctionLine(snapshot?.corrections) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={correctionLine(snapshot?.corrections)}>「入力したあとに直した言葉を、辞書の候補に出す」がオンのときの回数です。数字だけで、文章や言葉は残しません。</Help>
    </div>}
    <MemoryApps />
    {empty && empty.attempt !== latest?.attempt && <div className="diagnostic-error" role="status">
      <p>最後に文字にならなかった録音 · 試行 {empty.attempt}</p>
      {empty.loudness && <p className="detail">{loudnessLine(empty.loudness)}</p>}
      {empty.startup_xruns ? <p className="detail">録音開始時の欠落: {empty.startup_xruns} 回</p> : null}
    </div>}
    <div className="diagnostic-summary">{latest ? <LatestRecording latest={latest} microphones={snapshot?.microphones} /> : <p>まだ処理時間の記録はありません。</p>}</div>
    </details>
  </Group>;
}
