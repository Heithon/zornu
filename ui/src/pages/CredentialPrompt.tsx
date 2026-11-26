import { useEffect, useRef, useState } from "react";
import type { CredentialPromptEvent } from "../types/generated";

export function CredentialPrompt() {
  const [path, setPath] = useState<string>();
  const dialog = useRef<HTMLDialogElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);

  useEffect(() => {
    const events = new EventSource("/api/events?client=workbench");
    events.addEventListener("credential_prompt", (event: MessageEvent<string>) => {
      const request = JSON.parse(event.data) as CredentialPromptEvent;
      setPath(request.url);
    });
    const saved = (event: MessageEvent<unknown>) => {
      if (event.origin === location.origin && event.source === frame.current?.contentWindow
        && event.data === "zornu-credential-saved") {
        dialog.current?.close();
      }
    };
    window.addEventListener("message", saved);
    return () => {
      events.close();
      window.removeEventListener("message", saved);
    };
  }, []);

  useEffect(() => {
    if (path && dialog.current && !dialog.current.open) dialog.current.showModal();
  }, [path]);

  return (
    <dialog ref={dialog} className="credential-dialog" aria-label="本机访问密钥" onClose={() => setPath(undefined)}>
      {path && <iframe ref={frame} src={path} title="本机访问密钥" />}
      <form method="dialog"><button type="submit" className="btn-secondary">关闭</button></form>
    </dialog>
  );
}
