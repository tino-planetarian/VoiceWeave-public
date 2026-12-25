import { useCallback, useEffect, useState } from "react";
import { useAppEvent } from "../../shared/events";

const SHOWN_MS = 10_000;

/** A text that goes away by itself after ten seconds. */
export function usePassingText() {
  const [text, setText] = useState("");
  useEffect(() => {
    if (!text) return;
    const timer = window.setTimeout(() => setText(""), SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [text]);
  return [text, setText] as const;
}

/** The message at the top of the page, and the last one, kept for the diagnostics tab. */
export function useNotice() {
  const [notice, setNotice] = usePassingText();
  const [lastNotice, setLastNotice] = useState("");
  const notify = useCallback((text: string) => {
    setNotice(text);
    setLastNotice(text);
  }, [setNotice]);
  useAppEvent("user_notice", notify);
  return { notice, lastNotice, notify };
}
