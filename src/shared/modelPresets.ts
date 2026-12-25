// What each recognition model is called, about how much it downloads, and whether it is
// on trial: one file (model_presets.json) shared with the Rust side and the worker's
// tests, so a new model is described once.
import file from "./model_presets.json";

type Preset = { label: string; model_name?: string; size?: string; engine: string; trial: boolean };
const presets: Record<string, Preset> = file.presets;

/** The model as the settings list names it ("未準備" when none or unknown). */
export const presetLabel = (preset: string | null) => (preset && presets[preset]?.label) || "未準備";

/** The model as its installation names it. */
export const modelName = (preset: string) => presets[preset]?.model_name;

/** About how much the model downloads. */
export const modelSize = (preset: string) => presets[preset]?.size;

/** The engine that runs the model ("whisper", "nemo_ctc"…); "whisper" when unknown, as on
 * the Rust side (recognizer/models.rs: a development model is Whisper). */
export const presetEngine = (preset: string) => presets[preset]?.engine ?? "whisper";

/** Models on trial. */
export const trialPresets = () => Object.keys(presets).filter((preset) => presets[preset].trial);

export const isTrialPreset = (preset: string) => presets[preset]?.trial ?? false;
