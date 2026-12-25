# VoiceWeave 開発の手引き

人とAI（Codex、Claude Code など）の両方が、開発を始める前に読む文書です。使い方は [README.md](README.md)。

## 全体の仕組み

Windows専用の常駐アプリ。Tauri 2（Rust）＋ React / TypeScript の画面＋ 常駐するPythonの認識ワーカー。

```
ショートカット → 録音（Rust） → 認識（Pythonワーカー / Groq） → 後処理（Rust） → 入力（Rust）
```

- `src/`（画面、React）:
  - `settings/`: 設定画面。`SettingsWindow.tsx` がタブと状態を組み立てる。`state/` は状態と判断（表示しない）、`basic/`・`polish/`・`dictionary/`・`setup/`・`diagnostics/` はタブごとの部品、`fields/` は共通の入力欄。
  - `overlay/`（録音中の小窓）、`memory-prompt/`（メモリ不足の確認）。
  - `shared/`: アプリへの命令は `commands.ts`、アプリからの知らせは `events.ts` だけが扱う（Rustとの一致は `scripts/test-commands.cjs` が確かめる）。
- `src-tauri/src/`（Rust）: モジュールの一覧は `lib.rs`、フォルダーごとの説明はその `mod.rs` の先頭。呼び出しは `app` → `pipeline` → 部品の向きだけ。
  - `app/`: 起動、トレイ、設定の窓、ショートカットを押したときの動き、画面から呼ぶコマンド（`commands/`）、ロック・スリープの見張り。
  - `pipeline/`: 録音→認識→入力の中核（主ループは `run.rs`、録音の後の流れは `finish.rs`、入力は `delivery.rs`、進み具合と終わらせ方は `desk.rs`。アプリ本体〔設定・画面・入力〕への依存は `host.rs` に集め、試験 `flow_tests/` では偽物に差し替える）。
  - `audio/`（マイクと録音）、`recognizer/`（ワーカーとの通信、モデルの切り替えと巻き戻し、導入）。
  - `text/`: 規則だけの後処理（`postprocess/`〔暴走・決まり文句・言いよどみ〕、`dictionary.rs`、`glossary.rs`、`spoken.rs`〔言い直し・数字〕）。`punctuation/` はPC内のAIの句読点、`polish/` は整形と作文の指示。
  - `ollama/`（PC内のAIとの通信と導入）、`cloud/`（OpenAI・Anthropic・Groq、APIキー）。
  - `desktop/`: Windowsの操作（`input.rs`〔貼り付けとクリップボード〕、`hotkeys.rs`、`screen.rs`〔画面の言葉の読み取り〕、`overlay.rs`〔録音中の小窓〕、自動起動）。
  - `memory/`（メモリ不足の見張りと案内）、`diagnostics/`（診断）、`settings.rs`、`paths.rs`、`update.rs`（新しい版のお知らせ）。
  - モデルの一覧は `src/shared/model_presets.json`。画面が使う型はRustから自動生成（`src/shared/bindings`、`cargo test export_bindings`。手で直さない）。
- `worker/voiceweave_worker/`（Python）: `__main__.py`（起動だけ）、`server.py`（要求と返事）、`hints.py`（辞書などの手がかり）、`engines/`（`whisper.py` と `parakeet.py`。同じ呼び方で答える）、`short_window.py`・`streaming.py`（Whisperの高速認識）、`model_install.py`・`cuda_install.py`（導入）。モデルの取得元は `*_catalog.json` に固定revisionで書く。
- `scripts/`: ビルド・起動・試験・評価の道具。

## 開発環境

Windows 11 x64、Node.js / npm、Rust（MSVC toolchain）、Visual Studio C++ Build Tools、Python 3.12 x64。

```powershell
npm.cmd ci
powershell -NoProfile -File .\scripts\bootstrap.ps1      # Pythonの .venv と依存を準備
```

## 動かす・試す

```powershell
# 開発版（マイク・録音を含む）をビルドして起動。インストール版のVoiceWeaveは先に終了する
npm.cmd run build
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-capture-dev.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\run-capture-dev.ps1

# 試験一式
powershell -NoProfile -File .\scripts\verify.ps1
cd src-tauri; cargo test --all-targets
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

インストーラー: ワーカーを変えたときは `scripts/build-worker.ps1`（PyInstallerで固める）、続けて `scripts/build-installer.ps1`。出力は `src-tauri/target/release/bundle/nsis/`。このスクリプトはWindowsのユーザー名とプロジェクトのフォルダーがビルドに埋め込まれないよう置き換え、`scripts/check-distribution.py` で本体・ワーカー・インストーラーの中身を検査する（空白を含むフォルダーでは動かない）。

フォルダーを移動したあと、古いビルドの残り（`src-tauri/target/`）が原因でビルドが失敗したら、その中の該当フォルダーを消して作り直す。

## 守る約束

- **音声・認識した文章・辞書・ウィンドウタイトルを、ログ・診断・Gitに残さない。** 診断には時間・件数・状態だけを入れる。
- **入力の安全条件を緩めない。** 録音開始時と入力先が変わったら貼り付けず、コピーだけにする。ロック・スリープでも同じ。
- **APIキーはWindowsの資格情報マネージャーに保存する。** ファイル・ログ・画面に出さない。
- **外部へ送るものは、画面の説明と一致させる。** 何がどこへ送られるかを変えたら、説明文も直す。
- **試していないことを「できた」と書かない。** 実際のマイクでの確認は人が行う。合成音声の結果を、実際の声の結果として扱わない。
- 画面の文言は日本語。コードのコメントと識別子は英語。
- 1つのフォルダーで複数のAIが同時に編集・ビルド・Git操作をしない。

## 用語

- 整形（F9）: 話した内容を書き言葉に整える。作文（Shift+F9）: 話した依頼から文章を作る。
- 話しながらの認識: 録音中に区切りごとに先に認識しておき、停止後の待ちを短くする仕組み。
- 用語集: 分野の言葉の一覧（整形AIへの指示と聞き取りのヒント）。辞書: 聞き違いの書き換え。
