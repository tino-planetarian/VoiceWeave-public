import type { ReactNode } from "react";
import { Help } from "./Help";

/**
 * Settings that belong together: a small heading and one card of rows (Windows' guidelines
 * for app settings). `help` is folded behind the heading's 「詳しく」, `note` is always shown.
 */
export function Group({ id, title, help, note, tag, className, children }: {
  id: string; title: string; help?: ReactNode; note?: ReactNode; tag?: string; className?: string; children: ReactNode;
}) {
  return <section className={className ? `group ${className}` : "group"} aria-labelledby={id}>
    {help === undefined
      ? <h2 id={id}>{title}</h2>
      : <Help as="h2" id={id} title={title}>{help}</Help>}
    {(tag || note) && <p className="detail">{tag && <span className="tag">{tag}</span>}{note}</p>}
    <div className="card">{children}</div>
  </section>;
}
