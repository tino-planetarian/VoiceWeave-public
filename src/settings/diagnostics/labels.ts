// What the diagnostics' codes are called on screen. Each list covers every code of its Rust
// type (ts-rs, `cargo test export_bindings`), so a new one cannot be shown without a label.
import type { CaptureFault } from "../../shared/bindings/CaptureFault";
import type { CloudError } from "../../shared/bindings/CloudError";
import type { DiagnosticModel } from "../../shared/bindings/DiagnosticModel";
import type { FailureStage } from "../../shared/bindings/FailureStage";
import type { FallbackReason } from "../../shared/bindings/FallbackReason";
import type { HistoryProblem } from "../../shared/bindings/HistoryProblem";
import type { LocalModelKind } from "../../shared/bindings/LocalModelKind";
import type { MicrophoneKind } from "../../shared/bindings/MicrophoneKind";
import type { Outcome } from "../../shared/bindings/Outcome";
import type { PolishResult } from "../../shared/bindings/PolishResult";
import type { RecognitionPath } from "../../shared/bindings/RecognitionPath";
import type { Recovery } from "../../shared/bindings/Recovery";
import type { SendMarks } from "../../shared/bindings/SendMarks";
import type { Step } from "../../shared/bindings/Step";
import type { StopDuring } from "../../shared/bindings/StopDuring";

// How the latest recording's audio stopped, when it did (review 2026-12-10, A3-07).
export const captureFaultLabels: Record<CaptureFault, string> = {
  startup_gaps: "録音の開始直後に音声の欠落が続き、録音できませんでした",
  other: "録音中に音声を取得できなくなりました（音切れ以外の理由）",
};
export const localModelLabels: Record<LocalModelKind, string> = { gemma3_4b: "gemma3:4b", qwen25_7b: "qwen2.5:7b", other: "その他のモデル" };
export const historyProblemLabels: Record<HistoryProblem, string> = {
  unreadable: "前回までの診断履歴が壊れていて読み込めませんでした。元のファイルは diagnostics-history.broken-（数字）.json として同じフォルダーに残し、今回は空の履歴から始めています",
  not_set_aside: "前回までの診断履歴が壊れていて読み込めず、別の名前にもできませんでした。元のファイルはそのまま残し、今回の記録は保存しません",
  newer: "診断履歴は新しい版のアプリが書いたもので、読み込めませんでした。そのまま残し、今回の記録は保存しません",
  locked: "診断履歴を今は読み込めませんでした（ほかのプログラムが使用中など）。そのまま残し、今回の記録は保存しません",
  not_saved: "診断履歴を保存できませんでした。最近の記録は、起動し直すと残りません",
};
export const cloudFallbackLabels: Record<CloudError, string> = {
  no_key: "APIキー未登録", unreachable: "接続できない", timeout: "応答が遅い", unauthorized: "APIキーが無効",
  limited: "利用上限", rejected: "要求を受け付けない", model_gone: "モデルを使えない", bad_response: "応答を読めない", empty: "応答が空", late: "PCの結果を先に採用",
};
// Points inside the send step, in the order WinHTTP passes them.
export const markLabels: Record<keyof SendMarks, string> = {
  proxy_ms: "プロキシ検出", resolving_ms: "名前解決開始", resolved_ms: "名前解決済み", connecting_ms: "接続開始",
  connected_ms: "接続済み", sending_ms: "送信開始", sent_ms: "送信完了",
} as const;
export const cloudStepLabels: Record<Step, string> = { open: "準備", send: "接続・送信", wait: "返事待ち", read: "受信" };
export const recoveryLabels: Record<Recovery, string> = {
  retried: "認識に一度失敗したため、認識エンジンを準備し直して録音全体をもう一度認識しました",
  salvaged: "もう一度の認識にも失敗したため、話している間に認識できた部分をクリップボードにコピーしました（最後の部分は含まれません）",
  lost: "もう一度の認識にも失敗し、話している間に認識できた部分もなかったため、入力していません",
};
const serviceLabels: Record<string, string> = { openai: "OpenAI", anthropic: "Anthropic" };
export const service = (name: string) => serviceLabels[name] ?? name;
export const streamFailureLabels: Record<string, string> = {
  audio_copy: "録音の写しが追いつかなかった",
  rescue_failed: "怪しい区間の認識し直しに失敗",
  rejected: "区間を認識できなかった",
  worker_error: "認識ワーカーの応答エラー",
  resample: "音声の変換に失敗",
};
export const pathLabels: Record<RecognitionPath, string> = {
  short: "高速処理（録音の長さだけを処理）",
  full: "通常処理（毎回30秒分を処理）",
  short_fallback: "通常処理（30秒分）に切り替え",
};
export const microphoneLabels: Record<MicrophoneKind, string> = {
  built_in: "内蔵のマイク", usb: "USBのマイク", bluetooth: "Bluetoothのマイク", virtual: "仮想のマイク", other: "そのほかのマイク",
};
export const reasonLabels: Record<FallbackReason, string> = {
  empty: "結果が空", too_long: "長い録音（25秒超）のため最初から通常処理。失敗ではありません", token_limit: "出力が長すぎる",
  compression: "同じ内容の繰り返し", low_confidence: "認識の確信度が低い",
  no_speech: "音声がない可能性", too_dense: "話した長さに対して文字が多すぎる（繰り返しの疑い）", repeat: "同じ言葉の繰り返しを確かめるため、確実な通常処理で文字起こし", exception: "処理中の例外",
};
export const polishLabels: Record<PolishResult, string> = {
  drafted: "下書きを作成", cancelled: "取消", not_local: "接続先がこのPCではない",
  unreachable: "Ollamaに接続できない", timeout: "時間切れ", rejected: "Ollamaがエラーを返した",
  bad_response: "応答を読み取れない", empty: "結果が空", changed: "文字が変わったため不採用",
};
export const modelLabels: Record<DiagnosticModel, string> = { standard: "標準（turbo）", accurate: "高精度（large-v3）", dev_tiny: "検証用（tiny）", external: "開発用指定", cloud: "クラウド（Groq）", parakeet: "Parakeet 日本語", parakeet_en: "Parakeet 英語（英語ショートカット）", unknown: "不明" };
export const outcomeLabels: Record<Outcome, string> = {
  sent_unverified: "貼り付けキー送信済み（挿入は未確認）",
  copied_only: "コピーのみ", empty: "認識結果なし", cancelled: "取消", failed: "失敗",
};
export const stageLabels: Record<FailureStage, string> = {
  capture_start: "録音開始", capture_stop: "録音停止", capture_stream: "音声取得・変換",
  overlay: "録音表示", worker: "認識ワーカー", delivery: "コピー・入力",
};
// What recognition while speaking was doing when the stop came (from 0.3.28).
export const stopDuringLabels: Record<StopDuring, string> = {
  part: "話の区切り", rescue: "疑わしい区切りの確実な認識し直し", guess: "録音中の仮の表示",
};
export const bandLabels = ["80%未満", "80〜89%", "90%以上"];
