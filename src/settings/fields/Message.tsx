import type { ReactNode } from "react";

/** Something to know about the page or the app: a mark, the words and, below them, what to do. */
export function Message({ tone = "info", role, children, actions }: {
  tone?: "info" | "warning" | "error"; role?: "status" | "alert"; children: ReactNode; actions?: ReactNode;
}) {
  return <div className={`message ${tone}`} role={role}>
    <div className="message-text">{children}</div>
    {actions && <div className="actions">{actions}</div>}
  </div>;
}
