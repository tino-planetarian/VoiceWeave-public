import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CloudError } from "./shared/bindings/CloudError";
import type { CaptureFault } from "./shared/bindings/CaptureFault";
import type { CloudTrace } from "./shared/bindings/CloudTrace";
import type { DiagnosticModel } from "./shared/bindings/DiagnosticModel";
import type { DiagnosticsSnapshot } from "./shared/bindings/DiagnosticsSnapshot";
import type { EscapeStats } from "./shared/bindings/EscapeStats";
import type { FailureReport } from "./shared/bindings/FailureReport";
import type { StopDuring } from "./shared/bindings/StopDuring";
import type { StopWaits } from "./shared/bindings/StopWaits";
import type { FailureStage } from "./shared/bindings/FailureStage";
import type { FallbackReason } from "./shared/bindings/FallbackReason";
import type { GapStats } from "./shared/bindings/GapStats";
import type { GpuMemory } from "./shared/bindings/GpuMemory";
import type { HistoryProblem } from "./shared/bindings/HistoryProblem";
import type { Loudness } from "./shared/bindings/Loudness";
import type { MemoryState } from "./shared/bindings/MemoryState";
import type { Outcome } from "./shared/bindings/Outcome";
import type { PeakDetail } from "./shared/bindings/PeakDetail";
import type { MemoryHold } from "./shared/bindings/MemoryHold";
import type { PolishResult } from "./shared/bindings/PolishResult";
import type { EchoChecks } from "./shared/bindings/EchoChecks";
import type { EchoStats } from "./shared/bindings/EchoStats";
import type { PunctuationCalls } from "./shared/bindings/PunctuationCalls";
import type { PunctuationStep } from "./shared/bindings/PunctuationStep";
import type { LocalModelKind } from "./shared/bindings/LocalModelKind";
import type { PunctuationSteps } from "./shared/bindings/PunctuationSteps";
import type { PunctuationStats } from "./shared/bindings/PunctuationStats";
import type { RecognitionPath } from "./shared/bindings/RecognitionPath";
import type { Recovery } from "./shared/bindings/Recovery";
import type { SendMarks } from "./shared/bindings/SendMarks";
import type { SlowRecord } from "./shared/bindings/SlowRecord";
import type { Step } from "./shared/bindings/Step";
import type { Timings } from "./shared/bindings/Timings";
import { Help } from "./Help";

// The diagnostics' types come from the Rust side (ts-rs, `cargo test export_bindings`); each
// label list covers every code, so a new one cannot be shown without a label.
export type { DiagnosticsSnapshot };
type TimingKey = keyof Timings;


const bandLabels = ["80%未満", "80〜89%", "90%以上"];
// How the latest recording's audio stopped, when it did (review 2026-12-10, A3-07).
const captureFaultLabels: Record<CaptureFault, string> = {
  startup_gaps: "録音の開始直後に音声の欠落が続き、録音できませんでした",
  other: "録音中に音声を取得できなくなりました（音切れ以外の理由）",
};
function captureLine(report: { audio_gap: boolean | null; capture_fault: CaptureFault | null }) {
  if (report.audio_gap) return "録音の途中で音声が途切れました（途中の音切れ）";
  return report.capture_fault ? captureFaultLabels[report.capture_fault] : null;
}
// How giving Esc back before input went (review 2026-12-10, C3-02). Shown only once
// something went wrong; input goes ahead either way.
function escapeLine(stats: EscapeStats | undefined) {
  if (!stats || stats.since === 0) return null;
  const missed = stats.not_posted + stats.timed_out + stats.unregister_failed;
  if (missed === 0) return null;
  return `入力の前にEscを返せなかった回数（${when(stats.since)} から）: 依頼を送れず ${stats.not_posted} / 0.2秒で返し終わらず ${stats.timed_out} / Windowsが解除を拒否 ${stats.unregister_failed}（返せた回数 ${stats.released}）`;
}
// Local-AI punctuation requests and what became of them (2026-12-13): where 。 is lost.
function callsLine(calls: PunctuationCalls) {
  // Not sent for lack of time (0.3.25): only when it happened.
  const skipped = calls.skipped ? ` / 時間が足りず送らず ${calls.skipped}` : "";
  // Parts and judgings, not requests: the parts go in one request (review 2026-12-17, C5-08).
  return `頼んだ部分 ${calls.asked} / 使えた ${calls.used} / 文字が変わり不採用 ${calls.changed} / 間に合わず ${calls.late} / その他の失敗 ${calls.failed}${skipped}`;
}
const localModelLabels: Record<LocalModelKind, string> = { gemma3_4b: "gemma3:4b", qwen25_7b: "qwen2.5:7b", other: "その他のモデル" };
// The two steps after a recording, with the model's loading (2026-12-14): which step a
// slow first recording spent its time in.
function stepLine(name: string, step: PunctuationStep) {
  const sec = (ms: number) => (ms / 1000).toFixed(1);
  const load = step.load_ms != null && step.load_ms >= 100 ? `、うちAIの読み込み ${sec(step.load_ms)}秒` : "";
  const signed = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
  if (step.calls.asked === 0 && step.calls.skipped) return `${name}（時間が足りず送らず）`;
  return `${name} ${sec(step.ms)}秒（頼んだ部分 ${step.calls.asked} / 使えた ${step.calls.used}${load} · 「、」${signed(step.commas)} 「。」${signed(step.stops)}）`;
}
function stepsLine(steps: PunctuationSteps | null | undefined) {
  if (!steps) return null;
  const parts = [steps.fill && stepLine("句読点のない部分を補う", steps.fill), steps.judge && stepLine("文の終わりの判断", steps.judge)].filter(Boolean);
  return parts.length ? parts.join(" · ") : null;
}
function punctuationStatsLine(stats: PunctuationStats | undefined) {
  if (!stats || stats.since === 0) return null;
  return `AIによる句読点の集計（${when(stats.since)} から、${stats.recordings} 回の録音）: ${callsLine(stats.calls)}`;
}
// Words the recognizer copied from the earlier text instead of hearing them (2026-12-25).
const echoText = (checks: EchoChecks) => `${checks.checked} 区間を認識し直し、${checks.replaced} 区間を差し替え`;
function echoStatsLine(stats: EchoStats | undefined) {
  if (!stats || stats.since === 0) return null;
  return `前の文と同じ言葉が出た区間の集計（${when(stats.since)} から、${stats.recordings} 回の録音）: ${echoText(stats.checks)}`;
}
// Errors after the first fatal one, which alone decides the kind (C3-07).
const laterFaults = (count: number | undefined) => count ? ` / その後のエラー ${count} 回` : "";
// Wall-clock times of the kept records, in the PC's own time zone.
const when = (at: number) => new Date(at * 1000).toLocaleString("ja-JP", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
const runLabel = (earlier: boolean) => earlier ? "（前回までの起動）" : "";
function errorLine(record: { at: number; earlier_run: boolean; report: FailureReport }) {
  const { report } = record;
  const position = report.fault_position ? ` · 録音開始から ${(report.fault_position.audio_ms / 1000).toFixed(2)} 秒${laterFaults(report.fault_position.later_faults)}${stallText(report.fault_position.fault_wait_ms)}` : "";
  const memory = report.memory ? ` · メモリ ${report.memory.load_percent}%（仮想 ${report.memory.commit_percent}%）` : "";
  const cloud = [
    report.cloud_fallback ? fallbackText(report.cloud_fallback) : null,
    ...(report.cloud_attempts ?? []).map((trace, index) => `クラウドの通信 ${index + 1}: ${cloudAttemptLine(trace)}`),
  ].filter(Boolean).map((part) => ` · ${part}`).join("");
  const peak = peakShort(report.peak);
  const hold = holdShort(report.memory_hold);
  return `${when(record.at)}${runLabel(record.earlier_run)} 試行 ${report.attempt}: ${stageLabels[report.stage] ?? report.stage} / ${report.code}${report.backend_kind ? ` / ${report.backend_kind}` : ""}${position}${memory}${peak ? ` · ${peak}` : ""}${hold ? ` · ${hold}` : ""}${cloud}`;
}
const historyProblemLabels: Record<HistoryProblem, string> = {
  unreadable: "前回までの診断履歴が壊れていて読み込めませんでした。元のファイルは diagnostics-history.broken-（数字）.json として同じフォルダーに残し、今回は空の履歴から始めています",
  not_set_aside: "前回までの診断履歴が壊れていて読み込めず、別の名前にもできませんでした。元のファイルはそのまま残し、今回の記録は保存しません",
  newer: "診断履歴は新しい版のアプリが書いたもので、読み込めませんでした。そのまま残し、今回の記録は保存しません",
  locked: "診断履歴を今は読み込めませんでした（ほかのプログラムが使用中など）。そのまま残し、今回の記録は保存しません",
  not_saved: "診断履歴を保存できませんでした。最近の記録は、起動し直すと残りません",
};
function slowLine(record: SlowRecord) {
  const parts = [`${when(record.at)}${runLabel(record.earlier_run)} 試行 ${record.attempt}: ${seconds(record.stop_to_complete_ms)}`, modelLabels[record.model]];
  if (record.audio_ms != null) parts.push(`録音 ${(record.audio_ms / 1000).toFixed(1)} 秒`);
  if (record.worker_ms != null) parts.push(`認識の往復 ${seconds(record.worker_ms)}`);
  if (record.path === "short_fallback") parts.push(`通常処理に切り替え${record.fallback_reason ? `（${reasonLabels[record.fallback_reason]}）` : ""}`);
  if (record.memory) parts.push(`メモリ ${record.memory.load_percent}%（空き ${(record.memory.available_mb / 1024).toFixed(1)} GB、仮想 ${record.memory.commit_percent}%）`);
  if (record.gpu) parts.push(`GPU空き ${((record.gpu.total_mb - record.gpu.used_mb) / 1024).toFixed(1)} GB${record.gpu.ollama ? "（Ollama使用中）" : ""}`);
  const peak = peakShort(record.peak);
  if (peak) parts.push(peak);
  if (record.retry_ms != null) parts.push(`再準備 ${seconds(record.retry_ms)}`);
  if (record.handoff_ms != null && record.handoff_ms >= 100) parts.push(`区切りの待ち ${seconds(record.handoff_ms)}${record.stopped_during ? `（${stopDuringLabels[record.stopped_during]}${waitsText(record.stop_waits)}）` : ""}`);
  if (record.callback_wait_ms != null && record.callback_wait_ms >= 50) parts.push(`音声受信の最長の間隔 ${seconds(record.callback_wait_ms)}`);
  if (record.echo_checks?.checked) parts.push(`前の文と同じ言葉: ${echoText(record.echo_checks)}`);
  if (record.punctuation_ms != null) parts.push(`句読点 ${seconds(record.punctuation_ms)}`);
  if (record.punctuation_calls?.asked) parts.push(`AIの句読点: ${callsLine(record.punctuation_calls)}`);
  const recordSteps = stepsLine(record.punctuation_steps);
  if (recordSteps) parts.push(recordSteps);
  if (record.polish_ms != null) parts.push(`整形 ${seconds(record.polish_ms)}`);
  if (record.local_ai) parts.push(`PC内のAIを使う設定${record.local_model_kind ? `（${localModelLabels[record.local_model_kind]}）` : ""}`);
  const hold = holdShort(record.memory_hold);
  if (hold) parts.push(hold);
  if (record.draft_model_gone) parts.push("外部AIのモデルを使えない（更新が必要）");
  if (record.cloud_fallback) parts.push(fallbackText(record.cloud_fallback));
  const localUsed = localUsedLine(record.local_used);
  if (localUsed) parts.push(localUsed);
  (record.cloud_attempts ?? []).forEach((trace, index) => parts.push(`クラウドの通信 ${index + 1}: ${cloudAttemptLine(trace)}`));
  return parts.join(" · ");
}
// Gaps in the middle, warnings at the start, too many gaps at the start and other
// microphone faults are counted apart (review 2026-12, N-11).
function gapLines(gaps: GapStats) {
  const faults = (gaps.faults_since ?? 0) > 0;
  const lines = gaps.bands.map((band, index) => band.recordings === 0 ? null
    : `録音開始時のメモリ ${bandLabels[index]}: 録音 ${band.recordings} 回 · 途中の音切れ ${band.mid_gaps} 回 · 開始直後の欠落 ${band.start_gaps} 回`
      + (faults ? ` · 開始時の失敗 ${band.start_failures ?? 0} 回 · ほかの録音障害 ${band.other_faults ?? 0} 回` : ""))
    .filter((line): line is string => line !== null);
  if (faults && gaps.faults_since !== gaps.since && lines.length > 0) {
    lines.push(`（開始時の失敗・ほかの録音障害は ${when(gaps.faults_since ?? 0)} から）`);
  }
  return lines;
}

// Same limits as is_tight in src-tauri/src/memory_gate.rs (free 1.5 GB, committed memory
// left 2 GB): amounts, so a large PC at a high percentage is not called short.
function memoryTight(memory: MemoryState) {
  return memory.available_mb < 1536 || (memory.commit_free_mb != null && memory.commit_free_mb < 2048);
}
function commitLine(memory: MemoryState) {
  return `仮想メモリ ${memory.commit_percent}%${memory.commit_free_mb != null ? `（残り ${(memory.commit_free_mb / 1024).toFixed(1)} GB）` : ""}`;
}
function memoryLine(memory: MemoryState) {
  return `使用率 ${memory.load_percent}% · 空き ${(memory.available_mb / 1024).toFixed(1)} GB · ${commitLine(memory)}`
    + (memoryTight(memory) ? "（メモリ不足。認識が遅くなったり、録音が途切れたりするおそれ）" : "");
}
function memoryLines(latest: { memory_start?: MemoryState | null; memory_end?: MemoryState | null }) {
  const lines: string[] = [];
  if (latest.memory_start) lines.push(`録音開始時のメモリ: ${memoryLine(latest.memory_start)}`);
  if (latest.memory_end) lines.push(`処理完了時のメモリ: ${memoryLine(latest.memory_end)}`);
  return lines;
}
const cloudFallbackLabels: Record<CloudError, string> = {
  no_key: "APIキー未登録", unreachable: "接続できない", timeout: "応答が遅い", unauthorized: "APIキーが無効",
  limited: "利用上限", rejected: "要求を受け付けない", model_gone: "モデルを使えない", bad_response: "応答を読めない", empty: "応答が空", late: "PCの結果を先に採用",
};
// Points inside the send step, in the order WinHTTP passes them.
const markLabels: Record<keyof SendMarks, string> = {
  proxy_ms: "プロキシ検出", resolving_ms: "名前解決開始", resolved_ms: "名前解決済み", connecting_ms: "接続開始",
  connected_ms: "接続済み", sending_ms: "送信開始", sent_ms: "送信完了",
} as const;
function marksLine(marks: CloudTrace["marks"]) {
  if (!marks) return "";
  const seen = (Object.keys(markLabels) as (keyof typeof markLabels)[])
    .filter((key) => marks[key] != null)
    .map((key) => `${markLabels[key]} ${seconds(marks[key])}`);
  return seen.length ? `［送信の内訳: ${seen.join(" → ")}］` : "";
}
const cloudStepLabels: Record<Step, string> = { open: "準備", send: "接続・送信", wait: "返事待ち", read: "受信" };
// Times only: where a slow or failed cloud request stopped (2026-12-09).
function cloudAttemptLine(trace: CloudTrace) {
  const parts = [`接続・送信 ${seconds(trace.send_ms)}`, `返事待ち ${seconds(trace.wait_ms)}`, `受信 ${seconds(trace.read_ms)}`];
  if (trace.status != null) parts.push(`応答 ${trace.status}`);
  const stop = trace.stopped_in ? `（${cloudStepLabels[trace.stopped_in]}で${trace.abandoned ? "止まったまま" : "失敗"}${trace.error_code != null ? ` · エラー ${trace.error_code}` : ""}）` : "";
  return parts.join(" · ") + stop + marksLine(trace.marks);
}
// Why this PC's result went in. Taking this PC's result first is not a cloud failure
// (review 2026-12-14, C4-09).
function fallbackText(reason: CloudError) {
  const label = cloudFallbackLabels[reason] ?? reason;
  return reason === "late" ? `${label}（クラウドの返事を待たず）` : `クラウドで認識できず（${label}）`;
}
function localUsedLine(used: boolean | null | undefined) {
  // "At once" was not always true: this PC may start a few seconds later (C4-09).
  return used == null ? null : used ? "このPCでも認識し、その結果を使用" : "このPCでも認識（クラウドの結果を使用）";
}
// Where the loudest moment was (2026-12-18): one or a few samples near full scale, or
// one next to a gap, suggest a click from the device; many in bursts, breath or a voice.
function peakLine(peak: PeakDetail) {
  const near = peak.near_full === 0 ? "上限近く（-1 dB以上）の音なし"
    : `上限近く（-1 dB以上）の音 ${peak.near_full} 個・${peak.near_full_bursts} か所`;
  const gap = peak.xruns === 0 ? "音切れなし"
    : `音切れ ${peak.xruns} 回${peak.near_gap ? "（いちばん大きい音のすぐ近く）" : ""}`;
  return `いちばん大きい音は録音開始から ${(peak.peak_at_ms / 1000).toFixed(2)} 秒（変換前 ${peak.peak_db} dB） · ${near} · ${gap}`;
}
// Why low memory held the local-AI punctuation back (2026-12-18): the free memory against
// what it needed (the room, the model still to load, the margin after being short), and
// the committed memory left (review 2026-12-17, A5-03/C5-08).
const gb = (mb: number) => (mb / 1024).toFixed(1);
function holdLine(hold: MemoryHold) {
  const commit = hold.commit_free_mb == null ? "" : ` · 仮想メモリの残り ${gb(hold.commit_free_mb)} GB（必要 ${gb(hold.needed_commit_mb)} GB）`;
  const model = hold.model_mb > 0 ? `、うちAIのモデルを読み込む分 ${gb(hold.model_mb)} GB` : "";
  return `メモリ不足のため、句読点は規則で打ちました（録音の${hold.at_end ? "終了時" : "開始時"}に判断） · 空き ${gb(hold.free_mb)} GB（必要 ${gb(hold.needed_free_mb)} GB${model}）${commit}`;
}
const holdShort = (hold: MemoryHold | null | undefined) => hold
  ? `メモリ不足で規則の句読点（空き ${gb(hold.free_mb)} / 必要 ${gb(hold.needed_free_mb)} GB）`
  : null;
// Short form for the kept errors and slow recordings: only when it came near full scale.
const peakShort = (peak: PeakDetail | null | undefined) => peak && peak.near_full > 0
  ? `大きい音 ${(peak.peak_at_ms / 1000).toFixed(2)} 秒（上限近く ${peak.near_full} 個・${peak.near_full_bursts} か所${peak.near_gap ? "、音切れの近く" : ""}）`
  : null;
function loudnessLine(loudness: Loudness) {
  const verdict = loudness.peak_db <= -50 ? "（ほぼ無音: マイクの選択・音量・ミュートを確認）"
    : loudness.voiced_ms < 300 ? "（声らしい音がほとんどない）" : "";
  return `録音 ${(loudness.audio_ms / 1000).toFixed(1)} 秒 · いちばん大きい音 ${loudness.peak_db} dB · 声らしい音 ${(loudness.voiced_ms / 1000).toFixed(1)} 秒${verdict}`;
}
const LOW_FREE_MB = 700;
function gpuLine(gpu: GpuMemory) {
  const free = gpu.total_mb - gpu.used_mb;
  const others = gpu.ollama ? "Ollama（ローカルAI）が使用中" : gpu.other_programs > 0 ? `ほかの ${gpu.other_programs} 個のソフトが使用中` : "";
  return `使用 ${(gpu.used_mb / 1024).toFixed(1)} GB / ${(gpu.total_mb / 1024).toFixed(1)} GB · 空き ${(free / 1024).toFixed(1)} GB`
    + (others ? `（${others}）` : "")
    + (free < LOW_FREE_MB ? "（空きが少なく、認識が遅くなったり止まったりするおそれ）" : "");
}
const recoveryLabels: Record<Recovery, string> = {
  retried: "認識に一度失敗したため、認識エンジンを準備し直して録音全体をもう一度認識しました",
  salvaged: "もう一度の認識にも失敗したため、話している間に認識できた部分をクリップボードにコピーしました（最後の部分は含まれません）",
  lost: "もう一度の認識にも失敗し、話している間に認識できた部分もなかったため、入力していません",
};
const serviceLabels: Record<string, string> = { openai: "OpenAI", anthropic: "Anthropic" };
const service = (name: string) => serviceLabels[name] ?? name;
const streamFailureLabels: Record<string, string> = {
  audio_copy: "録音の写しが追いつかなかった",
  rescue_failed: "怪しい区間の認識し直しに失敗",
  rejected: "区間を認識できなかった",
  worker_error: "認識ワーカーの応答エラー",
  resample: "音声の変換に失敗",
};

function SummaryView({ summary }: { summary: NonNullable<DiagnosticsSnapshot["summary"]> }) {
  if (summary.attempts === 0) return null;
  const stats = summary.stop_to_complete;
  const reasons = summary.fallback_reasons
    .map(({ reason, count }) => `${reasonLabels[reason]} ${count}回`).join("、");
  return <div className="diagnostic-summary">
    <p>起動してからの集計: 試行 {summary.attempts} 回（入力・コピー {summary.delivered} 回 · 失敗 {summary.failed} 回{summary.empty ? ` · 文字にならず ${summary.empty} 回` : ""}）</p>
    <p className="detail">高速処理 {summary.fast_path} 回 · 通常処理に切り替え {summary.fallback} 回
      {summary.full_path > 0 && ` · 通常処理のみ ${summary.full_path} 回`}{reasons && `（理由: ${reasons}）`}</p>
    {stats && <p className="detail">停止から完了まで（直近 {stats.count} 回）: 中央値 {seconds(stats.median_ms)} · 遅い方から1割 {seconds(stats.p90_ms)} · 最大 {seconds(stats.max_ms)}</p>}
    {(summary.cloud ?? []).map((entry) => <p className="detail" key={`${entry.service}/${entry.model}`}>
      外部AIの整形 · {service(entry.service)} {entry.model}: 成功 {entry.ok} 回 · 失敗 {entry.failed} 回
      {entry.time && ` · 中央値 ${seconds(entry.time.median_ms)} · 最大 ${seconds(entry.time.max_ms)}`}</p>)}
  </div>;
}


export function newerDiagnostics(current: DiagnosticsSnapshot | null, incoming: DiagnosticsSnapshot): DiagnosticsSnapshot {
  return current && current.revision > incoming.revision ? current : incoming;
}

// Whisper's fast/full 30-second path does not exist for Parakeet; the row would mislead.
const isParakeet = (model: string) => model === "parakeet" || model === "parakeet_en";
const seconds = (ms: number | null | undefined) => ms == null ? "未計測" : `${(ms / 1000).toFixed(3)} 秒`;
const pathLabels: Record<RecognitionPath, string> = {
  short: "高速処理（録音の長さだけを処理）",
  full: "通常処理（毎回30秒分を処理）",
  short_fallback: "通常処理（30秒分）に切り替え",
};
const reasonLabels: Record<FallbackReason, string> = {
  empty: "結果が空", too_long: "長い録音（25秒超）のため最初から通常処理。失敗ではありません", token_limit: "出力が長すぎる",
  compression: "同じ内容の繰り返し", low_confidence: "認識の確信度が低い",
  no_speech: "音声がない可能性", too_dense: "話した長さに対して文字が多すぎる（繰り返しの疑い）", repeat: "同じ言葉の繰り返しを確かめるため、確実な通常処理で文字起こし", exception: "処理中の例外",
};
const polishLabels: Record<PolishResult, string> = {
  drafted: "下書きを作成", cancelled: "取消", not_local: "接続先がこのPCではない",
  unreachable: "Ollamaに接続できない", timeout: "時間切れ", rejected: "Ollamaがエラーを返した",
  bad_response: "応答を読み取れない", empty: "結果が空", changed: "文字が変わったため不採用",
};
const modelLabels: Record<DiagnosticModel, string> = { standard: "標準（turbo）", accurate: "高精度（large-v3）", dev_tiny: "検証用（tiny）", external: "開発用指定", cloud: "クラウド（Groq）", parakeet: "Parakeet 日本語", parakeet_en: "Parakeet 英語（英語ショートカット）", unknown: "不明" };
const outcomeLabels: Record<Outcome, string> = {
  sent_unverified: "貼り付けキー送信済み（挿入は未確認）",
  copied_only: "コピーのみ", empty: "認識結果なし", cancelled: "取消", failed: "失敗",
};
const stageLabels: Record<FailureStage, string> = {
  capture_start: "録音開始", capture_stop: "録音停止", capture_stream: "音声取得・変換",
  overlay: "録音表示", worker: "認識ワーカー", delivery: "コピー・入力",
};
// What recognition while speaking was doing when the stop came (from 0.3.28).
const stopDuringLabels: Record<StopDuring, string> = {
  part: "話の区切り", rescue: "疑わしい区切りの確実な認識し直し", guess: "録音中の仮の表示",
};
// How the wait after the stop divides (from 0.3.28).
function waitsText(waits: StopWaits | null | undefined) {
  if (!waits) return "";
  const parts = [["区切りの認識", waits.part_ms], ["認識し直し", waits.rescue_ms], ["仮の表示", waits.guess_ms]] as const;
  const shown = parts.filter(([, ms]) => ms > 0).map(([label, ms]) => `${label} ${seconds(ms)}`);
  return shown.length ? `。内訳: ${shown.join("、")}` : "";
}
// The longest the capture thread went without audio before a gap (from 0.3.28).
const stallText = (ms: number | null | undefined) => ms == null ? "" : ` · それまでの音声受信の最長の間隔 ${seconds(ms)}`;

// Rows shown only when measured.
const optionalRow = (key: TimingKey) => key === "retry_ms" || key === "handoff_ms";

const rows: Array<[TimingKey, string]> = [
  ["capture_start_ms", "録音開始処理"], ["audio_duration_ms", "取得した音声の長さ"],
  ["stop_queue_ms", "停止要求から停止処理の開始まで"],
  ["stream_stop_ms", "マイクストリームの終了"], ["conversion_ms", "音声確定・変換"],
  ["worker_roundtrip_ms", "認識要求の往復（音声送信・応答処理を含む）"],
  ["worker_total_ms", "ワーカー内の認識全体（往復の内訳）"],
  ["worker_frontend_ms", "音声準備（VADなど・認識全体の内訳）"],
  ["worker_decode_ms", "文字生成（認識全体の内訳）"],
  ["retry_ms", "失敗後のやり直し（エンジンの準備し直しと再認識。上の認識の往復には含まない）"],
  ["handoff_ms", "話しながらの認識の区切りを待った時間（停止後、残りの認識の前）"],
  ["processing_ms", "結果の処理"], ["punctuation_ms", "AIによる句読点（その設定のときのみ）"], ["polish_ms", "整形（整形モードのみ）"], ["delivery_ms", "コピー・入力処理"],
];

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
    if (failure.peak) lines.push(`  ${peakLine(failure.peak)}`);
    if (failure.memory_hold) lines.push(`  ${holdLine(failure.memory_hold)}`);
  }
  if (snapshot.history_problem) lines.push("", historyProblemLabels[snapshot.history_problem]);
  if (snapshot.recent_errors?.length) {
    lines.push("", "最近のエラー（新しい順、起動し直しても残る）:", ...snapshot.recent_errors.map((record) => `  ${errorLine(record)}`));
  }
  if (snapshot.recent_slow?.length) {
    lines.push("", `最近の遅かった回（停止から ${seconds(2000)} 以上、新しい順）:`, ...snapshot.recent_slow.map((record) => `  ${slowLine(record)}`));
  }
  if (snapshot.gaps && snapshot.gaps.since > 0) {
    lines.push("", `音切れの集計（${when(snapshot.gaps.since)} から）:`, ...gapLines(snapshot.gaps).map((line) => `  ${line}`));
  }
  const escape = escapeLine(snapshot.escape);
  if (escape) lines.push("", escape);
  const punctuation = punctuationStatsLine(snapshot.punctuation);
  if (punctuation) lines.push("", punctuation);
  const echo = echoStatsLine(snapshot.echo);
  if (echo) lines.push("", echo);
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
    if (latest.loudness) lines.push(`音の大きさ: ${loudnessLine(latest.loudness)}`);
    if (latest.peak) lines.push(`  ${peakLine(latest.peak)}`);
    if (latest.stream_parts != null) lines.push(`話しながらの認識: ${latest.stream_parts} 区間を先に処理${latest.stream_rescued ? `（認識し直し ${latest.stream_rescued}）` : ""}`);
    if (latest.stream_failure) lines.push(`話しながらの認識をやめた理由: ${streamFailureLabels[latest.stream_failure] ?? latest.stream_failure}`);
    if (latest.tentative_previews) lines.push(`仮の表示: ${latest.tentative_previews} 回 / 最も遅い回 ${seconds(latest.tentative_max_ms)}`);
    if (latest.stopped_during) lines.push(`止めたとき裏で認識していたもの: ${stopDuringLabels[latest.stopped_during]}${waitsText(latest.stop_waits)}`);
    if (latest.callback_wait_ms != null) lines.push(`音声受信の最長の間隔: ${seconds(latest.callback_wait_ms)}`);
    if (latest.echo_checks?.checked) lines.push(`前の文と同じ言葉が出た区間: ${echoText(latest.echo_checks)}`);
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

type AppMemory = { name: string; mb: number };
/** The programs holding the most memory, read only when the user asks. Shown here only:
 * not kept, not logged, and not part of the copied diagnostics. */
function MemoryApps() {
  const [apps, setApps] = useState<AppMemory[] | null>(null);
  const [busy, setBusy] = useState(false);
  const look = async () => {
    setBusy(true);
    try {
      setApps(await invoke<AppMemory[]>("memory_top_apps"));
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
  // Sits in the panel's heading, so it works without opening the panel: the click must
  // not also open or close it.
  return <span className="diagnostics-copy">
    {result && <span className="detail" role="status">{result} </span>}
    <button type="button" onClick={(event) => { event.preventDefault(); event.stopPropagation(); void copy(); }}>診断をまとめてコピー</button>
  </span>;
}

export function DiagnosticsPanel({ snapshot }: { snapshot: DiagnosticsSnapshot | null }) {
  const latest = snapshot?.latest;
  const failure = snapshot?.last_error;
  const empty = snapshot?.last_empty;
  return <details className="panel diagnostics">
    <summary><span>速度・エラー診断</span><CopyDiagnostics snapshot={snapshot} /></summary>
    {/* Scrolls inside its own box, so opening it does not lengthen the window. */}
    <div className="diagnostics-body">
    <Help as="p" className="detail" title="処理時間・エラー・件数の数字だけを記録します（音声・認識本文は含みません）。">最近のエラーと遅かった回（各5件まで）、音切れの集計、入力前のEscの返却とAIの句読点の回数は、起動し直しても残ります。そのほかはアプリ終了時に消えます。</Help>
    {snapshot?.history_problem && <p className="detail" role="status">{historyProblemLabels[snapshot.history_problem]}</p>}
    {snapshot?.summary && <SummaryView summary={snapshot.summary} />}
    {failure && <div className="diagnostic-error" role="status">
      <Help as="p" title={<>最後のエラー · 試行 {failure.attempt}: {stageLabels[failure.stage] ?? failure.stage}</>}>その後に成功しても、この診断は残ります。</Help>
      <p><code>{failure.code}{failure.backend_kind ? ` / ${failure.backend_kind}` : ""}</code></p>
      {failure.fault_position && <p className="detail">
        発生位置: 録音開始から {(failure.fault_position.audio_ms / 1000).toFixed(2)} 秒（{failure.fault_position.callback === 0 ? "音声が届く前" : `${failure.fault_position.callback} 回目の音声受信の後`}）
        · この録音での欠落通知: {failure.fault_position.xruns} 回
        {failure.fault_position.later_faults ? ` · その後のエラー: ${failure.fault_position.later_faults} 回（種類は最初のエラーで判断）` : ""}
        {stallText(failure.fault_position.fault_wait_ms)}</p>}
      {failure.memory && <p className="detail">
        そのときのメモリ: 使用率 {failure.memory.load_percent}% · 空き {(failure.memory.available_mb / 1024).toFixed(1)} GB · {commitLine(failure.memory)}
        {memoryTight(failure.memory) && "（メモリ不足の可能性が高い）"}</p>}
      {failure.gpu && <p className="detail">そのときのGPUメモリ: {gpuLine(failure.gpu)}</p>}
      {failure.peak && <p className="detail">{peakLine(failure.peak)}</p>}
      {failure.memory_hold && <p className="detail">{holdLine(failure.memory_hold)}</p>}
    </div>}
    {snapshot?.recent_errors?.length ? <div className="diagnostic-summary">
      <p>最近のエラー（新しい順・5件まで）</p>
      {snapshot.recent_errors.map((record) => <p className="detail" key={`${record.at}-${record.report.attempt}`}>{errorLine(record)}</p>)}
    </div> : null}
    {snapshot?.recent_slow?.length ? <div className="diagnostic-summary">
      <p>最近の遅かった回（停止から2秒以上・5件まで）</p>
      {snapshot.recent_slow.map((record) => <p className="detail" key={`${record.at}-${record.attempt}`}>{slowLine(record)}</p>)}
    </div> : null}
    {snapshot?.gaps && snapshot.gaps.since > 0 ? <div className="diagnostic-summary">
      <Help as="p" title={<>音切れの集計（{when(snapshot.gaps.since)} から）</>}>メモリの使用率が高いときほど音切れが多ければ、メモリ不足が原因と考えられます。</Help>
      {gapLines(snapshot.gaps).map((line) => <p className="detail" key={line}>{line}</p>)}
    </div> : null}
    {escapeLine(snapshot?.escape) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={escapeLine(snapshot?.escape)}>入力はそのまま行っています。Escが入力先のアプリで効かないときの手がかりです。</Help>
    </div>}
    {punctuationStatsLine(snapshot?.punctuation) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={punctuationStatsLine(snapshot?.punctuation)}>PC内のAIに句読点を頼んだ部分の数（句読点のない部分は1録音でまとめて1回の通信で頼むので、通信の回数ではありません）と、その答えを使えたかの数字だけです（文章は残しません）。使えなかった回は規則で補っています。起動し直しても残ります。</Help>
    </div>}
    {echoStatsLine(snapshot?.echo) && <div className="diagnostic-summary">
      <Help as="p" className="detail" title={echoStatsLine(snapshot?.echo)}>話しながらの認識で、前の文と同じ言葉が8文字以上続いて出た区間は、前の文を渡さずに認識し直します。同じ言葉が出なくなれば、話していない繰り返しとみて差し替えます。数字だけで、文章は残しません。</Help>
    </div>}
    <MemoryApps />
    {empty && empty.attempt !== latest?.attempt && <div className="diagnostic-error" role="status">
      <p>最後に文字にならなかった録音 · 試行 {empty.attempt}</p>
      {empty.loudness && <p className="detail">{loudnessLine(empty.loudness)}</p>}
      {empty.startup_xruns ? <p className="detail">録音開始時の欠落: {empty.startup_xruns} 回</p> : null}
    </div>}
    {latest ? <>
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
    </> : <p>まだ処理時間の記録はありません。</p>}
    </div>
  </details>;
}
