import { useState } from "react";
import type { CudaStatus } from "../../shared/bindings/CudaStatus";
import { cancelCudaInstall, cudaStatus, installCuda, nvidiaGpuPresent } from "../../shared/commands";
import { useAnswer } from "./useAnswer";
import { useInstallation } from "./useInstallation";

export type Gpu = ReturnType<typeof useGpu>;

/** The GPU this PC has, and the runtime the recognizer needs to use it. */
export function useGpu(notify: (text: string) => void) {
  const [present] = useAnswer(nvidiaGpuPresent);
  const [runtime, setRuntime] = useState<CudaStatus | null>(null);
  const refresh = async () => {
    const status = await cudaStatus();
    setRuntime(status);
    return status.installing;
  };
  const { installation, start } = useInstallation("cuda_install", { onOpen: refresh, onEnd: refresh });
  return {
    /** This PC has no NVIDIA GPU (false while not known). */
    missing: present === false,
    runtime,
    installation,
    install: () => {
      start(installCuda).catch((error) => notify(`GPU高速化を開始できません: ${String(error)}`));
    },
    cancel: () => void cancelCudaInstall(),
  };
}
