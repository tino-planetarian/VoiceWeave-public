import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import { Help } from "../fields/Help";
import {
  recoveryLabels, service, streamFailureLabels, pathLabels, reasonLabels, polishLabels,
  modelLabels, outcomeLabels, stopDuringLabels,
} from "./labels";
import {
  seconds, captureLine, loudnessLine, microphoneName, peakLine, memoryLines, holdLine, gpuLine, isParakeet,
  waitsText, echoText, replyText, cloudAttemptLine, fallbackText, localUsedLine, callsLine, stepsLine,
  optionalRow, rows,
} from "./lines";

/** Everything measured for the latest recording. */
export function LatestRecording({ latest, microphones }: {
  latest: NonNullable<DiagnosticsSnapshot["latest"]>; microphones?: DiagnosticsSnapshot["microphones"];
}) {
  return <>
    <p>直近 · 試行 {latest.attempt} · {modelLabels[latest.model]}</p>
    <p>{outcomeLabels[latest.outcome]}</p>
    {captureLine(latest) && <p className="detail">{captureLine(latest)}</p>}
    {latest.recovery && <p className="detail">{recoveryLabels[latest.recovery]}</p>}
    {latest.device && <p className="detail">認識に使った装置: {latest.device === "cloud" ? `クラウド（Groq${latest.cloud_model ? ` · ${latest.cloud_model}` : ""}）` : latest.device === "cuda" ? "GPU" : "CPU（GPUを使えず、認識が遅くなります）"}</p>}
    {latest.cloud_fallback && <p className="detail">{fallbackText(latest.cloud_fallback)}、このPCで認識しました</p>}
    {localUsedLine(latest.local_used) && <p className="detail">{localUsedLine(latest.local_used)}</p>}
    {(latest.cloud_attempts ?? []).map((trace, index) => <p className="detail" key={`cloud-${index}`}>クラウドの通信 {index + 1}: {cloudAttemptLine(trace)}</p>)}
    {latest.gpu && <p className="detail">録音中のGPUメモリ: {gpuLine(latest.gpu)}</p>}
    {memoryLines(latest).map((line) => <p className="detail" key={line.slice(0, 8)}>{line}</p>)}
    {latest.local_model && <p className="detail">PC内のAI（Ollama）: {latest.local_model} を使う設定（GPUのメモリを認識と分け合います）</p>}
    {latest.memory_hold && <p className="detail">{holdLine(latest.memory_hold)}</p>}
    {latest.microphone && <p className="detail">使ったマイク: {microphoneName(latest.microphone, microphones)}</p>}
    {latest.loudness && <p className="detail">音の大きさ: {loudnessLine(latest.loudness)}</p>}
    {latest.peak && <p className="detail">{peakLine(latest.peak)}</p>}
    {latest.tentative_previews ? <p className="detail">録音中の仮の表示: {latest.tentative_previews} 回 · 最も遅かった回 {seconds(latest.tentative_max_ms)}</p> : null}
    {latest.stopped_during && <p className="detail">止めたとき裏で認識していたもの: {stopDuringLabels[latest.stopped_during]}{waitsText(latest.stop_waits)}（終わるまで残りの認識を待ちます）</p>}
    {latest.callback_wait_ms != null && <p className="detail">音声受信の最長の間隔: {seconds(latest.callback_wait_ms)}（ふだんは約0.01秒。長いと録音の処理が待たされています）</p>}
    {latest.fillers_removed != null && <p className="detail">言いよどみの除去: {latest.fillers_removed} 件</p>}
    {latest.restatements_fixed != null && <p className="detail">言い直しの整理: {latest.restatements_fixed} 件 · 数字の整え: {latest.numbers_tidied ?? 0} 件</p>}
    {latest.stream_parts != null && <p className="detail">話しながらの認識: {latest.stream_parts} 区間を先に処理し、止めたあとは残りだけを処理
      {latest.stream_rescued ? `（うち ${latest.stream_rescued} 区間は丁寧な方法で認識し直し）` : ""}</p>}
    {latest.compose_reference_chars != null && <p className="detail">作文モード: {latest.compose_reference_chars > 0 ? `コピーした文章 ${latest.compose_reference_chars} 字を参考に作文` : "参考の文章なし（話した依頼だけで作文）"}{latest.compose_revision ? "・直前の文章も渡して直しに対応" : ""}</p>}
    {latest.topic_passes ? <p className="detail">話題の手がかり: {latest.topic_passes} 区間を、用語集の同じ話題の用語を手がかりに認識し直し</p> : null}
    {latest.echo_checks?.checked ? <p className="detail">前の文と同じ言葉が出た区間: {echoText(latest.echo_checks)}</p> : null}
    {latest.reply_checks?.checked ? <p className="detail">文末の返事・決まり文句: {replyText(latest.reply_checks)}</p> : null}
    {latest.stream_failure && <p className="detail">話しながらの認識をやめた理由: {streamFailureLabels[latest.stream_failure] ?? latest.stream_failure}（録音全体をまとめて処理）</p>}
    {latest.subtitle_tail_removed && <p className="detail">文末の決まり文句（「ご視聴ありがとうございました」など、話していない作り話）を取り除きました</p>}
    {latest.repeats_collapsed && <p className="detail">同じ言葉が何度も続けて書かれた部分（認識の暴走）を1回にまとめました</p>}
    {latest.paragraph_breaks != null && <p className="detail">段落分け: {latest.paragraph_breaks} か所</p>}
    {latest.screen_terms && <p className="detail">画面に出ていた用語（用語集・辞書と一致）: {latest.screen_terms.length
      ? `${latest.screen_terms.length} 語（${latest.screen_terms.join("、")}）`
      : "なし（読み取れないアプリか、用語集・辞書の言葉が画面になかった）"}</p>}
    {latest.screen_chars != null && <p className="detail">整形のAIに参考として渡した画面の文字: {latest.screen_chars} 字</p>}
    {latest.punctuation && <p className="detail">AIによる句読点: {latest.punctuation === "drafted" ? "使用" : `${polishLabels[latest.punctuation]}（規則で補った）`}</p>}
    {latest.punctuation_calls?.asked ? <p className="detail">AIによる句読点の内訳: {callsLine(latest.punctuation_calls)}</p> : null}
    {stepsLine(latest.punctuation_steps) && <p className="detail">AIによる句読点の段階: {stepsLine(latest.punctuation_steps)}</p>}
    {latest.polish && <p className="detail">整形モード: {polishLabels[latest.polish]}{latest.polish !== "drafted" && latest.polish !== "cancelled" && "（元の文を入力）"}</p>}
    {latest.cloud_drafts?.map((draft) => <p className="detail" key={`${draft.service}/${draft.model}`}>
      外部AI · {service(draft.service)} {draft.model}{draft.fallback ? "（頼み直し）" : ""}: {draft.ok ? seconds(draft.ms) : `失敗（${draft.model_gone ? "モデルを使えない・" : ""}${seconds(draft.ms)}）`}</p>)}
    {latest.recognition_path && !isParakeet(latest.model) && <p className="detail">処理方式: {pathLabels[latest.recognition_path]}
      {latest.fallback_reason && `（理由: ${reasonLabels[latest.fallback_reason]}）`}</p>}
    <Help as="p" className="diagnostic-total" title={<>停止要求から処理完了まで: <strong>{seconds(latest.timings.stop_to_complete_ms)}</strong></>}>認識の内訳は重複するため、全行を足しても合計にはなりません。自動停止では停止処理の開始から測定します。取消・失敗の途中工程は未計測になる場合があります。画面描画や入力先での文字挿入完了は測定していません。</Help>
    <table><thead><tr><th scope="col">工程</th><th scope="col">時間</th></tr></thead>
      <tbody>{rows.filter(([key]) => !optionalRow(key) || latest.timings[key] != null).map(([key, label]) => <tr key={key}><th scope="row">{label}</th><td>{seconds(latest.timings[key])}</td></tr>)}</tbody>
    </table>
    {latest.startup_xruns != null && latest.startup_xruns > 0
      && <p className="detail">開始時の音声欠落通知（Xrun）: {latest.startup_xruns} 回。実際の欠落量は未確認です。</p>}
    {latest.capture_callbacks != null && <p className="detail">音声コールバック: {latest.capture_callbacks} 回 · 取得フレーム: {latest.input_frames ?? "未計測"}</p>}
  </>;
}
