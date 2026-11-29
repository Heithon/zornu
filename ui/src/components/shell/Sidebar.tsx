import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Clapperboard, Film, Gamepad2, KeyRound, LayoutGrid, Moon, Plus, RefreshCw, Settings, Shapes, Sun } from "lucide-react";
import { api } from "../../api/client";
import { qk, useHealth, useProjects, useProviders, useStats, useUpdate } from "../../api/queries";
import { errorText } from "../../lib/format";
import { ROLE_META, ROLES } from "../../lib/meta";
import { useStore } from "../../store";
import type { ProjectType } from "../../types/generated";
import { BrandLockup, Mascot } from "../brand";

export const PROJECT_ICON: Record<ProjectType, typeof Film> = { video: Film, game: Gamepad2, hybrid: Clapperboard };

const ALL_STATS = {};

export function Sidebar() {
  const view = useStore((s) => s.view);
  const projectId = useStore((s) => s.projectId);
  const theme = useStore((s) => s.theme);
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const { openAssets, openProject, setRole, toggleTheme, openModal, toast } = useStore.getState();
  const stats = useStats(ALL_STATS).data;
  const projects = useProjects().data ?? [];
  const health = useHealth();
  const update = useUpdate().data;
  const providers = useProviders().data ?? [];
  const client = useQueryClient();
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [applyingUpdate, setApplyingUpdate] = useState(false);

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
        <button type="button" className={`nav-item ${view === "assets" ? "active" : ""}`} onClick={openAssets}>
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
        <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
          {projects.map((p) => {
            const Icon = PROJECT_ICON[p.manifest.project_type];
            const active = view === "project" && projectId === p.manifest.project_id;
            const latest = p.manifest.checkpoints[0];
            const code = latest ? (latest.code ?? `#${String(p.manifest.checkpoints.length).padStart(2, "0")}`) : "—";
            return (
              <button
                key={p.manifest.project_id}
                type="button"
                className={`nav-item ${active ? "active" : ""}`}
                onClick={() => openProject(p.manifest.project_id)}
                title={p.workspace_dir}
              >
                <Icon className="lu" />
                <span className="hide-narrow" style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {p.manifest.name}
                </span>
                {p.unread_checkpoint_id ? (
                  <span className="dot pulse" style={{ marginLeft: "auto", background: "var(--brand)" }} />
                ) : p.dir_status === "missing" ? (
                  <span className="dot warn" style={{ marginLeft: "auto" }} title="项目目录离线" />
                ) : (
                  <span className="nav-count mono hide-narrow">{code}</span>
                )}
              </button>
            );
          })}
          {!projects.length && (
            <button type="button" className="nav-item" onClick={() => openModal("index")}>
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
          <button type="button" className={`nav-item ${singleRole === "all" ? "active" : ""}`} onClick={() => setRole(null)}>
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
        <button type="button" className="nav-item" onClick={() => openModal("keys")}>
          <KeyRound className="lu" />
          <span className="hide-narrow">API 密钥</span>
          {keyMissing && <span className="dot warn" style={{ marginLeft: "auto" }} />}
        </button>
        <button type="button" className="nav-item" onClick={() => openModal("settings")}>
          <Settings className="lu" />
          <span className="hide-narrow">系统设置</span>
        </button>
        <div className="agent-status-card" title={connected ? "MCP: zornu mcp (stdio) 或 /mcp (HTTP)" : "等待本机服务"}>
          <div style={{ display: "flex", alignItems: "center", gap: 7, fontWeight: 550 }}>
            <span style={{ display: "inline-flex", width: 22, height: 22 }}>
              <Mascot size={22} />
            </span>
            <span>{connected ? "MCP 服务已连接" : "本机服务未连接"}</span>
          </div>
          <span className={`dot ${connected ? "ok pulse" : "warn"}`} />
        </div>
        <div
          className="hide-narrow"
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "2px 8px 0",
            fontSize: 11,
            color: "var(--ink-3)",
          }}
        >
          <span className="mono">v{health.data?.version ?? "—"}</span>
          {update?.state === "applied" ? (
            <span className="pill ok">已更新 v{update.latest} · 重启生效</span>
          ) : update?.state === "available" ? (
            <button
              type="button"
              className="pill info"
              disabled={applyingUpdate}
              onClick={() => void applyUpdate()}
              title="从 GitHub Releases 下载并替换单文件二进制"
            >
              {applyingUpdate ? "正在升级…" : `可更新 v${update.latest}`}
            </button>
          ) : (
            <button
              type="button"
              className="btn-ghost"
              disabled={checkingUpdate || !connected}
              onClick={() => void checkUpdateNow()}
              title="实时连接 GitHub Releases 检查是否有新版本"
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 4,
                padding: "2px 6px",
                borderRadius: 5,
                border: "none",
                background: "transparent",
                color: "var(--ink-3)",
                fontSize: 11,
                cursor: checkingUpdate || !connected ? "default" : "pointer",
              }}
            >
              <RefreshCw
                style={{
                  width: 11,
                  height: 11,
                  animation: checkingUpdate ? "spin 0.9s linear infinite" : undefined,
                }}
              />
              <span>{checkingUpdate ? "检查中…" : "检查更新"}</span>
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}
