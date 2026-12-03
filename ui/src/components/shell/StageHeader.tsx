import { Archive, ChevronDown, ExternalLink, FolderOpen, GitBranch, Play, Plus, Search, Send, Square } from "lucide-react";
import { useEffect, useState } from "react";
import { ApiError, api } from "../../api/client";
import { useRefreshProject, useStats } from "../../api/queries";
import { cpCode, errorText } from "../../lib/format";
import { ROLE_META, toFilters, type Cond } from "../../lib/meta";
import { useStore } from "../../store";
import type { AssetRole, ProjectEntry, ProjectSnapshot, SearchRequest } from "../../types/generated";
import { cpTimelineId, timelinesFor, useBoard } from "../board";
import { copyText } from "../common";

export async function revealProjectTarget(projectId: string, label: string, relPath?: string | null) {
  const { toast } = useStore.getState();
  try {
    const res = await api.revealProjectPath(projectId, relPath ?? null);
    if (res.opened) {
      toast(relPath ? `已在资源管理器定位 ${relPath}` : `已在本地资源管理器打开${label}`);
    } else {
      await copyText(res.path, `当前服务由 AI 隔离终端启动，无法直接弹窗；已自动复制${label}路径`);
    }
  } catch (error) {
    toast(`打开失败：${errorText(error)}`);
  }
}

export function searchBase(query: string, filters: readonly Cond[], matchMode: "all" | "any"): Omit<SearchRequest, "limit" | "offset"> {
  return {
    ...(query.trim() ? { query: query.trim() } : {}),
    filters: toFilters(filters),
    match_mode: matchMode,
  };
}

export function StageHeader() {
  const view = useStore((s) => s.view);
  return <header className="stage-header">{view === "assets" ? <AssetHeader /> : <ProjectHeader />}</header>;
}

function AssetHeader() {
  const query = useStore((s) => s.query);
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const { setQuery, openModal } = useStore.getState();
  const stats = useStats(searchBase(query, filters, matchMode)).data;
  const roleCond = filters.find((f) => f.dim === "role");
  const role =
    roleCond && roleCond.op === "in" && roleCond.values.length === 1 && matchMode === "all"
      ? (roleCond.values[0] as AssetRole | undefined)
      : undefined;
  const total = stats?.total ?? 0;
  const matched = stats?.matched ?? 0;
  return (
    <>
      <div className="header-left">
        <h1 className="view-title">{role ? ROLE_META[role].label : "全部资产"}</h1>
        <span className="view-count mono">
          {matched === total ? `${total} 项` : `${matched} / ${total} 项`}
        </span>
      </div>
      <div className="header-right">
        <label className="search-bar">
          <Search className="lu" style={{ color: "var(--ink-3)" }} />
          <input
            id="searchInput"
            placeholder="搜索资产或标签…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <kbd onClick={() => openModal("spotlight")} style={{ cursor: "pointer" }}>
            ⌘K
          </kbd>
        </label>
        <button type="button" className="btn btn-primary" onClick={() => openModal("import")}>
          <Plus className="lu" />
          <span>导入</span>
        </button>
      </div>
    </>
  );
}

export function entryKey(projectId: string, entryId: string) {
  return `${projectId}/${entryId}`;
}

/** 外部入口零自动执行：command 先展示明文命令与工作目录，服务端核对快照无变更后才启动。 */
export function useEntryAction() {
  const { setConfirm, setRunning, toast, selectItem } = useStore.getState();
  const running = useStore((s) => s.running);
  const refresh = useRefreshProject();
  return {
    running,
    trigger: async (project: ProjectSnapshot, entry: ProjectEntry) => {
      const id = project.manifest.project_id;
      const key = entryKey(id, entry.id);
      if (entry.kind === "file") {
        try {
          await api.launch(id, entry.id, { workspace_dir: project.workspace_dir, entry });
          toast(`已打开 ${entry.target}`);
        } catch (error) {
          if (error instanceof ApiError && error.status === 409) refresh(id);
          toast(`无法打开：${errorText(error)}`);
        }
        return;
      }
      if (running[key]) {
        try {
          await api.stop(id, entry.id);
          setRunning(key, false);
          toast(`已停止「${entry.label}」及其子进程`);
        } catch (error) {
          toast(`停止失败：${errorText(error)}`);
        }
        return;
      }
      setConfirm({
        projectId: id,
        workspaceDir: project.workspace_dir,
        entry,
      });
      const linked = project.manifest.checkpoints[0]?.items.find((i) => i.kind === "link" && i.entry_id === entry.id);
      if (linked) selectItem(linked.id);
    },
  };
}

function ProjectHeader() {
  const board = useBoard();
  const { openModal, selectCheckpoint, selectTimeline } = useStore.getState();
  const { running, trigger } = useEntryAction();
  const [menuOpen, setMenuOpen] = useState(false);
  const projectId = board?.project.manifest.project_id ?? null;

  useEffect(() => {
    setMenuOpen(false);
  }, [projectId]);

  useEffect(() => {
    if (!menuOpen) return;
    const onDocClick = () => setMenuOpen(false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setMenuOpen(false);
    };
    window.addEventListener("click", onDocClick);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", onDocClick);
      window.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  if (!board) {
    return (
      <div className="header-left">
        <h1 className="view-title">加载项目…</h1>
      </div>
    );
  }
  const { project, timelines, timeline, cps, cp: active, anns } = board;
  const allCps = project.manifest.checkpoints;
  const unread = project.unread_checkpoint_id;
  const unreadCp = allCps.find((c) => c.id === unread);
  const unreadTlId = unreadCp ? cpTimelineId(unreadCp) : null;
  const unreadTl = unreadTlId ? timelinesFor(project.manifest).find((t) => t.id === unreadTlId) : undefined;
  const unreadTlCps = unreadTlId ? allCps.filter((c) => cpTimelineId(c) === unreadTlId) : [];
  const openCount = anns.filter((a) => a.status !== "resolved").length;
  const entries = project.manifest.entries;
  const runningCount = entries.filter((e) => running[entryKey(project.manifest.project_id, e.id)] === true).length;

  return (
    <>
      <div className="header-left">
        <h1 className="view-title" title={project.manifest.name}>
          {project.manifest.name}
        </h1>
        {(timelines.length > 1 || timeline.id !== "main" || timeline.name !== "默认时间线" || timeline.archived) && (
          <span
            className={`pill ${timeline.archived ? "warn" : "neutral"}`}
            style={{ flexShrink: 0 }}
            title={`当前时间线：${timeline.name}${timeline.archived ? "（已归档）" : ""}`}
          >
            {timeline.archived ? <Archive className="lu-xs" /> : <GitBranch className="lu-xs" />}
            <span>{timeline.name}</span>
          </span>
        )}
        <span className="view-count mono header-path-sub" title={`${project.workspace_dir}/zornu.json`}>
          {project.workspace_dir}/zornu.json
        </span>
        {project.dir_status === "missing" && (
          <span className="pill warn" style={{ flexShrink: 0 }}>
            目录离线
          </span>
        )}
        {unreadCp && unreadCp.id !== active?.id && (
          <button
            type="button"
            className="live-push-banner"
            style={{ flexShrink: 0 }}
            onClick={() => {
              if (unreadTlId && unreadTlId !== timeline.id) {
                selectTimeline(project.manifest.project_id, unreadTlId);
              } else {
                selectCheckpoint(null);
              }
            }}
          >
            <span className="dot pulse" style={{ background: "var(--brand)" }} />
            <span>
              Agent 已推送 {cpCode(unreadCp, unreadTlCps.length ? unreadTlCps : cps)}
              {unreadTl ? ` 至「${unreadTl.name}」` : ""} · 点击查看
            </span>
          </button>
        )}
      </div>
      <div className="header-right">
        <button
          type="button"
          className="btn btn-soft btn-sm"
          onClick={() => openModal("picker")}
          title="搜索资产库并将所需资产加入当前项目的待复制清单"
        >
          <Plus className="lu lu-sm" />
          <span>添加资产</span>
        </button>

        {entries.length > 0 ? (
          <div className="entries-dropdown-wrap" onClick={(e) => e.stopPropagation()}>
            <button
              type="button"
              className={`btn ${runningCount > 0 ? "btn-card" : "btn-soft"} btn-sm`}
              title="查看并打开项目的快捷入口与本地工程目录"
              onClick={() => setMenuOpen((v) => !v)}
            >
              {runningCount > 0 ? (
                <span className="dot pulse" style={{ background: "var(--ok)" }} />
              ) : (
                <FolderOpen className="lu lu-sm" />
              )}
              <span>
                项目入口 ({entries.length}
                {runningCount > 0 ? ` · ${runningCount}运行中` : ""})
              </span>
              <ChevronDown className="lu-xs" />
            </button>

            {menuOpen && (
              <div className="entries-dropdown-menu" role="menu">
                <button
                  type="button"
                  className="entries-menu-item"
                  onClick={() => {
                    setMenuOpen(false);
                    void revealProjectTarget(project.manifest.project_id, "项目目录", null);
                  }}
                >
                  <FolderOpen className="lu lu-sm" style={{ color: "var(--ink-2)", flexShrink: 0, marginTop: 2 }} />
                  <div className="entries-menu-text">
                    <div className="entries-menu-label">在资源管理器打开项目目录</div>
                    <div className="entries-menu-sub mono">{project.workspace_dir}</div>
                  </div>
                </button>
                <div className="entries-menu-sep" />
                {entries.map((entry) => {
                  const isRunning = running[entryKey(project.manifest.project_id, entry.id)] === true;
                  const Icon = entry.kind === "file" ? ExternalLink : isRunning ? Square : Play;
                  const sub = entry.kind === "file" ? entry.target : entry.command;
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      className={`entries-menu-item ${isRunning ? "running" : ""}`}
                      onClick={() => {
                        setMenuOpen(false);
                        void trigger(project, entry);
                      }}
                    >
                      <Icon
                        className="lu lu-sm"
                        style={{ color: isRunning ? "var(--brand)" : "var(--ink-2)", flexShrink: 0, marginTop: 2 }}
                      />
                      <div className="entries-menu-text">
                        <div className="entries-menu-label">
                          <span>{isRunning ? `停止 · ${entry.label}` : entry.label}</span>
                          {isRunning && <span className="pill ok" style={{ height: 16, padding: "0 5px", fontSize: 9.5 }}>运行中</span>}
                        </div>
                        <div className="entries-menu-sub mono" title={sub}>
                          {sub}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        ) : (
          <button
            type="button"
            className="btn btn-soft btn-sm"
            title={`在本地资源管理器打开项目根目录：${project.workspace_dir}`}
            onClick={() => void revealProjectTarget(project.manifest.project_id, "项目目录", null)}
          >
            <FolderOpen className="lu lu-sm" />
            <span>打开目录</span>
          </button>
        )}

        <button type="button" className="btn btn-primary btn-sm" onClick={() => openModal("feedback")}>
          <Send className="lu lu-sm" />
          <span>复制修改说明{openCount ? ` (${openCount})` : ""}</span>
        </button>
      </div>
    </>
  );
}
