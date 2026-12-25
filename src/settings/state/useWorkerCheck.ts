import { useEffect, useState } from "react";
import { probeWorker } from "../../shared/commands";

export type WorkerCheck = ReturnType<typeof useWorkerCheck>;

/** Whether the recognizer's program starts: checked when the window opens and on request. */
export function useWorkerCheck() {
  const [state, setState] = useState<{ busy: boolean; version: string | null; text: string }>(
    { busy: false, version: null, text: "確認中…" });
  const check = () => {
    setState((current) => ({ ...current, busy: true, text: "ワーカーを確認中…" }));
    void probeWorker().then(
      ({ version }) => setState({ busy: false, version, text: "起動確認済み" }),
      (error) => setState({ busy: false, version: null, text: String(error) }),
    );
  };
  useEffect(check, []);
  return { ...state, check };
}
