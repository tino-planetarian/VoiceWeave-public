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
 *
 * `id` names the title text alone, so a section labelled by it is not called "… 詳しく",
 * and each button is named after its title ("話し手の分野 詳しく"), not only "詳しく"
 * (review 2026-12-14, A4-06/C4-13).
 */
type HeadTag = "div" | "p" | "h2" | "h3" | "legend";

export function Help({ title, as: Tag = "div", id, className, children }: {
  title?: ReactNode; as?: HeadTag; id?: string; className?: string; children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const ownTitleId = useId();
  const buttonId = useId();
  const titleId = id ?? ownTitleId;
  const toggle = <button type="button" id={buttonId} className="help-toggle" aria-expanded={open} aria-controls={bodyId}
    aria-labelledby={title === undefined ? undefined : `${titleId} ${buttonId}`}
    onClick={() => setOpen(!open)}>{open ? "閉じる ▴" : "詳しく ▾"}</button>;
  const body = <div id={bodyId} className="detail help-body" hidden={!open}>{children}</div>;
  if (title === undefined) return <div className="help">{toggle}{body}</div>;
  return <>
    <Tag className={className ? `help-head ${className}` : "help-head"}><span id={titleId} className="help-title">{title}</span>{toggle}</Tag>
    {body}
  </>;
}
