import { useState } from "react";

type ModelList = { state: "idle" } | { state: "checking" } | { state: "ok"; models: string[] } | { state: "error"; message: string };

export type ModelLookup = ReturnType<typeof useModelList>;

/** The models a service has, looked up on request; this shows whether it can be reached. */
export function useModelList(look: () => Promise<string[]>) {
  const [list, setList] = useState<ModelList>({ state: "idle" });
  const check = () => {
    setList({ state: "checking" });
    look()
      .then((models) => setList({ state: "ok", models }))
      .catch((error) => setList({ state: "error", message: String(error) }));
  };
  return { list, check };
}
