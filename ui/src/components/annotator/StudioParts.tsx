import { Play, Send, X } from "lucide-react";
import { useState, type ReactNode } from "react";
import { useRefreshProject } from "../../api/queries";
import { anchorLabel, errorText, itemLocation } from "../../lib/format";
import { ITEM_KIND_META } from "../../lib/meta";
import { useStore } from "../../store";
import type { Checkpoint, DeliverableItem, ProjectSnapshot } from "../../types/generated";
import { submitDraft, type AnnView } from "../board";

export interface StudioProps {
  project: ProjectSnapshot;
  cp: Checkpoint;
  item: DeliverableItem;
  anns: AnnView[];
}

export function StudioHeader({ cp, item, tools }: { cp: Checkpoint; item: DeliverableItem; tools?: ReactNode }) {
  const selectItem = useStore((s) => s.selectItem);
  const km = ITEM_KIND_META[item.kind];
  const primary = cp.items.find((i) => i.kind === "video");
  return (
    <div className="studio-hdr">
      <div className="studio-hdr-left">
        <span className="pill neutral">
          <km.icon className="lu lu-sm" />
          <span>{km.label}</span>
        </span>
        <span className="studio-item-title">{item.title}</span>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
          {itemLocation(item)}
        </span>
        {primary && primary.id !== item.id && (
          <button
            type="button"
            className="btn btn-soft btn-sm"
            style={{ height: 23, padding: "0 8px", fontSize: 11 }}
            onClick={() => selectItem(primary.id)}
          >
            <Play className="lu lu-sm" />
            <span>切回主视频</span>
          </button>
        )}
      </div>
      {tools}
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
          <span className={`pill ${ann.status === "resolved" ? "ok" : "info"}`}>
            {ann.status === "resolved" ? "已解决" : "待 Agent 处理"}
          </span>
        </>
      )}
    </div>
  );
}
