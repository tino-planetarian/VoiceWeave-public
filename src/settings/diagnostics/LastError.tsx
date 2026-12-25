import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import { Help } from "../fields/Help";
import { stageLabels } from "./labels";
import { stallText, peakLine, memoryTight, commitLine, holdLine, gpuLine } from "./lines";

/** The last error of this run, kept when later recordings succeed. */
export function LastError({ failure }: { failure: NonNullable<DiagnosticsSnapshot["last_error"]> }) {
  return <div className="diagnostic-error" role="status">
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
  </div>;
}
