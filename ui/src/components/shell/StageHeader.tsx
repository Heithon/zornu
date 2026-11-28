import { ExternalLink, Play, Plus, Search, Send, Square } from "lucide-react";
import { ApiError, api } from "../../api/client";
import { useFeedback, useProject, useRefreshProject, useStats } from "../../api/queries";
import { cpCode, errorText } from "../../lib/format";
import { ROLE_META, toFilters, type Cond } from "../../lib/meta";
import { useStore } from "../../store";
import type { AssetRole, ProjectEntry, ProjectSnapshot, SearchRequest } from "../../types/generated";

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
  const projectId = useStore((s) => s.projectId);
  const cpId = useStore((s) => s.cpId);
  const drafts = useStore((s) => s.drafts);
  const { openModal, selectCheckpoint } = useStore.getState();
  const project = useProject(projectId).data;
  const notes = useFeedback(projectId).data ?? [];
  const { running, trigger } = useEntryAction();
  if (!project) {
    return (
      <div className="header-left">
        <h1 className="view-title">加载项目…</h1>
      </div>
    );
  }
  const cps = project.manifest.checkpoints;
  const latest = cps[0];
  const active = cps.find((c) => c.id === cpId) ?? latest;
  const unread = project.unread_checkpoint_id;
  const unreadCp = cps.find((c) => c.id === unread);
  const openCount =
    notes.filter((n) => n.checkpoint_id === active?.id && n.status === "open").length +
    drafts.filter((d) => d.projectId === project.manifest.project_id && d.cpId === active?.id).length;
  return (
    <>
      <div className="header-left">
        <h1 className="view-title">{project.manifest.name}</h1>
        <span className="view-count mono">{project.workspace_dir}/zornu.json</span>
        {project.dir_status === "missing" && <span className="pill warn">目录离线</span>}
        {unreadCp && active && unreadCp.id !== active.id && (
          <button type="button" className="live-push-banner" onClick={() => selectCheckpoint(null)}>
            <span className="dot pulse" style={{ background: "var(--brand)" }} />
            <span>Agent 已推送新节点 {cpCode(unreadCp, cps)} · 点击查看</span>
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
        {project.manifest.entries.map((entry) => {
          const isRunning = running[entryKey(project.manifest.project_id, entry.id)] === true;
          const Icon = entry.kind === "file" ? ExternalLink : isRunning ? Square : Play;
          const title =
            entry.kind === "file"
              ? `打开项目文件：${entry.target}`
              : `运行命令：${entry.command}\n工作目录：${project.workspace_dir}${entry.url ? `\n预览地址：${entry.url}` : ""}`;
          return (
            <button
              key={entry.id}
              type="button"
              className={`btn ${entry.kind === "command" ? "btn-card" : "btn-soft"} btn-sm`}
              title={title}
              onClick={() => void trigger(project, entry)}
            >
              <Icon className="lu lu-sm" />
              <span>{isRunning ? `停止 · ${entry.label}` : entry.label}</span>
            </button>
          );
        })}
        <button type="button" className="btn btn-primary btn-sm" onClick={() => openModal("feedback")}>
          <Send className="lu lu-sm" />
          <span>复制修改说明{openCount ? ` (${openCount})` : ""}</span>
        </button>
      </div>
    </>
  );
}
