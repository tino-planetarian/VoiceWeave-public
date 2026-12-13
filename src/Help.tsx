import { useId, useState, type ReactNode } from "react";

/**
 * A supplementary explanation, folded until asked for (2026-12-13, the user: every
 * explanation shown at once made the settings hard to read). What the user must see
 * without asking stays outside it: states, warnings, what is sent outside this PC or
 * costs money, and that a draft must be read before sending. The text stays in the page
 * (hidden), so the UI tests still find it.
 *
 * With a title, the 「詳しく」 button sits at the right of the title instead of taking a
 * line of its own (the user, the same day), and the explanation opens below the title.
 * The title is drawn as the given element (a legend must stay the fieldset's first child).
 */
type HeadTag = "div" | "p" | "h2" | "h3" | "legend";

export function Help({ title, as: Tag = "div", id, className, children }: {
  title?: ReactNode; as?: HeadTag; id?: string; className?: string; children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const toggle = <button type="button" className="help-toggle" aria-expanded={open} aria-controls={bodyId}
    onClick={() => setOpen(!open)}>{open ? "閉じる ▴" : "詳しく ▾"}</button>;
  const body = <div id={bodyId} className="detail help-body" hidden={!open}>{children}</div>;
  if (title === undefined) return <div className="help">{toggle}{body}</div>;
  return <>
    <Tag id={id} className={className ? `help-head ${className}` : "help-head"}><span className="help-title">{title}</span>{toggle}</Tag>
    {body}
  </>;
}
