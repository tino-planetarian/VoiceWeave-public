import type { ReactNode } from "react";
import { Help } from "./Help";

/** A setting that is on or off. Its explanation, if any, is folded behind 「詳しく」. */
export function Toggle({ label, checked, disabled, onChange, children }: {
  label: ReactNode; checked: boolean; disabled: boolean; onChange: (on: boolean) => void; children?: ReactNode;
}) {
  const box = <label>
    <input type="checkbox" checked={checked} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
    {label}
  </label>;
  return children === undefined ? box : <Help title={box}>{children}</Help>;
}
