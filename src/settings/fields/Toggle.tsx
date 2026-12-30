import type { ReactNode } from "react";
import { Help } from "./Help";

/**
 * A setting that is on or off, as one row. A checkbox and not a switch: a switch acts at
 * once, these act when saved (Fluent 2, Material 3 and Windows agree on that).
 * Its explanation, if any, is folded behind 「詳しく」; `note` is always shown.
 */
export function Toggle({ label, checked, disabled, onChange, note, children }: {
  label: ReactNode; checked: boolean; disabled: boolean; onChange: (on: boolean) => void;
  note?: ReactNode; children?: ReactNode;
}) {
  const box = <label className="check">
    <input type="checkbox" checked={checked} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
    <span>{label}</span>
  </label>;
  return <div className="row toggle-row">
    {children === undefined ? box : <Help title={box}>{children}</Help>}
    {note && <p className="detail">{note}</p>}
  </div>;
}
