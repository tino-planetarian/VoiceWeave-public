// The diagnostics in words, one line for each subject: the same on screen and in the copy.
import type { CaptureFault } from "../../shared/bindings/CaptureFault";
import type { CloudError } from "../../shared/bindings/CloudError";
import type { CloudTrace } from "../../shared/bindings/CloudTrace";
import type { CorrectionStats } from "../../shared/bindings/CorrectionStats";
import type { EchoChecks } from "../../shared/bindings/EchoChecks";
import type { ReplyChecks } from "../../shared/bindings/ReplyChecks";
import type { ReplyStats } from "../../shared/bindings/ReplyStats";
import type { EchoStats } from "../../shared/bindings/EchoStats";
import type { EscapeStats } from "../../shared/bindings/EscapeStats";
import type { FailureReport } from "../../shared/bindings/FailureReport";
import type { GapStats } from "../../shared/bindings/GapStats";
import type { GpuMemory } from "../../shared/bindings/GpuMemory";
import type { Loudness } from "../../shared/bindings/Loudness";
import type { MemoryHold } from "../../shared/bindings/MemoryHold";
import type { MemoryState } from "../../shared/bindings/MemoryState";
import type { Microphone } from "../../shared/bindings/Microphone";
import type { MicrophoneStats } from "../../shared/bindings/MicrophoneStats";
import type { PeakDetail } from "../../shared/bindings/PeakDetail";
import type { PunctuationCalls } from "../../shared/bindings/PunctuationCalls";
import type { PunctuationStats } from "../../shared/bindings/PunctuationStats";
import type { PunctuationStep } from "../../shared/bindings/PunctuationStep";
import type { PunctuationSteps } from "../../shared/bindings/PunctuationSteps";
import type { SlowRecord } from "../../shared/bindings/SlowRecord";
import type { StopWaits } from "../../shared/bindings/StopWaits";
import type { Timings } from "../../shared/bindings/Timings";
import {
  captureFaultLabels, localModelLabels, microphoneLabels, cloudFallbackLabels, markLabels, cloudStepLabels,
  reasonLabels, modelLabels, stageLabels, stopDuringLabels, bandLabels,
} from "./labels";

// --- Numbers and times ---
export const seconds = (ms: number | null | undefined) => ms == null ? "未計測" : `${(ms / 1000).toFixed(3)} 秒`;
// Wall-clock times of the kept records, in the PC's own time zone.
export const when = (at: number) => new Date(at * 1000).toLocaleString("ja-JP", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
const gb = (mb: number) => (mb / 1024).toFixed(1);

// --- The recording: how it went, how loud it was, and gaps ---
export function captureLine(report: { audio_gap: boolean | null; capture_fault: CaptureFault | null }) {
  if (report.audio_gap) return "録音の途中で音声が途切れました（途中の音切れ）";
  return report.capture_fault ? captureFaultLabels[report.capture_fault] : null;
}
// Errors after the first fatal one, which alone decides the kind (C3-07).
export const laterFaults = (count: number | undefined) => count ? ` / その後のエラー ${count} 回` : "";
// The longest the capture thread went without audio before a gap (from 0.3.28).
export const stallText = (ms: number | null | undefined) => ms == null ? "" : ` · それまでの音声受信の最長の間隔 ${seconds(ms)}`;
export function loudnessLine(loudness: Loudness) {
  const verdict = loudness.peak_db <= -50 ? "（ほぼ無音: マイクの選択・音量・ミュートを確認）"
    : loudness.voiced_ms < 300 ? "（声らしい音がほとんどない）" : "";
  return `録音 ${(loudness.audio_ms / 1000).toFixed(1)} 秒 · いちばん大きい音 ${loudness.peak_db} dB · 声らしい音 ${(loudness.voiced_ms / 1000).toFixed(1)} 秒${verdict}`;
}
// Where the loudest moment was (2026-12-18): one or a few samples near full scale, or
// one next to a gap, suggest a click from the device; many in bursts, breath or a voice.
export function peakLine(peak: PeakDetail) {
  const near = peak.near_full === 0 ? "上限近く（-1 dB以上）の音なし"
    : `上限近く（-1 dB以上）の音 ${peak.near_full} 個・${peak.near_full_bursts} か所`;
  const gap = peak.xruns === 0 ? "音切れなし"
    : `音切れ ${peak.xruns} 回${peak.near_gap ? "（いちばん大きい音のすぐ近く）" : ""}`;
  return `いちばん大きい音は録音開始から ${(peak.peak_at_ms / 1000).toFixed(2)} 秒（変換前 ${peak.peak_db} dB） · ${near} · ${gap}`;
}
// Short form for the kept errors and slow recordings: only when it came near full scale.
const peakShort = (peak: PeakDetail | null | undefined) => peak && peak.near_full > 0
  ? `大きい音 ${(peak.peak_at_ms / 1000).toFixed(2)} 秒（上限近く ${peak.near_full} 個・${peak.near_full_bursts} か所${peak.near_gap ? "、音切れの近く" : ""}）`
  : null;
// Gaps in the middle, warnings at the start, too many gaps at the start and other
// microphone faults are counted apart (review 2026-12, N-11).
export function gapLines(gaps: GapStats) {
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
// How giving Esc back before input went (review 2026-12-10, C3-02). Shown only once
// something went wrong; input goes ahead either way.
export function escapeLine(stats: EscapeStats | undefined) {
  if (!stats || stats.since === 0) return null;
  const missed = stats.not_posted + stats.timed_out + stats.unregister_failed;
  if (missed === 0) return null;
  return `入力の前にEscを返せなかった回数（${when(stats.since)} から）: 依頼を送れず ${stats.not_posted} / 0.2秒で返し終わらず ${stats.timed_out} / Windowsが解除を拒否 ${stats.unregister_failed}（返せた回数 ${stats.released}）`;
}

// --- The PC's memory and the GPU's ---
// Same limits as is_tight in src-tauri/src/memory/gate.rs (free 1.5 GB, committed memory
// left 2 GB): amounts, so a large PC at a high percentage is not called short.
export function memoryTight(memory: MemoryState) {
  return memory.available_mb < 1536 || (memory.commit_free_mb != null && memory.commit_free_mb < 2048);
}
export function commitLine(memory: MemoryState) {
  return `仮想メモリ ${memory.commit_percent}%${memory.commit_free_mb != null ? `（残り ${(memory.commit_free_mb / 1024).toFixed(1)} GB）` : ""}`;
}
function memoryLine(memory: MemoryState) {
  return `使用率 ${memory.load_percent}% · 空き ${(memory.available_mb / 1024).toFixed(1)} GB · ${commitLine(memory)}`
    + (memoryTight(memory) ? "（メモリ不足。認識が遅くなったり、録音が途切れたりするおそれ）" : "");
}
export function memoryLines(latest: { memory_start?: MemoryState | null; memory_end?: MemoryState | null }) {
  const lines: string[] = [];
  if (latest.memory_start) lines.push(`録音開始時のメモリ: ${memoryLine(latest.memory_start)}`);
  if (latest.memory_end) lines.push(`処理完了時のメモリ: ${memoryLine(latest.memory_end)}`);
  return lines;
}
// Why low memory held the local-AI punctuation back (2026-12-18): the free memory against
// what it needed (the room, the model still to load, the margin after being short), and
// the committed memory left (review 2026-12-17, A5-03/C5-08).
export function holdLine(hold: MemoryHold) {
  const commit = hold.commit_free_mb == null ? "" : ` · 仮想メモリの残り ${gb(hold.commit_free_mb)} GB（必要 ${gb(hold.needed_commit_mb)} GB）`;
  const model = hold.model_mb > 0 ? `、うちAIのモデルを読み込む分 ${gb(hold.model_mb)} GB` : "";
  return `メモリ不足のため、句読点は規則で打ちました（録音の${hold.at_end ? "終了時" : "開始時"}に判断） · 空き ${gb(hold.free_mb)} GB（必要 ${gb(hold.needed_free_mb)} GB${model}）${commit}`;
}
const holdShort = (hold: MemoryHold | null | undefined) => hold
  ? `メモリ不足で規則の句読点（空き ${gb(hold.free_mb)} / 必要 ${gb(hold.needed_free_mb)} GB）`
  : null;
const LOW_FREE_MB = 700;
export function gpuLine(gpu: GpuMemory) {
  const free = gpu.total_mb - gpu.used_mb;
  const others = gpu.ollama ? "Ollama（ローカルAI）が使用中" : gpu.other_programs > 0 ? `ほかの ${gpu.other_programs} 個のソフトが使用中` : "";
  return `使用 ${(gpu.used_mb / 1024).toFixed(1)} GB / ${(gpu.total_mb / 1024).toFixed(1)} GB · 空き ${(free / 1024).toFixed(1)} GB`
    + (others ? `（${others}）` : "")
    + (free < LOW_FREE_MB ? "（空きが少なく、認識が遅くなったり止まったりするおそれ）" : "");
}

// --- The microphone: its connection and a number, never its name ---
export function microphoneName(microphone: Microphone, stats: MicrophoneStats | null | undefined) {
  const known = stats?.microphones.find((entry) => entry.microphone.key === microphone.key && entry.microphone.kind === microphone.kind);
  return `${microphoneLabels[microphone.kind] ?? "マイク"}${known?.number ?? ""}`;
}
export function microphoneLines(stats: MicrophoneStats | null | undefined) {
  return (stats?.microphones ?? []).map(({ microphone, gaps, last_at }) =>
    `${microphoneName(microphone, stats)}: 録音 ${gaps.recordings} 回 · 途中の音切れ ${gaps.mid_gaps} 回 · 開始直後の欠落 ${gaps.start_gaps} 回`
      + (gaps.start_failures + gaps.other_faults > 0 ? ` · 開始時の失敗 ${gaps.start_failures} 回 · ほかの録音障害 ${gaps.other_faults} 回` : "")
      + ` · 最後に使用 ${when(last_at)}`);
}

// --- Recognition: here or in the cloud, and the wait after the stop ---
// Whisper's fast/full 30-second path does not exist for Parakeet; the row would mislead.
export const isParakeet = (model: string) => model === "parakeet" || model === "parakeet_en";
// How the wait after the stop divides (from 0.3.28).
export function waitsText(waits: StopWaits | null | undefined) {
  if (!waits) return "";
  const parts = [["区切りの認識", waits.part_ms], ["認識し直し", waits.rescue_ms], ["仮の表示", waits.guess_ms]] as const;
  const shown = parts.filter(([, ms]) => ms > 0).map(([label, ms]) => `${label} ${seconds(ms)}`);
  return shown.length ? `。内訳: ${shown.join("、")}` : "";
}
// Words the recognizer copied from the earlier text instead of hearing them (2026-12-25).
export const echoText = (checks: EchoChecks) => `${checks.checked} 区間を認識し直し、${checks.replaced} 区間を差し替え`;
export const replyText = (checks: ReplyChecks) => `${checks.checked} 回調べ、${checks.removed} 回消した`;
export function replyStatsLine(stats: ReplyStats | undefined) {
  if (!stats?.checks.checked) return "";
  return `文末の返事・決まり文句の集計（${when(stats.since)} から）: ${replyText(stats.checks)}`;
}
// Text boxes followed after typing, for the words the user corrects (from 0.3.34).
export function correctionLine(stats: CorrectionStats | undefined) {
  if (!stats || stats.since === 0) return null;
  return `入力後の直しの確認（${when(stats.since)} から）: 候補を出した ${stats.suggested} / 直したが候補なし ${stats.edited} / 直しなし ${stats.unchanged} / 欄を読めず ${stats.unreadable} / 読み取りが遅く中止 ${stats.slow}`;
}
export function echoStatsLine(stats: EchoStats | undefined) {
  if (!stats || stats.since === 0) return null;
  return `前の文と同じ言葉が出た区間の集計（${when(stats.since)} から、${stats.recordings} 回の録音）: ${echoText(stats.checks)}`;
}
function marksLine(marks: CloudTrace["marks"]) {
  if (!marks) return "";
  const seen = (Object.keys(markLabels) as (keyof typeof markLabels)[])
    .filter((key) => marks[key] != null)
    .map((key) => `${markLabels[key]} ${seconds(marks[key])}`);
  return seen.length ? `［送信の内訳: ${seen.join(" → ")}］` : "";
}
// Times only: where a slow or failed cloud request stopped (2026-12-09).
export function cloudAttemptLine(trace: CloudTrace) {
  const parts = [`接続・送信 ${seconds(trace.send_ms)}`, `返事待ち ${seconds(trace.wait_ms)}`, `受信 ${seconds(trace.read_ms)}`];
  if (trace.status != null) parts.push(`応答 ${trace.status}`);
  const stop = trace.stopped_in ? `（${cloudStepLabels[trace.stopped_in]}で${trace.abandoned ? "止まったまま" : "失敗"}${trace.error_code != null ? ` · エラー ${trace.error_code}` : ""}）` : "";
  return parts.join(" · ") + stop + marksLine(trace.marks);
}
// Why this PC's result went in. Taking this PC's result first is not a cloud failure
// (review 2026-12-14, C4-09).
export function fallbackText(reason: CloudError) {
  const label = cloudFallbackLabels[reason] ?? reason;
  return reason === "late" ? `${label}（クラウドの返事を待たず）` : `クラウドで認識できず（${label}）`;
}
export function localUsedLine(used: boolean | null | undefined) {
  // "At once" was not always true: this PC may start a few seconds later (C4-09).
  return used == null ? null : used ? "このPCでも認識し、その結果を使用" : "このPCでも認識（クラウドの結果を使用）";
}

// --- Punctuation by the local AI ---
// Local-AI punctuation requests and what became of them (2026-12-13): where 。 is lost.
export function callsLine(calls: PunctuationCalls) {
  // Not sent for lack of time (0.3.25): only when it happened.
  const skipped = calls.skipped ? ` / 時間が足りず送らず ${calls.skipped}` : "";
  // Parts and judgings, not requests: the parts go in one request (review 2026-12-17, C5-08).
  return `頼んだ部分 ${calls.asked} / 使えた ${calls.used} / 文字が変わり不採用 ${calls.changed} / 間に合わず ${calls.late} / その他の失敗 ${calls.failed}${skipped}`;
}
// The two steps after a recording, with the model's loading (2026-12-14): which step a
// slow first recording spent its time in.
function stepLine(name: string, step: PunctuationStep) {
  const sec = (ms: number) => (ms / 1000).toFixed(1);
  const load = step.load_ms != null && step.load_ms >= 100 ? `、うちAIの読み込み ${sec(step.load_ms)}秒` : "";
  const signed = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
  if (step.calls.asked === 0 && step.calls.skipped) return `${name}（時間が足りず送らず）`;
  return `${name} ${sec(step.ms)}秒（頼んだ部分 ${step.calls.asked} / 使えた ${step.calls.used}${load} · 「、」${signed(step.commas)} 「。」${signed(step.stops)}）`;
}
export function stepsLine(steps: PunctuationSteps | null | undefined) {
  if (!steps) return null;
  const parts = [steps.fill && stepLine("句読点のない部分を補う", steps.fill), steps.judge && stepLine("文の終わりの判断", steps.judge)].filter(Boolean);
  return parts.length ? parts.join(" · ") : null;
}
export function punctuationStatsLine(stats: PunctuationStats | undefined) {
  if (!stats || stats.since === 0) return null;
  return `AIによる句読点の集計（${when(stats.since)} から、${stats.recordings} 回の録音）: ${callsLine(stats.calls)}`;
}

// --- The kept errors and slow recordings ---
const runLabel = (earlier: boolean) => earlier ? "（前回までの起動）" : "";
export function errorLine(record: { at: number; earlier_run: boolean; report: FailureReport }, microphones?: MicrophoneStats | null) {
  const { report } = record;
  const position = report.fault_position ? ` · 録音開始から ${(report.fault_position.audio_ms / 1000).toFixed(2)} 秒${laterFaults(report.fault_position.later_faults)}${stallText(report.fault_position.fault_wait_ms)}` : "";
  const memory = report.memory ? ` · メモリ ${report.memory.load_percent}%（仮想 ${report.memory.commit_percent}%）` : "";
  const cloud = [
    report.cloud_fallback ? fallbackText(report.cloud_fallback) : null,
    ...(report.cloud_attempts ?? []).map((trace, index) => `クラウドの通信 ${index + 1}: ${cloudAttemptLine(trace)}`),
  ].filter(Boolean).map((part) => ` · ${part}`).join("");
  const peak = peakShort(report.peak);
  const hold = holdShort(report.memory_hold);
  return `${when(record.at)}${runLabel(record.earlier_run)} 試行 ${report.attempt}: ${stageLabels[report.stage] ?? report.stage} / ${report.code}${report.backend_kind ? ` / ${report.backend_kind}` : ""}${position}${memory}${peak ? ` · ${peak}` : ""}${hold ? ` · ${hold}` : ""}${report.microphone ? ` · ${microphoneName(report.microphone, microphones)}` : ""}${cloud}`;
}
export function slowLine(record: SlowRecord, microphones?: MicrophoneStats | null) {
  const parts = [`${when(record.at)}${runLabel(record.earlier_run)} 試行 ${record.attempt}: ${seconds(record.stop_to_complete_ms)}`, modelLabels[record.model]];
  if (record.audio_ms != null) parts.push(`録音 ${(record.audio_ms / 1000).toFixed(1)} 秒`);
  if (record.worker_ms != null) parts.push(`認識の往復 ${seconds(record.worker_ms)}`);
  if (record.path === "short_fallback") parts.push(`通常処理に切り替え${record.fallback_reason ? `（${reasonLabels[record.fallback_reason]}）` : ""}`);
  if (record.memory) parts.push(`メモリ ${record.memory.load_percent}%（空き ${(record.memory.available_mb / 1024).toFixed(1)} GB、仮想 ${record.memory.commit_percent}%）`);
  if (record.gpu) parts.push(`GPU空き ${((record.gpu.total_mb - record.gpu.used_mb) / 1024).toFixed(1)} GB${record.gpu.ollama ? "（Ollama使用中）" : ""}`);
  if (record.microphone) parts.push(microphoneName(record.microphone, microphones));
  const peak = peakShort(record.peak);
  if (peak) parts.push(peak);
  if (record.retry_ms != null) parts.push(`再準備 ${seconds(record.retry_ms)}`);
  if (record.handoff_ms != null && record.handoff_ms >= 100) parts.push(`区切りの待ち ${seconds(record.handoff_ms)}${record.stopped_during ? `（${stopDuringLabels[record.stopped_during]}${waitsText(record.stop_waits)}）` : ""}`);
  if (record.callback_wait_ms != null && record.callback_wait_ms >= 50) parts.push(`音声受信の最長の間隔 ${seconds(record.callback_wait_ms)}`);
  if (record.echo_checks?.checked) parts.push(`前の文と同じ言葉: ${echoText(record.echo_checks)}`);
  if (record.reply_checks?.checked) parts.push(`文末の返事・決まり文句: ${replyText(record.reply_checks)}`);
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

// --- The table of times ---
type TimingKey = keyof Timings;
// Rows shown only when measured.
export const optionalRow = (key: TimingKey) => key === "retry_ms" || key === "handoff_ms";
export const rows: Array<[TimingKey, string]> = [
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
