import { useState, type KeyboardEvent, type ReactNode } from "react";
import { autostartStatus, engineStatus, hotkeyStatus } from "../shared/commands";
import { useReported } from "../shared/events";
import { BasicTab } from "./basic/BasicTab";
import { DiagnosticsTab } from "./diagnostics/DiagnosticsTab";
import { useDiagnostics } from "./diagnostics/useDiagnostics";
import { DictionaryTab } from "./dictionary/DictionaryTab";
import { Message } from "./fields/Message";
import { Header } from "./Header";
import { PolishTab } from "./polish/PolishTab";
import { SaveBar } from "./SaveBar";
import "./SettingsWindow.css";
import { SetupTab } from "./setup/SetupTab";
import { recognitionNow } from "./state/recognition";
import { clashingShortcuts } from "./state/shortcuts";
import { useAnswer } from "./state/useAnswer";
import { useAppFacts } from "./state/useAppFacts";
import { useGpu } from "./state/useGpu";
import { useMicrophones } from "./state/useMicrophones";
import { useModels } from "./state/useModels";
import { useNotice } from "./state/useNotice";
import { useSettings } from "./state/useSettings";
import { useShortcutCapture } from "./state/useShortcutCapture";
import { useWorkerCheck } from "./state/useWorkerCheck";
import { UpdateNotice } from "./UpdateNotice";

const tabs = { basic: "基本", polish: "整形", dictionary: "辞書", setup: "初期設定", diagnostics: "診断" };
type Tab = keyof typeof tabs;
const tabIds = Object.keys(tabs) as Tab[];

/**
 * The settings window. What it knows of the app lives here, in one hook per subject, and
 * stays while the tabs come and go; each tab only shows it and asks for changes.
 */
export function SettingsWindow() {
  const [tab, setTab] = useState<Tab>("basic");
  const { notice, lastNotice, notify } = useNotice();
  const facts = useAppFacts();
  const { captureEnabled } = facts;
  const [hotkeys, askHotkeys] = useAnswer(hotkeyStatus, (_error, again) => {
    // After a save: what was known stays, and so does the notice of the save.
    if (again) return undefined;
    notify("ホットキー状態を確認できません");
    return null;
  });
  const [autostart, askAutostart] = useAnswer(autostartStatus);
  const form = useSettings({ captureEnabled, notify, onSaved: () => { askAutostart(); askHotkeys(); } });
  const capture = useShortcutCapture(form);
  const engine = useReported("engine_status", engineStatus);
  const models = useModels(notify);
  const gpu = useGpu(notify);
  const microphones = useMicrophones();
  const worker = useWorkerCheck();
  const snapshot = useDiagnostics();

  const { value: settings, saved } = form;
  const recognition = recognitionNow({
    screen: settings, saved, engine, models: models.list, installing: models.installation.running,
    captureEnabled, gpuMissing: gpu.missing,
  });

  const pages: Record<Tab, () => ReactNode> = {
    basic: () => <BasicTab form={form} facts={facts} engine={engine} recognition={recognition} hotkeys={hotkeys}
      models={models} gpu={gpu} microphones={microphones} capture={capture} onOpenSetup={() => setTab("setup")} />,
    polish: () => settings && saved
      && <PolishTab form={form} settings={settings} saved={saved} hotkeys={hotkeys} capture={capture} />,
    dictionary: () => settings && <DictionaryTab form={form} settings={settings} />,
    setup: () => <SetupTab form={form} facts={facts} engine={engine} recognition={recognition} models={models}
      gpu={gpu} autostart={autostart} />,
    diagnostics: () => <DiagnosticsTab worker={worker} engine={engine} recognition={recognition}
      lastNotice={lastNotice} captureEnabled={captureEnabled} snapshot={snapshot} />,
  };

  /** The arrow keys, Home and End move between the tabs; Tab goes on to the page. */
  const moveTab = (event: KeyboardEvent) => {
    const here = tabIds.indexOf(tab);
    const moves: Record<string, number | undefined> = { ArrowRight: here + 1, ArrowLeft: here - 1, Home: 0, End: -1 };
    const to = moves[event.key];
    const next = to === undefined ? undefined : tabIds[(to + tabIds.length) % tabIds.length];
    if (!next) return;
    event.preventDefault();
    setTab(next);
    document.getElementById(`tab-${next}`)?.focus();
  };

  return <main className="shell">
    <Header recordKey={saved?.shortcuts.record ?? "F8"} captureEnabled={captureEnabled}
      engineLabel={recognition.label} engineReady={recognition.ready} notify={notify} />
    <nav className="tabs" role="tablist" aria-label="設定の種類" onKeyDown={moveTab}>
      {tabIds.map((id) => <button key={id} type="button" role="tab" id={`tab-${id}`}
        aria-selected={tab === id} aria-controls={tab === id ? `page-${id}` : undefined}
        tabIndex={tab === id ? 0 : -1} className={tab === id ? "tab active" : "tab"}
        onClick={() => setTab(id)}>{tabs[id]}{id === "setup" && recognition.needsModel
          && <span className="tab-badge" aria-label="要対応">!</span>}</button>)}
    </nav>
    <div className="page">
      {notice && <Message role="status"><p>{notice}</p></Message>}
      <UpdateNotice checking={saved?.check_updates} notify={notify} />
      <div key={tab} role="tabpanel" id={`page-${tab}`} aria-labelledby={`tab-${tab}`}>{pages[tab]()}</div>
    </div>
    {settings && tab !== "diagnostics" && <SaveBar form={form} captureEnabled={captureEnabled}
      blocked={clashingShortcuts(settings).size > 0 || recognition.loading} />}
    <footer>閉じるとトレイに残ります。トレイから設定を再度開けます。{facts.version && ` · バージョン ${facts.version}${facts.development ? "（開発版）" : ""}`}</footer>
  </main>;
}
