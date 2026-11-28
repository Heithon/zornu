import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { qk } from "./queries";
import { useStore } from "../store";
import type { CredentialPromptEvent, ProjectEvent } from "../types/generated";

/** 单一 SSE 总线：按事件精确失效 React Query 缓存，断线重连后全量重读，避免看板残留旧节点。 */
export function useEventBus() {
  const client = useQueryClient();
  useEffect(() => {
    const events = new EventSource("/api/events?client=workbench");
    let connectedOnce = false;
    events.addEventListener("open", () => {
      if (connectedOnce) void client.invalidateQueries();
      connectedOnce = true;
    });

    const project = (id: string) => {
      void client.invalidateQueries({ queryKey: qk.projects });
      void client.invalidateQueries({ queryKey: qk.project(id) });
    };
    const on = <T,>(name: string, handle: (payload: T) => void) =>
      events.addEventListener(name, (event: MessageEvent<string>) => handle(JSON.parse(event.data) as T));

    on<ProjectEvent & { type: "project_updated" }>("project_updated", (e) => {
      project(e.project_id);
      void client.invalidateQueries({ queryKey: ["stats"] });
      void client.invalidateQueries({ queryKey: ["search"] });
    });
    on<ProjectEvent & { type: "checkpoint_pushed" }>("checkpoint_pushed", (e) => {
      project(e.project_id);
      const s = useStore.getState();
      const viewing = s.view === "project" && s.projectId === e.project_id;
      const code = e.code ?? `「${e.title}」`;
      if (viewing && s.cpId === null) s.toast(`Agent 已推送阶段成果 ${code}，看板已自动同步`);
      else if (viewing) s.toast(`Agent 已提交新节点 ${code}（当前正在回看旧节点，未打断当前视图）`);
      else
        s.toast(`Agent 推送了新阶段「${e.title}」`, {
          label: "查看",
          run: () => useStore.getState().openProject(e.project_id),
        });
    });
    on<ProjectEvent & { type: "feedback_changed" }>("feedback_changed", (e) => {
      void client.invalidateQueries({ queryKey: qk.feedback(e.project_id) });
    });
    on<ProjectEvent & { type: "project_index_error" }>("project_index_error", (e) => {
      if (e.project_id) project(e.project_id);
      useStore.getState().toast(`zornu.json 解析失败：${e.message}`);
    });
    on<CredentialPromptEvent>("credential_prompt", (e) => {
      useStore.getState().setCredentialUrl(e.url);
      void client.invalidateQueries({ queryKey: qk.providers });
    });
    events.addEventListener("resync", () => void client.invalidateQueries());
    return () => events.close();
  }, [client]);
}
