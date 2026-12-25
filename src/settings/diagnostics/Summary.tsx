import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import { service, reasonLabels } from "./labels";
import { seconds } from "./lines";

/** The recordings since the app started, in numbers. */
export function Summary({ summary }: { summary: NonNullable<DiagnosticsSnapshot["summary"]> }) {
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
