import { useState } from "react";
import { useAppEvent } from "../../shared/events";
import { afterReport, afterStart, notInstalling, outcomeOf, type Installation } from "./installation";

/**
 * Follows one of the app's downloads. `onOpen` answers whether one is running already;
 * `onEnd` reads the new state of what was installed, and the download counts as running
 * until it has, or could not.
 */
export function useInstallation(event: "model_install" | "cuda_install", { onOpen, onEnd }: {
  onOpen: () => Promise<boolean>;
  onEnd: () => Promise<unknown>;
}) {
  const [installation, setInstallation] = useState<Installation>(notInstalling);
  const change = (part: Partial<Installation>) => setInstallation((current) => ({ ...current, ...part }));
  useAppEvent(event, (report) => {
    setInstallation((current) => afterReport(current, report));
    if (outcomeOf(report) !== null) {
      void onEnd().catch(() => undefined).finally(() => change({ running: false }));
    }
  }, () => {
    void onOpen().then((running) => { if (running) change({ running }); }).catch(() => undefined);
  });
  /** Starts one; rejects when the app refuses. */
  const start = async (command: () => Promise<void>) => {
    change({ outcome: null });
    await command();
    setInstallation(afterStart);
  };
  return { installation, start };
}
