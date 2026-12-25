import { useState } from "react";
import type { DiagnosticsSnapshot } from "../../shared/bindings/DiagnosticsSnapshot";
import { diagnosticsSnapshot } from "../../shared/commands";
import { useAppEvent } from "../../shared/events";

/** Whichever is the later one: the answer to a question can arrive after a newer report. */
export function newerDiagnostics(current: DiagnosticsSnapshot | null, incoming: DiagnosticsSnapshot): DiagnosticsSnapshot {
  return current && current.revision > incoming.revision ? current : incoming;
}

/** The app's diagnostics as they are now; null until the first answer. */
export function useDiagnostics() {
  const [snapshot, setSnapshot] = useState<DiagnosticsSnapshot | null>(null);
  const apply = (incoming: DiagnosticsSnapshot) => setSnapshot((current) => newerDiagnostics(current, incoming));
  useAppEvent("diagnostics", apply, () => void diagnosticsSnapshot().then(apply).catch(() => undefined));
  return snapshot;
}
