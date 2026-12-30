import { useEffect, useState } from "react";
import type { UpdateStatus } from "../shared/bindings/UpdateStatus";
import { openDownloadPage, updateStatus } from "../shared/commands";
import { useAppEvent } from "../shared/events";
import { Message } from "./fields/Message";

/** Says that a newer version was published, and where to get it; nothing updates by itself. */
export function UpdateNotice({ checking, notify }: {
  /** The saved option to be told of new versions: turned off, the notice goes away. */
  checking: boolean | undefined;
  notify: (text: string) => void;
}) {
  const [update, setUpdate] = useState<UpdateStatus | null>(null);
  useAppEvent("update_status", setUpdate);
  useEffect(() => {
    void updateStatus().then(setUpdate).catch(() => undefined);
  }, [checking]);
  if (!update?.newer) return null;
  return <Message role="status" actions={
    <button type="button" onClick={() => void openDownloadPage().catch((error) => notify(String(error)))}>ダウンロードページを開く</button>
  }>
    <p>VoiceWeaveの新しい版 {update.newer} があります（今は {update.current}）。ダウンロードしたら、トレイのアイコンからVoiceWeaveを終了して、インストーラーを実行してください。設定や辞書はそのまま残ります。</p>
  </Message>;
}
