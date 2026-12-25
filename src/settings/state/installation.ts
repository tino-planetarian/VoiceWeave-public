// A download the app makes and checks: a recognition model, or the GPU runtime.
import type { InstallEvent } from "../../shared/bindings/InstallEvent";

/** How the last one ended; null: none since the window opened. */
export type InstallOutcome = "installed" | "cancelled" | "failed" | null;

export type Installation = {
  running: boolean;
  /** Null until the first report, and once it ended. */
  progress: InstallEvent | null;
  outcome: InstallOutcome;
};

export const notInstalling: Installation = { running: false, progress: null, outcome: null };

/** The outcome a report brings; null: still running. */
export function outcomeOf({ phase }: InstallEvent): InstallOutcome {
  return phase === "installed" || phase === "cancelled" || phase === "failed" ? phase : null;
}

/** After a report. An end shows its outcome at once; `running` ends once what was installed
 *  has been read again (`useInstallation`). */
export function afterReport(current: Installation, report: InstallEvent): Installation {
  const outcome = outcomeOf(report);
  return outcome === null
    ? { ...current, running: true, progress: report }
    : { ...current, progress: null, outcome };
}

/** The app took the request. An end reported before its answer (no installer to run) stays
 *  the end (review 2026-12-25, A6-01/C6-02). */
export function afterStart(current: Installation): Installation {
  return current.outcome === null ? { ...current, running: true } : current;
}

export function progressPercent(progress: InstallEvent | null): number | null {
  if (!progress || progress.total <= 0) return null;
  return Math.min(100, Math.floor((progress.completed * 100) / progress.total));
}
