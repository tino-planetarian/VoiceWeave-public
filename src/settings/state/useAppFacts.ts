import { getVersion } from "@tauri-apps/api/app";
import { captureProbeEnabled, developmentBuild, inputProbeEnabled } from "../../shared/commands";
import { useAnswer } from "./useAnswer";

export type AppFacts = ReturnType<typeof useAppFacts>;

/** What does not change while the app runs. */
export function useAppFacts() {
  const [version] = useAnswer(getVersion);
  const [development] = useAnswer(developmentBuild);
  const [probe] = useAnswer(inputProbeEnabled);
  const [capture] = useAnswer(captureProbeEnabled);
  return {
    version,
    development: development ?? false,
    /** A development run whose F8 enters a fixed text. */
    probeEnabled: probe ?? false,
    /** Voice input is on (off only in some development runs). */
    captureEnabled: capture ?? false,
  };
}
