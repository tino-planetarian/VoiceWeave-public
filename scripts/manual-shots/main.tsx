// Screenshot harness for the user manual: renders the real settings screen in a browser
// with sample (default) settings instead of the Tauri backend. Never part of the app.
import React from "react";
import ReactDOM from "react-dom/client";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { EngineStatus } from "../../src/shared/bindings/EngineStatus";
import type { Settings } from "../../src/shared/bindings/Settings";

const params = new URLSearchParams(location.search);
const scene = params.get("scene") ?? "ready";
const overlay = params.get("overlay");
mockWindows(overlay ? "recording-overlay" : "main");

const fresh = scene === "fresh";
const inCloud = params.get("mode") === "cloud";
const keys = params.get("keys") === "1";
// Made-up numbers for the diagnostics tab.
const at = (minutes: number) => 1766900000 - minutes * 60;
const timings = {
  capture_start_ms: 62, audio_duration_ms: 18400, stop_queue_ms: 3, stream_stop_ms: 21, conversion_ms: 9, worker_roundtrip_ms: 512,
  worker_total_ms: 498, worker_frontend_ms: 41, worker_decode_ms: 433, retry_ms: null, processing_ms: 14, delivery_ms: 88,
  stop_to_complete_ms: 742, polish_ms: null, punctuation_ms: null, handoff_ms: 6,
};
const measured = {
  revision: 5,
  latest: {
    attempt: 12, model: "standard", outcome: "sent_unverified", timings, startup_xruns: 0, capture_callbacks: 1840, input_frames: 883200,
    recognition_path: "short", fallback_reason: null, device: "cuda", gpu: { used_mb: 2150, total_mb: 6144, ollama: false, other_programs: 1 },
    loudness: { peak_db: -8, voiced_ms: 15200, audio_ms: 18400 }, fillers_removed: 2, paragraph_breaks: 1, stream_parts: 3, stream_rescued: 0,
    memory_start: { load_percent: 48, available_mb: 21000, commit_percent: 55, commit_free_mb: 26000 }, callback_wait_ms: 12,
  },
  last_error: null, last_empty: null,
  recent_errors: [{ at: at(900), earlier_run: true, report: { attempt: 4, stage: "capture_stop", code: "audio_too_short", backend_kind: null, fault_position: null,
    memory: { load_percent: 52, available_mb: 19000, commit_percent: 57, commit_free_mb: 24000 }, gpu: null, cloud_fallback: null, cloud_attempts: null, peak: null, memory_hold: null } }],
  recent_slow: [{ at: at(300), earlier_run: true, attempt: 7, model: "standard", stop_to_complete_ms: 2310, audio_ms: 24100, worker_ms: 610, path: "short", polish_ms: 1540 }],
  gaps: { since: at(20000), bands: [{ recordings: 210, start_gaps: 4, mid_gaps: 1, start_failures: 0, other_faults: 0 }, { recordings: 18, start_gaps: 1, mid_gaps: 0, start_failures: 0, other_faults: 0 }, { recordings: 3, start_gaps: 0, mid_gaps: 1, start_failures: 0, other_faults: 0 }], faults_since: at(20000) },
  microphones: { since: at(4000), microphones: [
    { microphone: { kind: "usb", key: 1 }, number: 1, last_at: at(300), gaps: { recordings: 64, start_gaps: 1, mid_gaps: 1, start_failures: 0, other_faults: 0 } },
    { microphone: { kind: "usb", key: 2 }, number: 2, last_at: at(2000), gaps: { recordings: 22, start_gaps: 9, mid_gaps: 0, start_failures: 0, other_faults: 0 } }] },
  replies: { since: at(4000), checks: { checked: 6, removed: 1 } }, echo: { since: at(4000), recordings: 80, checks: { checked: 2, replaced: 1 } },
  summary: { attempts: 12, delivered: 11, failed: 0, empty: 1, fast_path: 11, fallback: 1, full_path: 0, fallback_reasons: [{ reason: "low_confidence", count: 1 }],
    stop_to_complete: { count: 11, median_ms: 760, p90_ms: 1480, max_ms: 2310 }, cloud: [] },
  history_problem: null,
};
const settings: Settings = {
  schema_version: 1, revision: 1,
  shortcuts: { record: "F8", repaste: "Ctrl+Alt+V", english_enabled: false, english: "Shift+F8" },
  recognition: { preset: "standard", mode: inCloud ? "cloud" : "local", cloud_hints: false },
  input_device: { kind: "system_default" }, autostart: false,
  dictionary: {
    entries: [
      { id: "1", term: "Claude", aliases: ["クロード"], enabled: true, note: "", hint: true, near_aliases: [], near: [] },
      { id: "2", term: "VoiceWeave", aliases: ["ボイスウィーブ"], enabled: true, note: "", hint: true, near_aliases: [], near: [] },
    ],
    glossary: "VoiceWeave、Whisper、Groq、Ollama、ChatGPT\n議事録、見積書、請求書、稟議書、打ち合わせ\n",
  },
  remove_fillers: true, tidy_numbers: true, fix_restatements: true,
  polish: {
    enabled: scene === "polish", shortcut: "F9", model: "qwen2.5:7b", endpoint: "http://127.0.0.1:11434",
    append_original: true, provider: (params.get("provider") ?? "local") as Settings["polish"]["provider"],
    profile: "", fallback: true, compose_enabled: true, compose_shortcut: "Shift+F9", compose_clipboard: false,
  },
  punctuation: { mode: "rules", model: "gemma3:4b", auto_rules_when_low_memory: true },
  paragraphs: true, screen_context: false, watch_corrections: false, streaming: true, live_preview: false, check_updates: true,
};

const engine: EngineStatus = {
  enabled: true, phase: fresh ? "missing_model" : "ready", active_preset: fresh ? null : "standard",
  external_override: false, device: fresh ? null : "cuda",
};

const replies: Record<string, unknown> = {
  "plugin:app|version": "0.3.35",
  probe_worker: { version: "0.3.35" },
  get_settings: { settings, recovered: false },
  hotkey_status: { record: true, repaste: true, polish: scene === "polish", compose: scene === "polish", english: false },
  development_build: false, input_probe_enabled: false, capture_probe_enabled: true,
  engine_status: engine,
  cuda_status: { installed: !fresh, installing: false, supported: true },
  model_inventory: [
    { preset: "standard", files_present: !fresh, location: fresh ? null : "managed" },
    { preset: "accurate", files_present: false, location: null },
    { preset: "parakeet-ja", files_present: false, location: null },
  ],
  update_status: { current: "0.3.35", newer: params.get("newer") },
  autostart_status: { supported: true, registered: false },
  list_input_devices: [{ id: "mic", name: "マイク (USB Audio Device)", is_default: true }],
  model_setup_status: { installing: false },
  diagnostics_snapshot: params.get("data") === "1" ? measured : { revision: 0, latest: null, last_error: null },
  nvidia_gpu_present: params.get("gpu") !== "none",
  api_key_status: { openai: keys, anthropic: false, groq: keys },
  ollama_status: { state: "ready", models: ["qwen2.5:7b", "gemma3:4b"] },
  polish_models: ["qwen2.5:7b", "gemma3:4b"],
  dictionary_candidates: params.get("offer") ? [{ term: "Ollama", alias: "オラマ", near: [] }, { term: "衝", alias: "賞", near: ["土星"] }] : [], screen_word_candidates: [],
  preview_dictionary: { text: "", replacements: 0, hints: [] },
};
mockIPC((cmd, payload) => {
  if (cmd === "save_settings") return (payload as { settings: unknown }).settings;
  return replies[cmd] ?? null;
}, { shouldMockEvents: true });

if (overlay) {
  document.documentElement.classList.add("overlay-page");
  const style = document.createElement("style");
  style.textContent = "*,*::before,*::after{box-sizing:border-box} html.overlay-page{background:#e8ecf2 !important} .overlay-page #root{position:fixed;left:20px;top:20px;width:188px !important;height:54px !important}";
  document.head.appendChild(style);
}
const Root = overlay
  ? (await import("../../src/overlay/RecordingOverlay")).RecordingOverlay
  : (await import("../../src/settings/SettingsWindow")).SettingsWindow;
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<React.StrictMode><Root /></React.StrictMode>);
if (overlay) {
  setTimeout(() => {
    void emit("overlay_mode", "local");
    void emit("overlay_phase", overlay);
    if (overlay === "notice") void emit("overlay_notice", "入力先が変わったため、コピーだけしました");
    const tick = () => { void emit("audio_level", 0.5 + Math.random() * 0.4); };
    setInterval(tick, 120);
  }, 300);
}
const tab = params.get("tab");
if (tab) setTimeout(() => (document.getElementById(`tab-${tab}`) as HTMLButtonElement | null)?.click(), 800);
