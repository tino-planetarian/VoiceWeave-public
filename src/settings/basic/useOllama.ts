// Ollama (the program that runs AI models on this PC): how it is, and starting it,
// installing it and downloading a model for it. The Rust side is src-tauri/src/ollama.
import { useEffect, useRef, useState } from "react";
import type { OllamaProgress } from "../../shared/bindings/OllamaProgress";
import type { OllamaStatus } from "../../shared/bindings/OllamaStatus";
import { installOllama, ollamaStatus, pullOllamaModel, startOllama } from "../../shared/commands";
import { useAppEvent } from "../../shared/events";

// A failed check is tried again on its own for a while (Ollama may only be starting).
const AUTO_RETRIES = 6;
const RETRY_MS = 5000;
// After "start": how long to keep waiting. A just-started Ollama is silent for about ten
// seconds, and much longer on a PC short of memory.
const START_LIMIT_MS = 120_000;
const START_PAUSE_MS = 2000;
// After the installer was started: how long to keep looking for Ollama.
const WAIT_FOR_INSTALL_MS = 15 * 60_000;

const progress = (phase: string): OllamaProgress => ({ phase, megabytes: null, percent: null, code: null });

export function useOllama(endpoint: string, model: string) {
  const [status, setStatus] = useState<OllamaStatus | null>(null);
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const [checkedAt, setCheckedAt] = useState<Date | null>(null);
  const [starting, setStarting] = useState(false);
  const [note, setNote] = useState("");
  const [install, setInstall] = useState<OllamaProgress | null>(null);
  const [pull, setPull] = useState<OllamaProgress | null>(null);
  const recheck = useRef<() => void>(() => {});
  const alive = useRef(true);
  const startingNow = useRef(false);
  // Only the newest check may change the screen: a slow old one must not overwrite it.
  const latest = useRef(0);

  useEffect(() => {
    alive.current = true;
    let timer: number | undefined;
    let retries = 0;
    const run = async () => {
      if (startingNow.current) return;
      const mine = ++latest.current;
      setChecking(true);
      try {
        const next = await ollamaStatus(endpoint);
        if (!alive.current || mine !== latest.current) return;
        setStatus(next);
        setError("");
        setCheckedAt(new Date());
        if (next.state !== "ready" && retries++ < AUTO_RETRIES) timer = window.setTimeout(() => void run(), RETRY_MS);
      } catch (reason) {
        if (!alive.current || mine !== latest.current) return;
        setStatus(null);
        setError(String(reason));
        setCheckedAt(new Date());
      } finally {
        if (alive.current && mine === latest.current) setChecking(false);
      }
    };
    recheck.current = () => { retries = 0; window.clearTimeout(timer); void run(); };
    void run();
    // Coming back from installing or starting Ollama: look again.
    const onFocus = () => recheck.current();
    window.addEventListener("focus", onFocus);
    return () => { alive.current = false; window.clearTimeout(timer); window.removeEventListener("focus", onFocus); };
  }, [endpoint]);

  useAppEvent("ollama_install", setInstall);
  useAppEvent("ollama_pull", (report) => {
    setPull(report);
    if (report.phase === "done") recheck.current();
  });

  // After the installer was started the user goes through its window, which takes minutes:
  // keep looking until Ollama answers (or a quarter of an hour has passed).
  const launched = install?.phase === "launched";
  const answering = status?.state === "ready";
  useEffect(() => {
    if (!launched || answering) return;
    const until = Date.now() + WAIT_FOR_INSTALL_MS;
    const timer = window.setInterval(() => {
      if (Date.now() > until) window.clearInterval(timer); else recheck.current();
    }, RETRY_MS);
    return () => window.clearInterval(timer);
  }, [launched, answering]);

  async function startInstall() {
    setInstall(progress("downloading"));
    try {
      await installOllama();
    } catch (reason) {
      setInstall(progress("failed"));
      setNote(String(reason));
    }
  }

  async function startPull() {
    setPull(progress("pulling"));
    try {
      await pullOllamaModel(model);
    } catch (reason) {
      setPull(progress("failed"));
      setNote(String(reason));
    }
  }

  async function start() {
    if (startingNow.current) return;
    startingNow.current = true;
    latest.current++; // a check begun before this must not change the screen now
    setStarting(true);
    setChecking(false);
    setNote("Ollamaを起動しています。10〜30秒ほどかかります（PCのメモリが足りないときは、もっとかかります）。");
    const began = Date.now();
    let last: OllamaStatus | null = null;
    try {
      try {
        await startOllama();
      } catch (reason) {
        setNote(String(reason));
        return;
      }
      while (alive.current && Date.now() - began < START_LIMIT_MS) {
        await new Promise((resolve) => window.setTimeout(resolve, START_PAUSE_MS));
        if (!alive.current) return;
        try {
          last = await ollamaStatus(endpoint);
        } catch { continue; }
        if (last.state === "ready") { setStatus(last); setError(""); setCheckedAt(new Date()); setNote(""); return; }
        const seconds = Math.round((Date.now() - began) / 1000);
        setNote(last.state === "busy"
          ? `Ollamaは起動しました。準備ができるのを待っています（${seconds}秒）。`
          : `Ollamaの起動を待っています（${seconds}秒）。`);
      }
      if (!alive.current) return;
      if (last) { setStatus(last); setCheckedAt(new Date()); }
      setNote(last?.state === "busy"
        ? "Ollamaは起動しましたが、2分待っても応答がありません。PCのメモリが足りない可能性があります（診断タブのメモリを確認してください）。"
        : "Ollamaを起動しようとしましたが、2分待っても応答がありません。タスクトレイにOllamaのアイコンがあるか確認し、なければOllamaを手動で起動してください。");
    } finally {
      startingNow.current = false;
      if (alive.current) setStarting(false);
    }
  }

  return {
    status, error, checking, checkedAt, starting, note, install, pull, launched,
    recheck: () => recheck.current(),
    start, startInstall, startPull,
  };
}
