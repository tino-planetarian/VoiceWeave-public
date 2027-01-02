import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import {
  historyProblemLabels, recoveryLabels, service, streamFailureLabels, pathLabels, reasonLabels,
  polishLabels, modelLabels, outcomeLabels, stageLabels, stopDuringLabels,
} from "./labels";
import {
  seconds, when, captureLine, laterFaults, stallText, loudnessLine, peakLine, gapLines,
  escapeLine, correctionLine, commitLine, memoryLines, holdLine, gpuLine, isParakeet, waitsText, echoText,
  echoStatsLine, replyText, replyStatsLine, cloudAttemptLine, fallbackText, localUsedLine, microphoneName, microphoneLines, callsLine, stepsLine,
  punctuationStatsLine, errorLine, slowLine, optionalRow, rows,
} from "./lines";

/** The diagnostics as plain text to paste into a chat. Only numbers, labels and error codes:
 * never the recognized text, audio, dictionary, window titles or screen terms. */
export function diagnosticsText(snapshot: DiagnosticsSnapshot | null): string {
  if (!snapshot) return "診断の記録はまだありません。";
  const lines: string[] = ["【VoiceWeave 診断】"];
  const { summary, last_error: failure, last_empty: empty, latest } = snapshot;
  if (summary && summary.attempts > 0) {
    lines.push(`起動後の集計: 試行 ${summary.attempts} 回 / 入力・コピー ${summary.delivered} / 失敗 ${summary.failed}${summary.empty ? ` / 文字にならず ${summary.empty}` : ""}`);
    lines.push(`高速処理 ${summary.fast_path} / 通常への切替 ${summary.fallback} / 通常のみ ${summary.full_path}`);
    const stats = summary.stop_to_complete;
    if (stats) lines.push(`停止から完了（直近 ${stats.count} 回）: 中央値 ${seconds(stats.median_ms)} / 遅い方1割 ${seconds(stats.p90_ms)} / 最大 ${seconds(stats.max_ms)}`);
  }
  if (failure) {
    lines.push("", `最後のエラー（試行 ${failure.attempt}）: ${stageLabels[failure.stage] ?? failure.stage} / ${failure.code}${failure.backend_kind ? ` / ${failure.backend_kind}` : ""}`);
    if (failure.fault_position) lines.push(`  発生位置: 録音開始から ${(failure.fault_position.audio_ms / 1000).toFixed(2)} 秒 / 音声受信 ${failure.fault_position.callback} 回目の後 / 欠落通知 ${failure.fault_position.xruns} 回${laterFaults(failure.fault_position.later_faults)}${stallText(failure.fault_position.fault_wait_ms)}`);
    if (failure.memory) lines.push(`  メモリ: 使用率 ${failure.memory.load_percent}% / 空き ${(failure.memory.available_mb / 1024).toFixed(1)} GB / ${commitLine(failure.memory)}`);
    if (failure.gpu) lines.push(`  GPUメモリ: ${gpuLine(failure.gpu)}`);
    if (failure.microphone) lines.push(`  マイク: ${microphoneName(failure.microphone, snapshot.microphones)}`);
    if (failure.peak) lines.push(`  ${peakLine(failure.peak)}`);
    if (failure.memory_hold) lines.push(`  ${holdLine(failure.memory_hold)}`);
  }
  if (snapshot.history_problem) lines.push("", historyProblemLabels[snapshot.history_problem]);
  if (snapshot.recent_errors?.length) {
    lines.push("", "最近のエラー（新しい順、起動し直しても残る）:", ...snapshot.recent_errors.map((record) => `  ${errorLine(record, snapshot.microphones)}`));
  }
  if (snapshot.recent_slow?.length) {
    lines.push("", `最近の遅かった回（停止から ${seconds(2000)} 以上、新しい順）:`, ...snapshot.recent_slow.map((record) => `  ${slowLine(record, snapshot.microphones)}`));
  }
  if (snapshot.gaps && snapshot.gaps.since > 0) {
    lines.push("", `音切れの集計（${when(snapshot.gaps.since)} から）:`, ...gapLines(snapshot.gaps).map((line) => `  ${line}`));
  }
  if (snapshot.microphones?.since) {
    lines.push("", `マイクごとの音切れの集計（${when(snapshot.microphones.since)} から、マイクの名前は記録しない）:`, ...microphoneLines(snapshot.microphones).map((line) => `  ${line}`));
  }
  const escape = escapeLine(snapshot.escape);
  if (escape) lines.push("", escape);
  const punctuation = punctuationStatsLine(snapshot.punctuation);
  if (punctuation) lines.push("", punctuation);
  const echo = echoStatsLine(snapshot.echo);
  if (echo) lines.push("", echo);
  const replies = replyStatsLine(snapshot.replies);
  if (replies) lines.push("", replies);
  const corrections = correctionLine(snapshot.corrections);
  if (corrections) lines.push("", corrections);
  if (empty && empty.attempt !== latest?.attempt) {
    lines.push("", `最後に文字にならなかった録音（試行 ${empty.attempt}）${empty.loudness ? `: ${loudnessLine(empty.loudness)}` : ""}`);
  }
  if (latest) {
    lines.push("", `直近（試行 ${latest.attempt}）: ${modelLabels[latest.model]} / ${outcomeLabels[latest.outcome]}`);
    const capture = captureLine(latest);
    if (capture) lines.push(capture);
    if (latest.recovery) lines.push(recoveryLabels[latest.recovery]);
    if (latest.device) lines.push(`認識に使った装置: ${latest.device === "cloud" ? "クラウド" : latest.device === "cuda" ? "GPU" : "CPU"}`);
    if (latest.cloud_fallback) lines.push(`${fallbackText(latest.cloud_fallback)}、PCで認識`);
    const localUsed = localUsedLine(latest.local_used);
    if (localUsed) lines.push(localUsed);
    (latest.cloud_attempts ?? []).forEach((trace, index) => lines.push(`クラウドの通信 ${index + 1}: ${cloudAttemptLine(trace)}`));
    if (latest.gpu) lines.push(`録音中のGPUメモリ: ${gpuLine(latest.gpu)}`);
    lines.push(...memoryLines(latest));
    // The model's name is not copied: it comes from the settings (review 2026-12, N-10).
    if (latest.local_model) lines.push("PC内のAI: 使う設定");
    if (latest.memory_hold) lines.push(holdLine(latest.memory_hold));
    if (latest.microphone) lines.push(`使ったマイク: ${microphoneName(latest.microphone, snapshot.microphones)}`);
    if (latest.loudness) lines.push(`音の大きさ: ${loudnessLine(latest.loudness)}`);
    if (latest.peak) lines.push(`  ${peakLine(latest.peak)}`);
    if (latest.stream_parts != null) lines.push(`話しながらの認識: ${latest.stream_parts} 区間を先に処理${latest.stream_rescued ? `（認識し直し ${latest.stream_rescued}）` : ""}`);
    if (latest.stream_failure) lines.push(`話しながらの認識をやめた理由: ${streamFailureLabels[latest.stream_failure] ?? latest.stream_failure}`);
    if (latest.tentative_previews) lines.push(`仮の表示: ${latest.tentative_previews} 回 / 最も遅い回 ${seconds(latest.tentative_max_ms)}`);
    if (latest.stopped_during) lines.push(`止めたとき裏で認識していたもの: ${stopDuringLabels[latest.stopped_during]}${waitsText(latest.stop_waits)}`);
    if (latest.callback_wait_ms != null) lines.push(`音声受信の最長の間隔: ${seconds(latest.callback_wait_ms)}`);
    if (latest.echo_checks?.checked) lines.push(`前の文と同じ言葉が出た区間: ${echoText(latest.echo_checks)}`);
    if (latest.reply_checks?.checked) lines.push(`文末の返事・決まり文句: ${replyText(latest.reply_checks)}`);
    if (latest.punctuation) lines.push(`AIによる句読点: ${latest.punctuation === "drafted" ? "使用" : polishLabels[latest.punctuation]}`);
    if (latest.punctuation_calls?.asked) lines.push(`AIによる句読点の内訳: ${callsLine(latest.punctuation_calls)}`);
    const latestSteps = stepsLine(latest.punctuation_steps);
    if (latestSteps) lines.push(`AIによる句読点の段階: ${latestSteps}`);
    if (latest.polish) lines.push(`整形モード: ${polishLabels[latest.polish]}`);
    // The service only: the model is a name typed in the settings (review 2026-12-09, C2-10).
    for (const draft of latest.cloud_drafts ?? []) lines.push(`外部AI ${service(draft.service)}${draft.fallback ? "（頼み直し）" : ""}: ${draft.ok ? seconds(draft.ms) : `失敗（${draft.model_gone ? "モデルを使えない・" : ""}${seconds(draft.ms)}）`}`);
    if (latest.recognition_path && !isParakeet(latest.model)) lines.push(`処理方式: ${pathLabels[latest.recognition_path]}${latest.fallback_reason ? `（${reasonLabels[latest.fallback_reason]}）` : ""}`);
    lines.push(`停止要求から処理完了まで: ${seconds(latest.timings.stop_to_complete_ms)}`);
    for (const [key, label] of rows) if (!optionalRow(key) || latest.timings[key] != null) lines.push(`  ${label}: ${seconds(latest.timings[key])}`);
    if (latest.startup_xruns) lines.push(`開始時の音声欠落通知: ${latest.startup_xruns} 回`);
    if (latest.capture_callbacks != null) lines.push(`音声コールバック ${latest.capture_callbacks} 回 / 取得フレーム ${latest.input_frames ?? "未計測"}`);
  }
  return lines.join("\n");
}
