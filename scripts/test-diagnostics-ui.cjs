// Render the actual component with synthetic metadata. No browser/Tauri or mic.
const assert = require('node:assert/strict');
const { test } = require('node:test');
const { load, render: html } = require('./ui.cjs');
const { DiagnosticsPanel } = load('settings/diagnostics/DiagnosticsPanel.tsx');
const { diagnosticsText } = load('settings/diagnostics/copyText.ts');
const { newerDiagnostics } = load('settings/diagnostics/useDiagnostics.ts');
const render = (snapshot) => html(DiagnosticsPanel, { snapshot });
const latest = {
  attempt: 2, model: 'standard', outcome: 'sent_unverified',
  timings: { stop_to_complete_ms: 9000, stream_stop_ms: 0, conversion_ms: null },
  startup_xruns: 0,
};

test('zero is a measurement, null is unknown, and sent input is unverified', () => {
  const html = render({ revision: 2, latest, last_error: null });
  assert.match(html, /9\.000 秒/);
  assert.match(html, /0\.000 秒/);
  assert.match(html, /未計測/);
  assert.match(html, /挿入は未確認/);
  assert.doesNotMatch(html, /挿入成功/);
});

test('prior error remains visible alongside a later success and has no speech field', () => {
  const html = render({ revision: 3, latest, last_error: {
    attempt: 1, stage: 'capture_start', code: 'audio_build', backend_kind: 'device_busy',
  } });
  assert.match(html, /試行 1/);
  assert.match(html, /試行 2/);
  assert.match(html, /audio_build \/ device_busy/);
  assert.doesNotMatch(html, /raw_text|dictionary|window_title/);
});

test('cold snapshot does not invent a completed attempt', () => {
  const html = render({ revision: 0, latest: null, last_error: null });
  assert.match(html, /まだ処理時間の記録はありません/);
  assert.doesNotMatch(html, /0\.000 秒/);
});

test('late initial snapshot cannot erase a more recent event', () => {
  const event = { revision: 3, latest, last_error: null };
  const initial = { revision: 1, latest: null, last_error: null };
  assert.equal(newerDiagnostics(event, initial), event);
  assert.equal(newerDiagnostics(null, initial), initial);
  assert.equal(newerDiagnostics(initial, event), event);
});

test('recognition path is shown with a plain label and is optional', () => {
  assert.match(render({ revision: 4, latest: { ...latest, recognition_path: 'short' }, last_error: null }), /高速処理（録音の長さだけを処理）/);
  assert.match(render({ revision: 5, latest: { ...latest, recognition_path: 'short_fallback' }, last_error: null }), /通常処理（30秒分）に切り替え/);
  assert.doesNotMatch(render({ revision: 6, latest, last_error: null }), /処理方式/);
  assert.match(render({ revision: 7, latest: { ...latest, recognition_path: 'short_fallback', fallback_reason: 'no_speech' }, last_error: null }), /理由: 音声がない可能性/);
});

test('a capture fault shows where in the recording it happened', () => {
  const failure = { attempt: 1, stage: 'capture_stream', code: 'audio_stream', backend_kind: 'xrun',
    fault_position: { callback: 12, audio_ms: 1250, xruns: 2 } };
  const html = render({ revision: 8, latest, last_error: failure });
  assert.match(html, /録音開始から 1\.25 秒（12 回目の音声受信の後）/);
  assert.match(html, /欠落通知: 2 回/);
  const before = render({ revision: 9, latest, last_error: { ...failure, fault_position: { callback: 0, audio_ms: 0, xruns: 2 } } });
  assert.match(before, /音声が届く前/);
});

test('the latest recording says when its audio stopped, and errors after the first are counted', () => {
  assert.match(render({ revision: 20, latest: { ...latest, audio_gap: true }, last_error: null }), /途中の音切れ/);
  assert.match(render({ revision: 21, latest: { ...latest, capture_fault: 'startup_gaps' }, last_error: null }), /開始直後に音声の欠落が続き/);
  assert.match(render({ revision: 22, latest: { ...latest, capture_fault: 'other' }, last_error: null }), /音切れ以外の理由/);
  assert.doesNotMatch(render({ revision: 23, latest, last_error: null }), /音切れ以外|途中の音切れ|開始直後に音声/);
  const failure = { attempt: 1, stage: 'capture_stream', code: 'audio_stream', backend_kind: 'device_not_available',
    fault_position: { callback: 12, audio_ms: 1250, xruns: 2, later_faults: 1 } };
  assert.match(render({ revision: 24, latest, last_error: failure }), /その後のエラー: 1 回/);
  const copied = diagnosticsText({ revision: 26, latest: { ...latest, audio_gap: true }, last_error: failure });
  assert.match(copied, /途中の音切れ/);
  assert.match(copied, /その後のエラー 1 回/);
  // A record written before the count existed shows nothing for it.
  const { later_faults: _, ...old } = failure.fault_position;
  assert.doesNotMatch(render({ revision: 25, latest, last_error: { ...failure, fault_position: old } }), /その後のエラー/);
});

test('Esc hand-back failures are shown and copied only once one happened', () => {
  const clean = { since: 1765000000, released: 12, not_posted: 0, timed_out: 0, unregister_failed: 0 };
  assert.doesNotMatch(render({ revision: 40, latest, last_error: null, escape: clean }), /Escを返せなかった/);
  assert.doesNotMatch(render({ revision: 41, latest, last_error: null }), /Escを返せなかった/);
  const missed = { ...clean, timed_out: 1, unregister_failed: 2 };
  assert.match(render({ revision: 42, latest, last_error: null, escape: missed }), /0\.2秒で返し終わらず 1 \/ Windowsが解除を拒否 2（返せた回数 12）/);
  assert.match(diagnosticsText({ revision: 43, latest, last_error: null, escape: missed }), /Escを返せなかった回数/);
});

test('text boxes followed after typing are shown and copied as counts only', () => {
  const corrections = { since: 1765000000, unreadable: 1, unchanged: 7, edited: 3, suggested: 2, slow: 0 };
  assert.doesNotMatch(render({ revision: 44, latest, last_error: null }), /入力後の直し/);
  const snapshot = { revision: 45, latest, last_error: null, corrections };
  for (const shown of [render(snapshot), diagnosticsText(snapshot)]) {
    assert.match(shown, /入力後の直しの確認（[^）]*）: 候補を出した 2 \/ 直したが候補なし 3 \/ 直しなし 7 \/ 欄を読めず 1/);
  }
});

test('local-AI punctuation requests are shown and copied as counts only', () => {
  const calls = { asked: 5, used: 3, changed: 1, late: 1, failed: 0 };
  const stats = { since: 1765000000, recordings: 2, calls };
  assert.doesNotMatch(render({ revision: 50, latest, last_error: null }), /AIによる句読点の集計/);
  const html = render({ revision: 51, latest: { ...latest, punctuation_calls: calls }, last_error: null, punctuation: stats });
  assert.match(html, /AIによる句読点の集計（[^）]*、2 回の録音）: 頼んだ部分 5 \/ 使えた 3 \/ 文字が変わり不採用 1 \/ 間に合わず 1 \/ その他の失敗 0/);
  assert.match(html, /AIによる句読点の内訳: 頼んだ部分 5/);
  const copied = diagnosticsText({ revision: 52, latest: { ...latest, punctuation_calls: calls }, last_error: null, punctuation: stats,
    recent_slow: [{ at: 1765000000, earlier_run: true, attempt: 3, model: "standard", stop_to_complete_ms: 4000, punctuation_calls: calls }] });
  assert.match(copied, /AIによる句読点の集計/);
  assert.match(copied, /AIによる句読点の内訳/);
  assert.match(copied, /AIの句読点: 頼んだ部分 5/);
});

test('words copied from the earlier text are shown and copied as counts only', () => {
  const echo_checks = { checked: 2, replaced: 1 };
  const echo = { since: 1765000000, recordings: 40, checks: echo_checks };
  assert.doesNotMatch(render({ revision: 55, latest, last_error: null }), /前の文と同じ言葉/);
  const html = render({ revision: 56, latest: { ...latest, echo_checks }, last_error: null, echo });
  assert.match(html, /前の文と同じ言葉が出た区間: 2 区間を認識し直し、1 区間を差し替え/);
  assert.match(html, /区間の集計（[^）]*、40 回の録音）: 2 区間を認識し直し/);
  const copied = diagnosticsText({ revision: 57, latest: { ...latest, echo_checks }, last_error: null, echo,
    recent_slow: [{ at: 1765000000, earlier_run: true, attempt: 3, model: "standard", stop_to_complete_ms: 4000, echo_checks }] });
  assert.match(copied, /区間の集計/);
  assert.match(copied, /前の文と同じ言葉が出た区間: 2 区間/);
  assert.match(copied, /前の文と同じ言葉: 2 区間/);
});

test('replies checked at the end are shown and copied as counts only', () => {
  const reply_checks = { checked: 3, removed: 2 };
  const replies = { since: 1765000000, checks: reply_checks };
  assert.doesNotMatch(render({ revision: 58, latest, last_error: null }), /返事/);
  const snapshot = { revision: 59, latest: { ...latest, reply_checks }, last_error: null, replies,
    recent_slow: [{ at: 1765000000, earlier_run: true, attempt: 3, model: "standard", stop_to_complete_ms: 4000, reply_checks }] };
  for (const shown of [render(snapshot), diagnosticsText(snapshot)]) {
    assert.match(shown, /文末の返事・決まり文句: 3 回調べ、2 回消した/);
    assert.match(shown, /文末の返事・決まり文句の集計（[^）]*）: 3 回調べ/);
  }
  assert.match(diagnosticsText(snapshot), /文末の返事・決まり文句: 3 回調べ/);
});

test('the two local-AI punctuation steps show their time and the model loading', () => {
  const one = { asked: 1, used: 1, changed: 0, late: 0, failed: 0 };
  const steps = { fill: { ms: 4100, load_ms: 2300, calls: one, commas: 3, stops: 1 }, judge: { ms: 400, load_ms: 20, calls: one, commas: -2, stops: 2 } };
  const html = render({ revision: 60, latest: { ...latest, punctuation_steps: steps }, last_error: null });
  assert.match(html, /AIによる句読点の段階: 句読点のない部分を補う 4\.1秒（頼んだ部分 1 \/ 使えた 1、うちAIの読み込み 2\.3秒 · 「、」\+3 「。」\+1） · 文の終わりの判断 0\.4秒（頼んだ部分 1 \/ 使えた 1 · 「、」-2 「。」\+2）/);
  const copied = diagnosticsText({ revision: 61, latest: { ...latest, punctuation_steps: steps }, last_error: null,
    recent_slow: [{ at: 1765000000, earlier_run: true, attempt: 3, model: "standard", stop_to_complete_ms: 5000, local_ai: true, local_model_kind: "qwen25_7b", punctuation_steps: { fill: null, judge: steps.judge } }] });
  assert.match(copied, /AIによる句読点の段階: 句読点のない部分を補う 4\.1秒/);
  assert.match(copied, /文の終わりの判断 0\.4秒（頼んだ部分 1 \/ 使えた 1 · 「、」-2 「。」\+2）/);
  assert.match(copied, /PC内のAIを使う設定（qwen2\.5:7b）/);
  assert.doesNotMatch(render({ revision: 62, latest, last_error: null }), /AIによる句読点の段階/);
});

test('a judging not sent for lack of time is shown as not sent, not as a request', () => {
  const fill = { ms: 2200, load_ms: null, calls: { asked: 4, used: 4, changed: 0, late: 0, failed: 0, skipped: 0 }, commas: 2, stops: 0 };
  const judge = { ms: 0, load_ms: null, calls: { asked: 0, used: 0, changed: 0, late: 0, failed: 0, skipped: 1 }, commas: 0, stops: 0 };
  const html = render({ revision: 63, latest: { ...latest, punctuation_steps: { fill, judge } }, last_error: null });
  assert.match(html, /文の終わりの判断（時間が足りず送らず）/);
  const calls = { asked: 4, used: 4, changed: 0, late: 0, failed: 0, skipped: 1 };
  assert.match(render({ revision: 64, latest: { ...latest, punctuation_calls: calls }, last_error: null }), /その他の失敗 0 \/ 時間が足りず送らず 1/);
});

test('summary shows counts, fallback reasons and duration statistics only', () => {
  const summary = { attempts: 12, delivered: 11, failed: 1, fast_path: 10, fallback: 1, full_path: 0,
    fallback_reasons: [{ reason: 'no_speech', count: 1 }],
    stop_to_complete: { count: 11, median_ms: 812, p90_ms: 950, max_ms: 2320 } };
  const html = render({ revision: 10, latest, last_error: null, summary });
  assert.match(html, /試行 12 回（入力・コピー 11 回 · 失敗 1 回）/);
  assert.match(html, /高速処理 10 回 · 通常処理に切り替え 1 回/);
  assert.match(html, /理由: 音声がない可能性 1回/);
  assert.match(html, /中央値 0\.812 秒/);
  assert.doesNotMatch(render({ revision: 11, latest: null, last_error: null,
    summary: { ...summary, attempts: 0 } }), /起動してからの集計/);
});

test('removed hesitations are shown as a count only when the option was on', () => {
  assert.match(render({ revision: 12, latest: { ...latest, fillers_removed: 3 }, last_error: null }), /言いよどみの除去: 3 件/);
  assert.match(render({ revision: 13, latest: { ...latest, fillers_removed: 0 }, last_error: null }), /言いよどみの除去: 0 件/);
  assert.doesNotMatch(render({ revision: 14, latest, last_error: null }), /言いよどみ/);
});

test('memory is called short by the amount left, not the percentage', () => {
  // 40 GB PC, 2026-12-15: high commit percentage but 8 GB left, 14 GB free.
  const roomy = render({ revision: 40, latest: { ...latest, memory_start: { load_percent: 63, available_mb: 14700, commit_percent: 84, commit_free_mb: 8100 } }, last_error: null });
  assert.match(roomy, /空き 14\.4 GB · 仮想メモリ 84%（残り 7\.9 GB）/);
  assert.doesNotMatch(roomy, /メモリ不足/);
  const short = render({ revision: 41, latest: { ...latest, memory_end: { load_percent: 70, available_mb: 6000, commit_percent: 96, commit_free_mb: 1000 } }, last_error: null });
  assert.match(short, /処理完了時のメモリ: .*（メモリ不足/);
  // Records from before the committed memory left was kept go by the free memory.
  const old = render({ revision: 42, latest: { ...latest, memory_start: { load_percent: 95, available_mb: 900, commit_percent: 97 } }, last_error: null });
  assert.match(old, /仮想メモリ 97%（メモリ不足/);
});

test('the loudest moment is shown with the latest recording, the last error and the kept records', () => {
  // 2026-12-18: a recording reached 0 dB and was refused; where and how often is kept.
  const click = { peak_at_ms: 31250, peak_db: 0, near_full: 1, near_full_bursts: 1, xruns: 1, near_gap: true };
  const failure = { attempt: 87, stage: 'recognize', code: 'worker_invalid_audio', backend_kind: null, fault_position: null, memory: null, gpu: null, peak: click };
  const snapshot = { revision: 70, latest: { ...latest, peak: click }, last_error: failure,
    recent_errors: [{ at: 1764900000, earlier_run: false, report: failure }],
    recent_slow: [{ at: 1764900100, earlier_run: false, attempt: 88, model: 'standard', stop_to_complete_ms: 2500, memory: null, gpu: null, local_ai: false, peak: { ...click, near_full: 0, near_full_bursts: 0 } }] };
  const html = render(snapshot);
  assert.match(html, /いちばん大きい音は録音開始から 31\.25 秒（変換前 0 dB） · 上限近く（-1 dB以上）の音 1 個・1 か所 · 音切れ 1 回（いちばん大きい音のすぐ近く）/);
  const text = diagnosticsText(snapshot);
  assert.match(text, /試行 87: .*大きい音 31\.25 秒（上限近く 1 個・1 か所、音切れの近く）/);
  assert.match(text, /  いちばん大きい音は録音開始から 31\.25 秒/);
  // A slow recording without samples near full scale does not mention it.
  assert.doesNotMatch(text.split('\n').find((line) => line.includes('試行 88')), /大きい音/);
});

test('why low memory held the AI punctuation back is shown with the latest recording and the kept records', () => {
  // Review 2026-12-17, A5-03/C5-08: the amounts behind the decision, numbers only.
  const hold = { at_end: false, free_mb: 4608, needed_free_mb: 6000, model_mb: 3379, commit_free_mb: 9216, needed_commit_mb: 3072 };
  const failure = { attempt: 90, stage: 'recognize', code: 'worker_timeout', backend_kind: null, fault_position: null, memory: null, gpu: null, memory_hold: hold };
  const snapshot = { revision: 71, latest: { ...latest, memory_hold: hold }, last_error: failure,
    recent_errors: [{ at: 1764900000, earlier_run: false, report: failure }],
    recent_slow: [{ at: 1764900100, earlier_run: true, attempt: 91, model: 'standard', stop_to_complete_ms: 2500, memory: null, gpu: null, local_ai: false, memory_hold: { ...hold, at_end: true } }] };
  const html = render(snapshot);
  assert.match(html, /メモリ不足のため、句読点は規則で打ちました（録音の開始時に判断） · 空き 4\.5 GB（必要 5\.9 GB、うちAIのモデルを読み込む分 3\.3 GB） · 仮想メモリの残り 9\.0 GB（必要 3\.0 GB）/);
  const text = diagnosticsText(snapshot);
  assert.match(text, /試行 90: .*メモリ不足で規則の句読点（空き 4\.5 \/ 必要 5\.9 GB）/);
  assert.match(text, /試行 91: .*メモリ不足で規則の句読点/);
  assert.match(text, /メモリ不足のため、句読点は規則で打ちました（録音の開始時に判断）/);
  // Records without it say nothing about it.
  assert.doesNotMatch(diagnosticsText({ revision: 72, latest, last_error: null }), /規則の句読点|規則で打ちました/);
});

test('recent errors, slow recordings and gap counts are listed and copied, numbers only', () => {
  const snapshot = {
    revision: 3, latest: null, last_error: null, last_empty: null,
    recent_errors: [{ at: 1764900000, earlier_run: true, report: { attempt: 147, stage: 'capture_stop', code: 'audio_too_short', backend_kind: null, fault_position: { callback: 2, audio_ms: 20, xruns: 3 }, memory: { load_percent: 73, available_mb: 4100, commit_percent: 82 }, gpu: null } }],
    recent_slow: [{ at: 1764900100, earlier_run: false, attempt: 149, model: 'standard', stop_to_complete_ms: 5767, audio_ms: 7870, worker_ms: 1585, path: 'short_fallback', fallback_reason: 'token_limit', memory: { load_percent: 87, available_mb: 2000, commit_percent: 96 }, gpu: { used_mb: 5300, total_mb: 6144, ollama: true, other_programs: 0 }, local_ai: true, polish_ms: 2100 }],
    gaps: { since: 1764800000, bands: [{ recordings: 10, start_gaps: 2, mid_gaps: 0 }, { recordings: 0, start_gaps: 0, mid_gaps: 0 }, { recordings: 4, start_gaps: 1, mid_gaps: 1 }] },
  };
  const html = render(snapshot);
  assert.match(html, /最近のエラー/);
  assert.match(html, /前回までの起動/);
  assert.match(html, /audio_too_short/);
  assert.match(html, /5\.767 秒/);
  assert.match(html, /Ollama使用中/);
  assert.match(html, /90%以上: 録音 4 回 · 途中の音切れ 1 回/);
  assert.doesNotMatch(html, /80〜89%/);
  const text = diagnosticsText(snapshot);
  assert.match(text, /最近の遅かった回/);
  assert.match(text, /音切れの集計/);
  assert.match(text, /整形 2\.100 秒 · PC内のAIを使う設定/);
  // Counted before 0.3.19: no start-up failures or other faults are claimed.
  assert.doesNotMatch(text, /開始時の失敗/);
});

test('start-up failures and other microphone faults are counted apart from gaps', () => {
  const snapshot = {
    revision: 4, latest: null, last_error: null,
    gaps: { since: 1764800000, faults_since: 1765200000, bands: [{ recordings: 3, start_gaps: 1, mid_gaps: 0, start_failures: 1, other_faults: 2 }, { recordings: 0, start_gaps: 0, mid_gaps: 0 }, { recordings: 0, start_gaps: 0, mid_gaps: 0 }] },
  };
  const text = diagnosticsText(snapshot);
  assert.match(text, /途中の音切れ 0 回 · 開始直後の欠落 1 回 · 開始時の失敗 1 回 · ほかの録音障害 2 回/);
  assert.match(text, /開始時の失敗・ほかの録音障害は .+ から/);
});

test('gaps are counted for each microphone, by connection and number, never by name', () => {
  const gaps = { recordings: 20, start_gaps: 9, mid_gaps: 1, start_failures: 0, other_faults: 0 };
  const first = { kind: 'usb', key: 11 };
  const second = { kind: 'usb', key: 22 };
  const snapshot = {
    revision: 5, latest: { ...latest, microphone: second },
    last_error: { attempt: 3, stage: 'capture_stream', code: 'audio_stream', microphone: second },
    recent_errors: [{ at: 1764900000, earlier_run: true, report: { attempt: 3, stage: 'capture_stream', code: 'audio_stream', microphone: second } }],
    recent_slow: [{ at: 1764900100, earlier_run: true, attempt: 4, model: 'standard', stop_to_complete_ms: 2500, microphone: { kind: 'bluetooth', key: 33 } }],
    microphones: { since: 1764800000, microphones: [
      { microphone: first, number: 1, last_at: 1764900000, gaps: { ...gaps, start_gaps: 0, mid_gaps: 0 } },
      { microphone: second, number: 2, last_at: 1764900200, gaps }] },
  };
  for (const shown of [render(snapshot), diagnosticsText(snapshot)]) {
    assert.match(shown, /マイクごとの音切れの集計/);
    assert.match(shown, /USBのマイク1: 録音 20 回 · 途中の音切れ 0 回 · 開始直後の欠落 0 回 · 最後に使用/);
    assert.match(shown, /USBのマイク2: 録音 20 回 · 途中の音切れ 1 回 · 開始直後の欠落 9 回 · 最後に使用/);
    assert.match(shown, /試行 3: [^\n]*USBのマイク2/);
    // Forgotten since, or from another run's file: the connection alone.
    assert.match(shown, /試行 4: [^\n]*Bluetoothのマイク/);
  }
  assert.match(diagnosticsText(snapshot), /使ったマイク: USBのマイク2/);
  // A run before 0.3.35 says nothing about microphones.
  assert.doesNotMatch(diagnosticsText({ revision: 6, latest, last_error: null }), /マイクごと|使ったマイク/);
});

test('a history that could not be read or saved is said on screen and in the copy', () => {
  const snapshot = { revision: 30, latest: null, last_error: null, history_problem: 'not_saved' };
  assert.match(render(snapshot), /診断履歴を保存できませんでした/);
  assert.match(diagnosticsText(snapshot), /診断履歴を保存できませんでした/);
  assert.match(render({ ...snapshot, history_problem: 'unreadable' }), /broken-（数字）\.json/);
  assert.doesNotMatch(render({ ...snapshot, history_problem: null }), /診断履歴を/);
});

test('a local model name from the settings is shown on screen but never copied', () => {
  const named = { ...latest, local_model: 'my-private-model:7b' };
  assert.match(render({ revision: 20, latest: named, last_error: null }), /my-private-model/);
  const text = diagnosticsText({ revision: 21, latest: named, last_error: null });
  assert.match(text, /PC内のAI: 使う設定/);
  assert.doesNotMatch(text, /my-private-model/);
});

test('the copied text names external AI services but not the model names typed in settings', () => {
  const text = diagnosticsText({ revision: 4, latest: {
    ...latest, cloud_drafts: [{ service: 'openai', model: 'my-private-model-x', ms: 1200, ok: true }],
    local_model: 'my-local-model-y',
  }, last_error: null });
  assert.match(text, /外部AI/);
  assert.doesNotMatch(text, /my-private-model-x|my-local-model-y/);
});

test('cloud requests show where they stopped and whether this PC stood in, times only', () => {
  const cloudy = { ...latest, device: 'cuda', cloud_fallback: 'timeout', local_used: true, cloud_attempts: [
    { model: 'whisper-large-v3', send_ms: 3250, wait_ms: null, read_ms: null, status: null, stopped_in: 'send', error_code: null, abandoned: true },
  ] };
  const snapshot = { revision: 30, latest: cloudy, last_error: null };
  const pattern = /クラウドの通信 1: 接続・送信 3\.250 秒 · 返事待ち 未計測 · 受信 未計測（接続・送信で止まったまま）/;
  assert.match(render(snapshot), /このPCでも認識し、その結果を使用/);
  assert.match(render(snapshot), /クラウドで認識できず（/);
  // Taken first is not a failure (review 2026-12-14, C4-09).
  const early = { revision: 33, latest: { ...cloudy, cloud_fallback: 'late' }, last_error: null };
  assert.doesNotMatch(render(early), /クラウドで認識できず/);
  assert.match(render(early), /PCの結果を先に採用（クラウドの返事を待たず）/);
  assert.match(diagnosticsText(snapshot), pattern);
  const failed = { ...cloudy, cloud_attempts: [{ ...cloudy.cloud_attempts[0], abandoned: false, error_code: 12002 }] };
  assert.match(diagnosticsText({ revision: 31, latest: failed, last_error: null }), /接続・送信で失敗 · エラー 12002/);
});

test('a slow cloud recording keeps where its request stopped', () => {
  const snapshot = { revision: 32, latest, last_error: null, recent_slow: [{
    at: 1765000000, earlier_run: false, attempt: 5, model: 'turbo', stop_to_complete_ms: 11595, audio_ms: 6500,
    worker_ms: 11553, path: null, fallback_reason: null, memory: null, gpu: null,
    cloud_fallback: 'timeout', local_used: true,
    cloud_attempts: [{ model: 'whisper-large-v3', send_ms: 0, wait_ms: 3250, read_ms: null, status: null, stopped_in: 'wait', error_code: null, abandoned: true }],
  }] };
  const text = diagnosticsText(snapshot);
  assert.match(text, /試行 5: 11\.595 秒.*クラウドで認識できず（応答が遅い）.*その結果を使用.*返事待ちで止まったまま/);
});

test('a recording the cloud and this PC both failed keeps the cloud steps in the error list', () => {
  const report = { attempt: 7, stage: 'worker', code: 'timeout', backend_kind: null,
    cloud_fallback: 'unreachable',
    cloud_attempts: [{ model: 'whisper-large-v3', send_ms: 120, wait_ms: null, read_ms: null, status: null, stopped_in: 'send', error_code: 12029, abandoned: false }] };
  const text = diagnosticsText({ revision: 33, latest, last_error: report, recent_errors: [{ at: 1765000000, earlier_run: false, report }] });
  assert.match(text, /試行 7: .*クラウドで認識できず（接続できない） · クラウドの通信 1: .*接続・送信で失敗 · エラー 12029/);
});

test('the points inside a stalled send are listed in order', () => {
  const trace = { model: 'whisper-large-v3', send_ms: 2000, wait_ms: null, read_ms: null, status: null, stopped_in: 'send', error_code: null, abandoned: true,
    marks: { resolving_ms: 0, resolved_ms: 5, connecting_ms: 6, connected_ms: 30 } };
  const text = diagnosticsText({ revision: 34, latest: { ...latest, cloud_attempts: [trace] }, last_error: null });
  assert.match(text, /［送信の内訳: 名前解決開始 0\.000 秒 → 名前解決済み 0\.005 秒 → 接続開始 0\.006 秒 → 接続済み 0\.030 秒］/);
});

test('a stop that waited for recognition while speaking, and a held-up capture thread, are shown', () => {
  const waited = { ...latest, stopped_during: 'rescue', stop_waits: { part_ms: 0, rescue_ms: 2100, guess_ms: 0 }, callback_wait_ms: 64, timings: { ...latest.timings, handoff_ms: 2150 } };
  const text = diagnosticsText({ revision: 40, latest: waited, last_error: null });
  assert.match(text, /止めたとき裏で認識していたもの: 疑わしい区切りの確実な認識し直し。内訳: 認識し直し 2\.100 秒/);
  assert.match(text, /音声受信の最長の間隔: 0\.064 秒/);
  assert.match(text, /話しながらの認識の区切りを待った時間（停止後、残りの認識の前）: 2\.150 秒/);
  // Not measured (older records): no row for it.
  assert.doesNotMatch(diagnosticsText({ revision: 41, latest, last_error: null }), /区切りを待った時間/);
  const slow = { revision: 42, latest, last_error: null, recent_slow: [{
    at: 1765000000, earlier_run: false, attempt: 26, model: 'turbo', stop_to_complete_ms: 2706, audio_ms: 19400,
    worker_ms: 346, path: null, fallback_reason: null, memory: null, gpu: null, handoff_ms: 2300, stopped_during: 'part', stop_waits: { part_ms: 400, rescue_ms: 1900, guess_ms: 0 }, callback_wait_ms: 12,
  }] };
  assert.match(diagnosticsText(slow), /試行 26: 2\.706 秒.*区切りの待ち 2\.300 秒（話の区切り。内訳: 区切りの認識 0\.400 秒、認識し直し 1\.900 秒）/);
  assert.doesNotMatch(diagnosticsText(slow), /音声受信の最長の間隔 0\.012/);
  const report = { attempt: 9, stage: 'capture_stream', code: 'audio_stream', backend_kind: 'xrun',
    fault_position: { callback: 900, audio_ms: 9000, xruns: 1, later_faults: 0, fault_wait_ms: 230 } };
  assert.match(diagnosticsText({ revision: 43, latest, last_error: report, recent_errors: [{ at: 1765000000, earlier_run: false, report }] }),
    /試行 9: .*録音開始から 9\.00 秒 · それまでの音声受信の最長の間隔 0\.230 秒/);
});
