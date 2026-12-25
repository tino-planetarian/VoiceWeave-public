// How speech is recognized now, as the settings window explains it.
import type { EngineStatus } from "../../shared/bindings/EngineStatus";
import type { ModelAvailability } from "../../shared/bindings/ModelAvailability";
import type { Settings } from "../../shared/bindings/Settings";
import { presetEngine } from "../../shared/modelPresets";

export type Recognition = ReturnType<typeof recognitionNow>;

export function recognitionNow({ screen, saved, engine, models, installing, captureEnabled, gpuMissing }: {
  /** The settings as edited on screen, and as saved. */
  screen: Settings | null;
  saved: Settings | null;
  engine: EngineStatus | null;
  models: ModelAvailability[];
  installing: boolean;
  captureEnabled: boolean;
  gpuMissing: boolean;
}) {
  const inCloud = saved?.recognition.mode === "cloud";
  const loading = engine?.phase === "loading";
  const ready = engine?.phase === "ready";
  // The chosen model, not always the standard one: a PC without a GPU may use only
  // Parakeet (review 2026-12-17, A5-05).
  const preset = screen?.recognition.preset ?? "standard";
  // Whisper on the CPU does not recognize while speaking (pipeline/recognizer.rs
  // keeps_up): no NVIDIA GPU, or the engine fell back to the CPU (review
  // 2026-12-17, A5-04/C5-07).
  const whisper = presetEngine(engine?.active_preset ?? preset) === "whisper";
  return {
    inCloud,
    loading,
    ready,
    /** Voice input cannot work yet: the chosen model is not on this PC. */
    needsModel: captureEnabled && !inCloud && !installing && models.length > 0
      && !engine?.external_override
      && !models.some((model) => model.preset === preset && model.files_present),
    whisperOnCpu: whisper && !inCloud && (gpuMissing || (ready && engine?.device === "cpu")),
    /** The engine's state in words; null without voice input. */
    label: !engine?.enabled ? null
      : loading ? "モデルを検査・準備中…"
        : !ready ? "利用できません。モデルと通知を確認してください"
          : inCloud ? "利用可能（クラウド・Groq）" : `利用可能（${engine.device === "cuda" ? "GPU" : "CPU"}）`,
  };
}
