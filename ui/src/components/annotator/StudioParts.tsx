import { ExternalLink, FolderOpen, Maximize2, Minimize2, Play, Send, Trash2, X } from "lucide-react";
import { useState, type ReactNode } from "react";
import { api } from "../../api/client";
import { useRefreshProject } from "../../api/queries";
import { anchorLabel, errorText, itemLocation } from "../../lib/format";
import { ITEM_KIND_META } from "../../lib/meta";
import { useStore } from "../../store";
import type { Checkpoint, DeliverableItem, ProjectSnapshot } from "../../types/generated";
import { submitDraft, type AnnView } from "../board";
import { revealProjectTarget } from "../shell/StageHeader";

export interface StudioProps {
  project: ProjectSnapshot;
  cp: Checkpoint;
  item: DeliverableItem;
  anns: AnnView[];
}

export function StudioHeader({ cp, item, tools }: { cp: Checkpoint; item: DeliverableItem; tools?: ReactNode }) {
  const projectId = useStore((s) => s.projectId);
  const studioFullscreen = useStore((s) => s.studioFullscreen);
  const { selectItem, setStudioFullscreen } = useStore.getState();
  const km = ITEM_KIND_META[item.kind];
  const primary = cp.items.find((i) => i.kind === "video");

  const openCurrentItem = () => {
    if (item.kind === "link") {
      window.open(item.url, "_blank", "noopener,noreferrer");
    } else if (projectId) {
      void revealProjectTarget(projectId, item.title, item.path);
    }
  };

  return (
    <div className="studio-hdr">
      <div className="studio-hdr-left">
        <span className="pill neutral" style={{ flexShrink: 0 }}>
          <km.icon className="lu lu-sm" />
          <span>{km.label}</span>
        </span>
        <span className="studio-item-title" title={item.title}>
          {item.title}
        </span>
        <span className="mono studio-item-loc" title={itemLocation(item)}>
          {itemLocation(item)}
        </span>
        <button
          type="button"
          className="pencil-btn with-label"
          title={item.kind === "link" ? `在新标签页打开：${item.url}` : `在本地资源管理器定位：${item.path}`}
          onClick={openCurrentItem}
        >
          {item.kind === "link" ? <ExternalLink className="lu-xs" /> : <FolderOpen className="lu-xs" />}
          <span>{item.kind === "link" ? "打开链接" : "打开位置"}</span>
        </button>
        {studioFullscreen && cp.items.length > 1 && (
          <div className="studio-fs-switcher">
            {cp.items.map((it) => {
              const Icon = ITEM_KIND_META[it.kind].icon;
              return (
                <button
                  key={it.id}
                  type="button"
                  className={`asset-mini-btn ${it.id === item.id ? "on" : ""}`}
                  onClick={() => selectItem(it.id)}
                  title={it.title}
                >
                  <Icon className="lu-xs" />
                  <span style={{ maxWidth: 110, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {it.title}
                  </span>
                </button>
              );
            })}
          </div>
        )}
        {!studioFullscreen && primary && primary.id !== item.id && (
          <button
            type="button"
            className="btn btn-soft btn-sm"
            style={{ height: 23, padding: "0 8px", fontSize: 11, flexShrink: 0 }}
            onClick={() => selectItem(primary.id)}
          >
            <Play className="lu lu-sm" />
            <span>切回主视频</span>
          </button>
        )}
      </div>
      <div className="studio-hdr-right">
        {tools}
        <button
          type="button"
          className={`btn ${studioFullscreen ? "btn-card" : "btn-soft"} btn-sm`}
          style={{ height: 26, padding: "0 9px" }}
          title={studioFullscreen ? "退出全屏预览 (Esc)" : "展开全屏预览与精准批注"}
          onClick={() => setStudioFullscreen(!studioFullscreen)}
        >
          {studioFullscreen ? <Minimize2 className="lu lu-sm" /> : <Maximize2 className="lu lu-sm" />}
          <span>{studioFullscreen ? "退出全屏" : "全屏"}</span>
        </button>
      </div>
    </div>
  );
}

/** 标完即写的内联批注输入栏；草稿回车提交，已提交的批注只读展示。 */
export function ComposeBar({ project, cp, item, anns }: StudioProps) {
  const selected = useStore((s) => s.selected);
  const { updateDraft, removeDraft, toast } = useStore.getState();
  const refresh = useRefreshProject();
  const [busy, setBusy] = useState(false);
  const ann = anns.find((a) => a.key === selected && a.itemId === item.id);
  if (!ann) return null;

  async function submit() {
    if (!ann?.draft || busy) return;
    setBusy(true);
    try {
      const note = await submitDraft(project, cp, ann);
      removeDraft(ann.key);
      useStore.getState().select(note.id);
      refresh(project.manifest.project_id);
      toast(
        note.marked_snapshot_rel
          ? `已保存批注 #${note.seq_num} · 双图已落盘 ${note.marked_snapshot_rel}`
          : `已保存批注 #${note.seq_num}`,
      );
    } catch (error) {
      toast(`批注提交失败：${errorText(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function toggleStatus() {
    if (!ann || ann.draft || busy) return;
    const nextStatus = ann.status === "resolved" ? "open" : "resolved";
    setBusy(true);
    try {
      await api.updateFeedbackStatus(project.manifest.project_id, ann.key, nextStatus);
      refresh(project.manifest.project_id);
      toast(`批注 #${ann.seq} 已标为${nextStatus === "resolved" ? "已解决" : "待处理"}`);
    } catch (error) {
      toast(`更新状态失败：${errorText(error)}`);
    } finally {
      setBusy(false);
    }
  }

  async function removePersisted() {
    if (!ann || ann.draft || busy) return;
    setBusy(true);
    try {
      await api.deleteFeedback(project.manifest.project_id, ann.key);
      useStore.getState().select(null);
      refresh(project.manifest.project_id);
      toast(`已删除批注 #${ann.seq}`);
    } catch (error) {
      toast(`删除批注失败：${errorText(error)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="ann-compose-bar">
      <span className="ann-num-tag mono">#{ann.seq}</span>
      <span className="mono" style={{ fontSize: 11, color: "var(--ink-2)", whiteSpace: "nowrap" }}>
        {anchorLabel(ann.anchor)}
      </span>
      {ann.draft ? (
        <>
          <input
            autoFocus
            value={ann.note}
            placeholder="输入针对此位置的修改要求（如：把这块灯箱压暗、修补此帧穿模、收窄碰撞盒）…"
            onChange={(e) => updateDraft(ann.key, e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void submit();
              if (e.key === "Escape") removeDraft(ann.key);
            }}
          />
          <button type="button" className="btn btn-primary btn-sm" disabled={busy} onClick={() => void submit()}>
            <Send className="lu lu-sm" />
            <span>{busy ? "落盘中…" : "提交批注"}</span>
          </button>
          <button type="button" className="icon-btn" title="丢弃此草稿" onClick={() => removeDraft(ann.key)}>
            <X className="lu lu-sm" />
          </button>
        </>
      ) : (
        <>
          <span style={{ flex: 1, fontSize: 12, color: "var(--ink)" }}>{ann.note || "（未填写修改要求）"}</span>
          <button
            type="button"
            className={`pill fb-status-btn ${ann.status === "resolved" ? "ok" : "info"}`}
            style={{ height: 22, padding: "0 7px", fontSize: 11 }}
            disabled={busy}
            title={ann.status === "resolved" ? "点击切换为待处理" : "点击标为已解决"}
            onClick={() => void toggleStatus()}
          >
            {ann.status === "resolved" ? "已解决" : "待 Agent 处理"}
          </button>
          <button
            type="button"
            className="icon-btn fb-del-btn"
            style={{ width: 24, height: 24 }}
            disabled={busy}
            title="删除此条批注"
            onClick={() => void removePersisted()}
          >
            <Trash2 className="lu lu-sm" />
          </button>
        </>
      )}
    </div>
  );
}
