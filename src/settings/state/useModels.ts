import { useState } from "react";
import type { ModelAvailability } from "../../shared/bindings/ModelAvailability";
import { cancelModelInstall, installModel, modelInventory, modelSetupStatus } from "../../shared/commands";
import { useInstallation } from "./useInstallation";

export type Models = ReturnType<typeof useModels>;

/** The recognition models on this PC, and installing one. */
export function useModels(notify: (text: string) => void) {
  const [list, setList] = useState<ModelAvailability[]>([]);
  // The model being installed (null: not known, as after reopening this window).
  const [installing, setInstalling] = useState<string | null>(null);
  // On a failure the previous view stays; the next refresh or restart shows the real state.
  const refresh = () => modelInventory().then(setList).catch(() => undefined);
  const { installation, start } = useInstallation("model_install", {
    onOpen: async () => {
      void refresh();
      return (await modelSetupStatus()).installing;
    },
    onEnd: refresh,
  });
  return {
    list,
    installation,
    installing,
    installed: (preset: string) => list.some((model) => model.preset === preset && model.files_present),
    /** `source`: a folder that already holds the files; null: download them. */
    install: (preset: string, source: string | null = null) => {
      start(() => installModel(preset, source)).then(() => setInstalling(preset))
        .catch((error) => notify(`モデルの導入を開始できません: ${String(error)}`));
    },
    cancel: () => void cancelModelInstall(),
  };
}
