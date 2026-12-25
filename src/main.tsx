import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { MemoryPrompt } from "./memory-prompt/MemoryPrompt";
import { RecordingOverlay } from "./overlay/RecordingOverlay";
import { SettingsWindow } from "./settings/SettingsWindow";

// One page for every window of the app; the window's label (desktop/ in Rust) says which.
function page(label: string) {
  if (label === "recording-overlay") return <RecordingOverlay />;
  if (label === "memory-prompt") return <MemoryPrompt />;
  return <SettingsWindow />;
}

const { label } = getCurrentWindow();
if (label === "recording-overlay") document.documentElement.classList.add("overlay-page");
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<React.StrictMode>{page(label)}</React.StrictMode>);
