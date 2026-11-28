import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { qk } from "../api/queries";
import { useStore } from "../store";

/** 本机密钥录入表单：由 SSE credential_prompt 唤起，密钥直接提交给同源回环填写页。 */
export function CredentialPrompt() {
  const path = useStore((s) => s.credentialUrl);
  const setPath = useStore((s) => s.setCredentialUrl);
  const client = useQueryClient();
  const dialog = useRef<HTMLDialogElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    const saved = (event: MessageEvent<unknown>) => {
      if (event.origin === location.origin && event.source === frame.current?.contentWindow && event.data === "zornu-credential-saved") {
        dialog.current?.close();
        void client.invalidateQueries({ queryKey: qk.providers });
      }
    };
    window.addEventListener("message", saved);
    return () => window.removeEventListener("message", saved);
  }, [client]);

  useEffect(() => {
    if (path && dialog.current && !dialog.current.open) dialog.current.showModal();
  }, [path]);

  return (
    <dialog ref={dialog} className="credential-dialog" aria-label="本机访问密钥" onClose={() => setPath(null)}>
      {path && <iframe ref={frame} src={path} title="本机访问密钥" />}
      <form method="dialog">
        <button type="submit" className="btn btn-soft btn-sm">
          关闭
        </button>
      </form>
    </dialog>
  );
}
