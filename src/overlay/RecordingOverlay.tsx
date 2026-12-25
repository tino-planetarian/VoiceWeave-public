import { useEffect, useState } from "react";
import { useAppEvent } from "../shared/events";
import "./RecordingOverlay.css";

const BAR_SHAPES = [0.58, 0.85, 1, 0.75, 0.52];
// The indicator's width (WIDTH, CLOUD_BADGE and ENGLISH_BADGE in desktop/overlay.rs): the window
// is wider while the live text is shown, and the indicator keeps its own size.
export function pillWidth(cloud: boolean, english: boolean): number {
  return 188 + (cloud ? 62 : 0) + (english ? 70 : 0);
}
type OverlayPhase = "recording" | "transcribing" | "polishing" | "notice" | "hidden";

export function RecordingOverlay() {
  const [level, setLevel] = useState(0);
  // Start blank: if a notice arrives before this page listens, never show a false "録音中".
  const [phase, setPhase] = useState<OverlayPhase>("hidden");
  const [message, setMessage] = useState("");
  // Text confirmed so far while speaking (only when that option is on).
  const [preview, setPreview] = useState("");
  // A guess of the part still being spoken (speed-first live text); it may still change.
  const [guess, setGuess] = useState("");
  // The recording goes to the cloud (cloud recognition mode): said the whole time.
  const [cloud, setCloud] = useState(false);
  // Recording started with the English shortcut: said the whole time too.
  const [english, setEnglish] = useState(false);
  // Seconds left before the automatic stop, shown only near the end (null: not yet).
  // Sent by the app from the clock that stops the recording (review 2026-12, N-14).
  const [remaining, setRemaining] = useState<number | null>(null);

  useEffect(() => {
    if (phase !== "recording") setRemaining(null);
  }, [phase]);

  useAppEvent("overlay_seconds_left", setRemaining);
  useAppEvent("overlay_mode", (mode) => {
    setCloud(mode.startsWith("cloud"));
    setEnglish(mode.endsWith("english"));
  });
  useAppEvent("overlay_notice", (text) => {
    setMessage(text);
    setPhase("notice");
  });
  useAppEvent("audio_level", (loudness) => setLevel(Math.min(1, Math.max(0, loudness))));
  useAppEvent("overlay_text", setPreview);
  useAppEvent("overlay_guess", setGuess);
  useAppEvent("overlay_phase", (next) => {
    // After the stop the guess is replaced by the final text, not kept on screen.
    setGuess("");
    // The recognized text goes with the recording: away when the next one starts.
    if (next === "recording" || next === "hidden") setPreview("");
    if (next === "hidden") setMessage("");
    setPhase(next);
  });

  const activity = Math.min(1, Math.sqrt(level) * 2.2);
  if (phase === "hidden") return <div className="overlay-stack" />;

  return (
    <div className="overlay-stack">
    {(preview || guess) && phase !== "notice" && <div className="overlay-preview"><span>{preview}<span className="overlay-guess">{guess}</span></span></div>}
    <div className={phase === "notice" ? "recording-pill notice-pill" : "recording-pill"} role="status"
      style={phase === "notice" ? undefined : { maxWidth: pillWidth(cloud, english) }}
      aria-label={phase === "recording" ? "録音中" : phase === "transcribing" ? "書き起こし中" : phase === "polishing" ? "整形中" : message}>
      {phase === "notice" ? (
        <span className="notice-label">{message}</span>
      ) : phase === "recording" ? (
        <>
          <span className="recording-dot" aria-hidden="true" />
          {remaining === null
            ? <span className="recording-label">録音中</span>
            : <span className="recording-label recording-countdown" title="300秒で自動的に止まります">残り{remaining}秒</span>}
          {cloud && <span className="cloud-badge">クラウド</span>}
          {english && <span className="cloud-badge">English</span>}
          <div className="recording-meter" aria-hidden="true">
            {BAR_SHAPES.map((shape, index) => (
              <span
                className="recording-bar"
                key={index}
                style={{ height: `${5 + Math.round(activity * shape * 23)}px` }}
              />
            ))}
          </div>
        </>
      ) : (
        <>
          <span className="transcribing-label">{phase === "polishing" ? "整形中" : "書き起こし中"}</span>
          {cloud && phase === "transcribing" && <span className="cloud-badge">クラウド</span>}
          {english && phase === "transcribing" && <span className="cloud-badge">English</span>}
          <div className="transcribing-dots" aria-hidden="true">
            {[0, 1, 2, 3].map((index) => <span className="transcribing-dot" key={index} />)}
          </div>
        </>
      )}
    </div>
    </div>
  );
}
