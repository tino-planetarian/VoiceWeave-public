import { useEffect, useState } from "react";
import type { InputDeviceInfo } from "../../shared/bindings/InputDeviceInfo";
import { listInputDevices } from "../../shared/commands";

/** The microphones of this PC; null while they are being looked up. */
export function useMicrophones() {
  const [list, setList] = useState<InputDeviceInfo[] | null>(null);
  const refresh = () => {
    setList(null);
    void listInputDevices().then(setList, () => setList([]));
  };
  useEffect(refresh, []);
  return { list, refresh };
}
