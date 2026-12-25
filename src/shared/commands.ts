// Every command of the app, with its types: the one place that knows their names. The
// Rust side is src-tauri/src/app/commands; scripts/test-commands.cjs compares the names
// and the arguments of both sides.
import { invoke } from "@tauri-apps/api/core";
import type { AppMemory } from "./bindings/AppMemory";
import type { AutostartStatus } from "./bindings/AutostartStatus";
import type { Candidate } from "./bindings/Candidate";
import type { CudaStatus } from "./bindings/CudaStatus";
import type { DiagnosticsSnapshot } from "./bindings/DiagnosticsSnapshot";
import type { DictionaryEntry } from "./bindings/DictionaryEntry";
import type { DictionaryPreview } from "./bindings/DictionaryPreview";
import type { EngineStatus } from "./bindings/EngineStatus";
import type { HotkeyStatus } from "./bindings/HotkeyStatus";
import type { InputDeviceInfo } from "./bindings/InputDeviceInfo";
import type { ModelAvailability } from "./bindings/ModelAvailability";
import type { ModelSetupStatus } from "./bindings/ModelSetupStatus";
import type { OllamaStatus } from "./bindings/OllamaStatus";
import type { SavedKeys } from "./bindings/SavedKeys";
import type { Settings } from "./bindings/Settings";
import type { SettingsResponse } from "./bindings/SettingsResponse";
import type { UpdateStatus } from "./bindings/UpdateStatus";
import type { WorkerProbe } from "./bindings/WorkerProbe";

// The app itself.
export const updateStatus = () => invoke<UpdateStatus>("update_status");
export const openManual = () => invoke<void>("open_manual");
export const openDownloadPage = () => invoke<void>("open_download_page");
export const developmentBuild = () => invoke<boolean>("development_build");
export const autostartStatus = () => invoke<AutostartStatus>("autostart_status");

// Settings. A save is refused when the file changed since `settings` was read.
export const getSettings = () => invoke<SettingsResponse>("get_settings").then((response) => response.settings);
export const saveSettings = (settings: Settings) =>
  invoke<Settings>("save_settings", { settings, expectedRevision: settings.revision });
export const answerMemoryPrompt = (switchToRules: boolean) => invoke<void>("answer_memory_prompt", { switchToRules });

// Shortcuts and microphones.
export const hotkeyStatus = () => invoke<HotkeyStatus>("hotkey_status");
/** While active, a registered shortcut is reported instead of acted on ("shortcut_captured"). */
export const captureShortcut = (active: boolean) => invoke<void>("capture_shortcut", { active });
export const listInputDevices = () => invoke<InputDeviceInfo[]>("list_input_devices");
export const inputProbeEnabled = () => invoke<boolean>("input_probe_enabled");
export const captureProbeEnabled = () => invoke<boolean>("capture_probe_enabled");

// The recognizer, its models and the GPU runtime.
export const engineStatus = () => invoke<EngineStatus>("engine_status");
export const retryEngine = () => invoke<void>("retry_engine");
export const probeWorker = () => invoke<WorkerProbe>("probe_worker");
export const nvidiaGpuPresent = () => invoke<boolean>("nvidia_gpu_present");
export const cudaStatus = () => invoke<CudaStatus>("cuda_status");
export const installCuda = () => invoke<void>("install_cuda");
export const cancelCudaInstall = () => invoke<void>("cancel_cuda_install");
export const modelInventory = () => invoke<ModelAvailability[]>("model_inventory");
export const modelSetupStatus = () => invoke<ModelSetupStatus>("model_setup_status");
/** `source`: a folder that already holds the same files, or null to download them. */
export const installModel = (preset: string, source: string | null) => invoke<void>("install_model", { preset, source });
export const cancelModelInstall = () => invoke<void>("cancel_model_install");

// The AI on this PC (Ollama).
export const polishModels = (endpoint: string) => invoke<string[]>("polish_models", { endpoint });
export const ollamaStatus = (endpoint: string) => invoke<OllamaStatus>("ollama_status", { endpoint });
export const startOllama = () => invoke<void>("ollama_start");
export const installOllama = () => invoke<void>("ollama_install_start");
export const cancelOllamaInstall = () => invoke<void>("ollama_install_cancel");
export const pullOllamaModel = (model: string) => invoke<void>("ollama_pull_start", { model });
export const cancelOllamaPull = () => invoke<void>("ollama_pull_cancel");

// The outside services. Keys go straight to the Windows Credential Manager and are never
// shown again.
export type CloudProvider = keyof SavedKeys;
export const apiKeyStatus = () => invoke<SavedKeys>("api_key_status");
export const saveApiKey = (provider: CloudProvider, key: string) => invoke<void>("save_api_key", { provider, key });
export const deleteApiKey = (provider: CloudProvider) => invoke<void>("delete_api_key", { provider });
/** The models the key can use; this checks the key and the connection too. */
export const cloudModels = (provider: CloudProvider) => invoke<string[]>("cloud_models", { provider });

// The dictionary and the field glossary.
export const previewDictionary = (text: string, entries: DictionaryEntry[]) =>
  invoke<DictionaryPreview>("preview_dictionary", { text, entries });
export const glossaryWithDefaults = (current: string) => invoke<string>("glossary_with_defaults", { current });
export const dictionaryCandidates = () => invoke<Candidate[]>("dictionary_candidates");
export const removeDictionaryCandidate = ({ term, alias }: Candidate, dismissed: boolean) =>
  invoke<void>("remove_dictionary_candidate", { term, alias, dismissed });
export const screenWordCandidates = () => invoke<string[]>("screen_word_candidates");
export const removeScreenWordCandidate = (word: string, dismissed: boolean) =>
  invoke<void>("remove_screen_word_candidate", { word, dismissed });

// Diagnostics.
export const diagnosticsSnapshot = () => invoke<DiagnosticsSnapshot>("diagnostics_snapshot");
export const memoryTopApps = () => invoke<AppMemory[]>("memory_top_apps");
