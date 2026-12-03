import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  Archive,
  ArchiveRestore,
  Check,
  ChevronDown,
  ChevronRight,
  Clapperboard,
  Film,
  Gamepad2,
  GitBranch,
  KeyRound,
  LayoutGrid,
  Moon,
  Pencil,
  Plus,
  RefreshCw,
  Settings,
  Shapes,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../../api/client";
import { qk, useHealth, useProjects, useProviders, useRefreshProject, useStats, useUpdate } from "../../api/queries";
import { cpCode, errorText } from "../../lib/format";
import { ROLE_META, ROLES } from "../../lib/meta";
import { useStore } from "../../store";
import type { ProjectSnapshot, ProjectTimeline, ProjectType } from "../../types/generated";
import { cpTimelineId, resolveActiveTimeline, timelinesFor } from "../board";
import { BrandLockup, Mascot } from "../brand";

export const PROJECT_ICON: Record<ProjectType, typeof Film> = { video: Film, game: Gamepad2, hybrid: Clapperboard };

const ALL_STATS = {};

export function Sidebar() {
  const view = useStore((s) => s.view);
  const projectId = useStore((s) => s.projectId);
  const timelineId = useStore((s) => s.timelineId);
  const lastTimelineByProject = useStore((s) => s.lastTimelineByProject);
  const expandedProjects = useStore((s) => s.expandedProjects);
  const theme = useStore((s) => s.theme);
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const { openAssets, openProject, selectTimeline, toggleProjectExpand, setRole, toggleTheme, openModal, toast } =
    useStore.getState();
  const stats = useStats(ALL_STATS).data;
  const projects = useProjects().data ?? [];
  const refreshProject = useRefreshProject();
  const health = useHealth();
  const update = useUpdate().data;
  const providers = useProviders().data ?? [];
  const client = useQueryClient();

  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [applyingUpdate, setApplyingUpdate] = useState(false);

  /* 二级时间线目录交互状态：新建、重命名、归档展开、删除二次确认 */
  const [creatingFor, setCreatingFor] = useState<string | null>(null);
  const [newTlName, setNewTlName] = useState("");
  const [renamingKey, setRenamingKey] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [deletingKey, setDeletingKey] = useState<string | null>(null);
  const [showArchived, setShowArchived] = useState<Record<string, boolean>>({});
  const [busyTl, setBusyTl] = useState(false);

  const roleCond = filters.find((f) => f.dim === "role");
  const singleRole =
    roleCond && roleCond.op === "in" && roleCond.values.length === 1 && matchMode === "all" ? roleCond.values[0] : "all";
  const keyMissing = providers.some(([, status]) => status === "unconfigured" || status === "invalid");
  const connected = health.isSuccess;
  const total = stats?.total ?? 0;

  async function checkUpdateNow() {
    if (checkingUpdate) return;
    setCheckingUpdate(true);
    try {
      const status = await api.checkUpdate();
      client.setQueryData(qk.update, status);
      if (status.state === "available") {
        toast(`发现新版本 v${status.latest ?? ""}，点击「可更新」即可一键升级`);
      } else if (status.state === "offline") {
        toast("无法连接 GitHub Releases，请检查网络后重试");
      } else if (status.state === "applied") {
        toast(`已更新至 v${status.latest ?? ""}，重启服务后生效`);
      } else {
        toast(`当前已是最新版本 v${status.current}`);
      }
    } catch (error) {
      toast(`检查更新失败：${errorText(error)}`);
    } finally {
      setCheckingUpdate(false);
    }
  }

  async function applyUpdate() {
    if (applyingUpdate) return;
    setApplyingUpdate(true);
    try {
      const status = await api.applyUpdate();
      client.setQueryData(qk.update, status);
      toast("已从 GitHub Release 校验 SHA-256 并替换二进制，重启后生效");
    } catch (error) {
      toast(`更新失败：${errorText(error)}`);
    } finally {
      setApplyingUpdate(false);
    }
  }

  function startCreateTimeline(pid: string) {
    if (!(expandedProjects[pid] ?? projectId === pid)) {
      toggleProjectExpand(pid);
    }
    setCreatingFor(pid);
    setNewTlName("");
    setRenamingKey(null);
    setDeletingKey(null);
  }

  async function submitCreateTimeline(pid: string) {
    const name = newTlName.trim();
    if (!name) {
      toast("请输入时间线名称");
      return;
    }
    if (busyTl) return;
    setBusyTl(true);
    try {
      const created = await api.createTimeline(pid, name);
      setCreatingFor(null);
      setNewTlName("");
      refreshProject(pid);
      selectTimeline(pid, created.id);
      toast(`已新建时间线「${created.name}」`);
    } catch (error) {
      toast(`新建时间线失败：${errorText(error)}`);
    } finally {
      setBusyTl(false);
    }
  }

  async function submitRenameTimeline(pid: string, tl: ProjectTimeline) {
    const next = renameDraft.trim();
    if (!next) {
      toast("时间线名称不能为空");
      return;
    }
    if (next === tl.name) {
      setRenamingKey(null);
      return;
    }
    if (busyTl) return;
    setBusyTl(true);
    try {
      await api.updateTimeline(pid, tl.id, { name: next });
      setRenamingKey(null);
      refreshProject(pid);
      toast(`已重命名为「${next}」`);
    } catch (error) {
      toast(`重命名失败：${errorText(error)}`);
    } finally {
      setBusyTl(false);
    }
  }

  async function toggleArchiveTimeline(pid: string, tl: ProjectTimeline) {
    if (busyTl) return;
    setBusyTl(true);
    const nextArchived = !tl.archived;
    try {
      await api.updateTimeline(pid, tl.id, { archived: nextArchived });
      refreshProject(pid);
      toast(nextArchived ? `已归档时间线「${tl.name}」` : `已恢复时间线「${tl.name}」`);
    } catch (error) {
      toast(`操作失败：${errorText(error)}`);
    } finally {
      setBusyTl(false);
    }
  }

  async function confirmDeleteTimeline(p: ProjectSnapshot, tl: ProjectTimeline, allTimelines: ProjectTimeline[]) {
    if (busyTl) return;
    const pid = p.manifest.project_id;
    setBusyTl(true);
    try {
      await api.deleteTimeline(pid, tl.id);
      setDeletingKey(null);
      const remaining = allTimelines.filter((item) => item.id !== tl.id);
      if (projectId === pid && useStore.getState().timelineId === tl.id) {
        const fallback = remaining.find((item) => !item.archived) ?? remaining[0];
        if (fallback) selectTimeline(pid, fallback.id);
        else openProject(pid, null, undefined, null);
      }
      refreshProject(pid);
      toast(`已删除时间线「${tl.name}」`);
    } catch (error) {
      toast(`删除时间线失败：${errorText(error)}`);
    } finally {
      setBusyTl(false);
    }
  }

  function renderTimelineItem(
    p: ProjectSnapshot,
    tl: ProjectTimeline,
    allTimelines: ProjectTimeline[],
    activeTlId: string | null,
  ) {
    const pid = p.manifest.project_id;
    const itemKey = `${pid}/${tl.id}`;
    const tlCps = p.manifest.checkpoints.filter((c) => cpTimelineId(c) === tl.id);
    const latest = tlCps[0];
    const badge = latest ? cpCode(latest, tlCps) : "0";
    const hasUnread = p.unread_checkpoint_id != null && tlCps.some((c) => c.id === p.unread_checkpoint_id);
    const isSelected = view === "project" && projectId === pid && activeTlId === tl.id;

    if (renamingKey === itemKey) {
      return (
        <div key={tl.id} className="tl-inline-row" onClick={(e) => e.stopPropagation()}>
          <input
            autoFocus
            type="text"
            className="tl-inline-input"
            value={renameDraft}
            disabled={busyTl}
            onChange={(e) => setRenameDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void submitRenameTimeline(pid, tl);
              } else if (e.key === "Escape") {
                e.stopPropagation();
                setRenamingKey(null);
              }
            }}
          />
          <button
            type="button"
            className="tl-act-btn ok"
            disabled={busyTl}
            title="保存 (Enter)"
            onClick={() => void submitRenameTimeline(pid, tl)}
          >
            <Check className="lu-xs" />
          </button>
          <button
            type="button"
            className="tl-act-btn"
            disabled={busyTl}
            title="取消 (Esc)"
            onClick={() => setRenamingKey(null)}
          >
            <X className="lu-xs" />
          </button>
        </div>
      );
    }

    if (deletingKey === itemKey) {
      return (
        <div key={tl.id} className="tl-confirm-row" onClick={(e) => e.stopPropagation()}>
          <span className="tl-confirm-text" title={`确定删除「${tl.name}」及其 ${tlCps.length} 个阶段节点与批注？`}>
            删「{tl.name}」({tlCps.length})？
          </span>
          <span style={{ display: "inline-flex", gap: 3, flexShrink: 0 }}>
            <button
              type="button"
              className="tl-confirm-btn danger"
              disabled={busyTl}
              onClick={() => void confirmDeleteTimeline(p, tl, allTimelines)}
            >
              删除
            </button>
            <button type="button" className="tl-confirm-btn" disabled={busyTl} onClick={() => setDeletingKey(null)}>
              取消
            </button>
          </span>
        </div>
      );
    }

    return (
      <div
        key={tl.id}
        className={`tl-nav-item ${isSelected ? "active" : ""} ${tl.archived ? "archived" : ""}`}
        onClick={() => selectTimeline(pid, tl.id)}
        title={`${tl.name}（${tlCps.length} 个阶段节点${tl.archived ? " · 已归档" : ""}）`}
      >
        <GitBranch className="lu-xs tl-branch-icon" />
        <span className="tl-nav-name">{tl.name}</span>
        {hasUnread ? (
          <span className="dot pulse tl-meta-slot" style={{ background: "var(--brand)" }} />
        ) : (
          <span className="tl-count mono tl-meta-slot">{badge}</span>
        )}
        <span className="tl-actions" onClick={(e) => e.stopPropagation()}>
          <button
            type="button"
            className="tl-act-btn"
            title="重命名时间线"
            onClick={() => {
              setRenameDraft(tl.name);
              setRenamingKey(itemKey);
              setDeletingKey(null);
            }}
          >
            <Pencil className="lu-xs" />
          </button>
          <button
            type="button"
            className="tl-act-btn"
            title={tl.archived ? "取消归档，恢复到活跃列表" : "归档折叠（已完成任务）"}
            onClick={() => void toggleArchiveTimeline(pid, tl)}
          >
            {tl.archived ? <ArchiveRestore className="lu-xs" /> : <Archive className="lu-xs" />}
          </button>
          <button
            type="button"
            className="tl-act-btn danger"
            title="删除时间线"
            onClick={() => {
              setDeletingKey(itemKey);
              setRenamingKey(null);
            }}
          >
            <Trash2 className="lu-xs" />
          </button>
        </span>
      </div>
    );
  }

  return (
    <aside className="sidebar">
      <div className="brand-row">
        <BrandLockup onClick={openAssets} />
        <button type="button" className="icon-btn hide-narrow" onClick={toggleTheme} title="切换明暗外观">
          {theme === "dark" ? <Sun className="lu" /> : <Moon className="lu" />}
        </button>
      </div>

      <div className="nav-section">
        <div className="sec-label">工作区</div>
        <button type="button" className={`nav-item ${view === "assets" ? "active" : ""}`} onClick={openAssets} title="资产库">
          <LayoutGrid className="lu" />
          <span className="hide-narrow">资产库</span>
          <span className="nav-count num">{total}</span>
        </button>
      </div>

      <div className="nav-section">
        <div className="sec-label">
          <span>本地项目</span>
          <button
            type="button"
            className="icon-btn"
            style={{ width: 18, height: 18, borderRadius: 4 }}
            title="索引本地项目目录 (zornu.json)"
            onClick={() => openModal("index")}
          >
            <Plus className="lu lu-sm" />
          </button>
        </div>
        <div className="nav-list">
          {projects.map((p) => {
            const pid = p.manifest.project_id;
            const Icon = PROJECT_ICON[p.manifest.project_type];
            const activeProj = view === "project" && projectId === pid;
            const expanded = expandedProjects[pid] ?? activeProj;
            const allTimelines = timelinesFor(p.manifest);
            const resolvedActiveTl = activeProj
              ? resolveActiveTimeline(p.manifest, timelineId, lastTimelineByProject)
              : null;
            const activeTimelines = allTimelines.filter((t) => !t.archived);
            const archivedTimelines = allTimelines.filter((t) => t.archived);
            const archivedOpen = showArchived[pid] ?? Boolean(resolvedActiveTl?.archived);

            return (
              <div key={pid} className="proj-nav-group">
                <div
                  role="button"
                  tabIndex={0}
                  className={`nav-item proj-nav-item ${activeProj ? "active" : ""}`}
                  onClick={() => {
                    if (activeProj) {
                      toggleProjectExpand(pid);
                    } else {
                      openProject(pid);
                    }
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      if (activeProj) toggleProjectExpand(pid);
                      else openProject(pid);
                    }
                  }}
                  title={`${p.manifest.name} (${p.workspace_dir}) · 点击展开/收起时间线`}
                >
                  <span
                    className="proj-chevron hide-narrow"
                    onClick={(e) => {
                      e.stopPropagation();
                      toggleProjectExpand(pid);
                    }}
                  >
                    {expanded ? <ChevronDown className="lu-xs" /> : <ChevronRight className="lu-xs" />}
                  </span>
                  <Icon className="lu" />
                  <span className="hide-narrow" style={{ flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {p.manifest.name}
                  </span>
                  {p.unread_checkpoint_id ? (
                    <span className="dot pulse proj-status-slot" style={{ background: "var(--brand)" }} />
                  ) : p.dir_status === "missing" ? (
                    <span className="dot warn proj-status-slot" title="项目目录离线" />
                  ) : (
                    <span className="nav-count mono hide-narrow proj-status-slot">{activeTimelines.length}</span>
                  )}
                  <button
                    type="button"
                    className="proj-add-tl-btn hide-narrow"
                    title="在此项目下新建任务时间线"
                    onClick={(e) => {
                      e.stopPropagation();
                      startCreateTimeline(pid);
                    }}
                  >
                    <Plus className="lu-xs" />
                  </button>
                </div>

                {expanded && (
                  <div className="proj-tl-tree hide-narrow">
                    {creatingFor === pid && (
                      <div className="tl-inline-row" onClick={(e) => e.stopPropagation()}>
                        <input
                          autoFocus
                          type="text"
                          className="tl-inline-input"
                          placeholder="新时间线名称（回车创建）…"
                          value={newTlName}
                          disabled={busyTl}
                          onChange={(e) => setNewTlName(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              void submitCreateTimeline(pid);
                            } else if (e.key === "Escape") {
                              e.stopPropagation();
                              setCreatingFor(null);
                            }
                          }}
                        />
                        <button
                          type="button"
                          className="tl-act-btn ok"
                          disabled={busyTl}
                          title="创建 (Enter)"
                          onClick={() => void submitCreateTimeline(pid)}
                        >
                          <Check className="lu-xs" />
                        </button>
                        <button
                          type="button"
                          className="tl-act-btn"
                          disabled={busyTl}
                          title="取消 (Esc)"
                          onClick={() => setCreatingFor(null)}
                        >
                          <X className="lu-xs" />
                        </button>
                      </div>
                    )}

                    {activeTimelines.map((tl) =>
                      renderTimelineItem(p, tl, allTimelines, resolvedActiveTl?.id ?? null),
                    )}

                    {activeTimelines.length === 0 && creatingFor !== pid && (
                      <button
                        type="button"
                        className="tl-empty-add"
                        onClick={() => startCreateTimeline(pid)}
                      >
                        <Plus className="lu-xs" />
                        <span>新建第一条时间线</span>
                      </button>
                    )}

                    {archivedTimelines.length > 0 && (
                      <div className="tl-archived-group">
                        <button
                          type="button"
                          className="tl-archived-toggle"
                          onClick={() => setShowArchived((prev) => ({ ...prev, [pid]: !archivedOpen }))}
                        >
                          {archivedOpen ? <ChevronDown className="lu-xs" /> : <ChevronRight className="lu-xs" />}
                          <Archive className="lu-xs" />
                          <span>已归档 ({archivedTimelines.length})</span>
                        </button>
                        {archivedOpen &&
                          archivedTimelines.map((tl) =>
                            renderTimelineItem(p, tl, allTimelines, resolvedActiveTl?.id ?? null),
                          )}
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
          {!projects.length && (
            <button type="button" className="nav-item" onClick={() => openModal("index")} title="索引第一个项目目录">
              <Plus className="lu" />
              <span className="hide-narrow" style={{ color: "var(--ink-3)" }}>
                索引第一个项目目录
              </span>
            </button>
          )}
        </div>
      </div>

      {view === "assets" && (
        <div className="nav-section">
          <div className="sec-label">角色类型</div>
          <button type="button" className={`nav-item ${singleRole === "all" ? "active" : ""}`} onClick={() => setRole(null)} title="全部资产">
            <Shapes className="lu" />
            <span className="hide-narrow">全部资产</span>
            <span className="nav-count num">{total}</span>
          </button>
          {ROLES.map((role) => {
            const Icon = ROLE_META[role].icon;
            return (
              <button
                key={role}
                type="button"
                className={`nav-item ${singleRole === role ? "active" : ""}`}
                onClick={() => setRole(role)}
                title={ROLE_META[role].label}
              >
                <Icon className="lu" />
                <span className="hide-narrow">{ROLE_META[role].label}</span>
                <span className="nav-count num">{stats?.by_role[role] ?? 0}</span>
              </button>
            );
          })}
        </div>
      )}

      <div className="sidebar-foot">
        <button type="button" className="nav-item" onClick={() => openModal("keys")} title="API 密钥">
          <KeyRound className="lu" />
          <span className="hide-narrow">API 密钥</span>
          {keyMissing && <span className="dot warn" />}
        </button>
        <button type="button" className="nav-item" onClick={() => openModal("settings")} title="系统设置">
          <Settings className="lu" />
          <span className="hide-narrow">系统设置</span>
        </button>
        <div className="agent-status-card" title={connected ? "MCP 服务已连接：zornu mcp (stdio) 或 /mcp (HTTP)" : "等待本机服务"}>
          <div className="agent-status-main">
            <span className="agent-mascot-wrap">
              <Mascot size={22} />
            </span>
            <span className="hide-narrow">{connected ? "MCP 服务已连接" : "本机服务未连接"}</span>
          </div>
          <span className={`dot ${connected ? "ok pulse" : "warn"}`} />
        </div>
        <div className="sidebar-version-row">
          <span className="mono hide-narrow">v{health.data?.version ?? "—"}</span>
          {update?.state === "applied" ? (
            <span className="pill ok sidebar-update-pill" title={`已更新 v${update.latest ?? ""} · 重启生效`}>
              <span className="dot ok" />
              <span className="hide-narrow">已更新 v{update.latest} · 重启生效</span>
            </span>
          ) : update?.state === "available" ? (
            <button
              type="button"
              className="pill info sidebar-update-pill"
              disabled={applyingUpdate}
              onClick={() => void applyUpdate()}
              title={`发现新版本 v${update.latest ?? ""} · 点击从 GitHub Releases 下载并升级`}
            >
              <RefreshCw className={`lu-xs ${applyingUpdate ? "spin" : ""}`} />
              <span className="hide-narrow">{applyingUpdate ? "正在升级…" : `可更新 v${update.latest}`}</span>
            </button>
          ) : (
            <button
              type="button"
              className="sidebar-check-btn"
              disabled={checkingUpdate || !connected}
              onClick={() => void checkUpdateNow()}
              title={`当前 v${health.data?.version ?? "—"} · 点击实时检查 GitHub Releases 更新`}
            >
              <RefreshCw className={`lu-xs ${checkingUpdate ? "spin" : ""}`} />
              <span className="hide-narrow">{checkingUpdate ? "检查中…" : "检查更新"}</span>
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}
