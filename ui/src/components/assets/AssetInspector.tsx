import { Check, Plus, Search } from "lucide-react";
import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { api } from "../../api/client";
import { useManifest, useProjects, useRefreshProject } from "../../api/queries";
import { errorText } from "../../lib/format";
import type { shapeOf } from "../../lib/meta";
import { useStore } from "../../store";
import { PreviewCanvas } from "../common";

/** 程序化视口支持拖拽轨道旋转，与原型一致。 */
export function OrbitPreview({ shape, mode }: { shape: ReturnType<typeof shapeOf>; mode: "axis" | "3d" | "rig" | "quad" }) {
  const [orbit, setOrbit] = useState({ yaw: -0.62, pitch: 0.34 });
  const down = (e: ReactMouseEvent) => {
    let lx = e.clientX;
    let ly = e.clientY;
    const move = (ev: MouseEvent) => {
      setOrbit((o) => ({
        yaw: o.yaw + (ev.clientX - lx) * 0.012,
        pitch: Math.max(-0.2, Math.min(1.25, o.pitch + (ev.clientY - ly) * 0.01)),
      }));
      lx = ev.clientX;
      ly = ev.clientY;
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };
  return (
    <div style={{ width: "100%", height: "100%" }} onMouseDown={down}>
      <PreviewCanvas shape={shape} p={0.45} options={{ yaw: orbit.yaw, pitch: orbit.pitch, mode }} />
    </div>
  );
}

/** 多项目搜索与勾选浮层（可在资产详情弹窗内打开），写入各项目 zornu.json 的待复制清单。 */
export function ProjectPickerPopover() {
  const anchor = useStore((s) => s.picker);
  const uid = useStore((s) => s.selectedUid);
  const { setPicker, openProject, openModal, toast } = useStore.getState();
  const projects = useProjects().data ?? [];
  const manifest = useManifest(uid).data;
  const refresh = useRefreshProject();
  const [q, setQ] = useState("");
  const pop = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: 12, top: 12 });
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!anchor) return;
    setQ("");
    requestAnimationFrame(() => {
      const h = pop.current?.offsetHeight ?? 260;
      const w = pop.current?.offsetWidth ?? 320;
      const left = Math.max(12, Math.min(window.innerWidth - w - 12, anchor.left));
      const top =
        anchor.top - h - 8 >= 12 ? anchor.top - h - 8 : Math.min(window.innerHeight - h - 12, anchor.bottom + 8);
      setPos({ left, top });
      input.current?.focus();
    });
  }, [anchor]);

  const matched = projects.filter(
    (p) => !q || `${p.manifest.name} ${p.workspace_dir}`.toLowerCase().includes(q.toLowerCase()),
  );

  async function toggle(projectId: string, name: string) {
    if (!uid) return;
    const record = projects.find((p) => p.manifest.project_id === projectId)?.manifest.assets.find((a) => a.uid === uid);
    try {
      if (!record) {
        await api.stage(projectId, {
          uid: uid as `${string}@${string}`,
          note: "用户在工作台选入，待 Agent 确认需求后物理复制",
        });
        toast(`已加入《${name}》待复制清单`, {
          label: "查看项目",
          run: () => openProject(projectId, null, "assets"),
        });
      } else if (record.state === "pending") {
        await api.unstage(projectId, uid);
        toast(`已从《${name}》移出「${manifest?.name ?? uid}」`);
      } else {
        setPicker(null);
        openProject(projectId, null, "assets");
        return;
      }
      refresh(projectId);
    } catch (error) {
      toast(`写入 zornu.json 失败：${errorText(error)}`);
    }
  }

  return (
    <div
      ref={pop}
      className={`proj-picker-pop ${anchor ? "on" : ""}`}
      style={{ left: pos.left, top: pos.top }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="pp-search">
        <Search className="lu lu-sm" style={{ color: "var(--ink-3)" }} />
        <input ref={input} placeholder="搜索项目名称或路径…" value={q} onChange={(e) => setQ(e.target.value)} />
      </div>
      <div className="pp-list">
        {matched.map((p) => {
          const record = p.manifest.assets.find((a) => a.uid === uid);
          const pending = record?.state === "pending";
          const copied = record?.state === "copied";
          return (
            <button
              key={p.manifest.project_id}
              type="button"
              className={`pp-row ${record ? "checked" : ""}`}
              onClick={() => void toggle(p.manifest.project_id, p.manifest.name)}
            >
              <span className={`pp-check ${pending ? "pending" : copied ? "copied" : ""}`}>
                {record && <Check className="lu lu-sm" />}
              </span>
              <span style={{ flex: 1, minWidth: 0 }}>
                <span
                  style={{
                    display: "block",
                    fontSize: 12,
                    fontWeight: 550,
                    color: "var(--ink)",
                    whiteSpace: "nowrap",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                  }}
                >
                  {p.manifest.name}
                </span>
                <span
                  className="mono"
                  style={{
                    display: "block",
                    fontSize: 10,
                    color: "var(--ink-3)",
                    whiteSpace: "nowrap",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                  }}
                >
                  {p.workspace_dir}
                </span>
              </span>
              {pending && <span className="pill info">待复制</span>}
              {copied && <span className="pill ok">已复制</span>}
            </button>
          );
        })}
        {!matched.length && (
          <div style={{ padding: "18px 10px", textAlign: "center", color: "var(--ink-3)", fontSize: 11.5 }}>
            未找到匹配项目
          </div>
        )}
      </div>
      <div className="pp-foot">
        <button
          type="button"
          className="btn btn-soft btn-sm"
          style={{ width: "100%", justifyContent: "flex-start" }}
          onClick={() => {
            setPicker(null);
            openModal("index");
          }}
        >
          <Plus className="lu lu-sm" />
          <span>索引本地新项目目录…</span>
        </button>
      </div>
    </div>
  );
}
