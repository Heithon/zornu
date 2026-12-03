import { useQueryClient } from "@tanstack/react-query";
import {
  AppWindow,
  ArrowUpFromLine,
  Check,
  Copy,
  ExternalLink,
  FolderOpen,
  KeyRound,
  LayoutGrid,
  Monitor,
  Moon,
  Plus,
  Power,
  Rows3,
  Search,
  Send,
  Settings,
  Terminal,
  Upload,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { ApiError, api } from "../../api/client";
import {
  qk,
  useDesktopSettings,
  useInfiniteSearch,
  useProjects,
  useProviders,
  useRefreshProject,
  useSearch,
} from "../../api/queries";
import { anchorLabel, cpCode, errorText, itemLocation } from "../../lib/format";
import { FORM_META, ROLE_META, ROLES, shapeOf, uidOf } from "../../lib/meta";
import { useStore } from "../../store";
import type { AssetRole, DesktopSettingsPatch, ProjectType, SystemPathTarget } from "../../types/generated";
import { useBoard } from "../board";
import { AssetThumb, Modal, Seg, copyText } from "../common";
import { entryKey } from "../shell/StageHeader";
import { PROJECT_ICON } from "../shell/Sidebar";
import { AssetDetailModal } from "./AssetDetailModal";
import { ImportWizard } from "./ImportWizard";

function DialogTop({ icon: Icon, title, sub }: { icon: LucideIcon; title: string; sub?: string }) {
  const close = useStore((s) => s.closeModal);
  return (
    <div className="dlg-top">
      <div style={{ minWidth: 0 }}>
        <div className="dlg-title">
          <Icon className="lu" />
          <span>{title}</span>
        </div>
        {sub && (
          <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)", marginTop: 2 }}>
            {sub}
          </div>
        )}
      </div>
      <button type="button" className="icon-btn" onClick={close}>
        <X className="lu" />
      </button>
    </div>
  );
}

const fieldLabel = { fontSize: 11, color: "var(--ink-3)", marginBottom: 5 } as const;

const STATUS = {
  unconfigured: ["warn", "未配置"],
  invalid: ["warn", "验证失败"],
  configured: ["ok", "已配置"],
  verified: ["ok", "已验证"],
} as const;

/** API 密钥：列出服务状态，录入在本机隔离表单中完成，密钥只进系统密钥库。 */
function KeysBody() {
  const providers = useProviders();
  const toast = useStore((s) => s.toast);
  async function prompt(provider: string, name: string) {
    try {
      const event = await api.promptCredential(provider);
      useStore.getState().setCredentialUrl(event.url);
      toast(`已打开「${name}」本机录入表单`);
    } catch (error) {
      toast(`无法发起录入：${errorText(error)}`);
    }
  }
  const list = providers.data ?? [];
  return (
    <>
      <DialogTop icon={KeyRound} title="API 密钥管理" sub="密钥仅保存在操作系统密钥库，数据库、日志与 Agent 上下文零明文" />
      <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
        {list.map(([definition, status]) => {
          const [tone, label] = STATUS[status];
          return (
            <div
              key={definition.provider}
              style={{
                padding: "9px 12px",
                borderRadius: 8,
                background: "var(--well)",
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                fontSize: 12,
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 540, minWidth: 0 }}>
                <span className={`dot ${tone}`} />
                <span>{definition.display_name}</span>
                <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)" }}>
                  {definition.provider}
                </span>
              </div>
              {tone === "ok" ? (
                <button type="button" className="pill ok" onClick={() => void prompt(definition.provider, definition.display_name)}>
                  {label} · 更换
                </button>
              ) : (
                <button type="button" className="btn btn-primary btn-sm" onClick={() => void prompt(definition.provider, definition.display_name)}>
                  {status === "invalid" ? "重新填写" : "填写密钥"}
                </button>
              )}
            </div>
          );
        })}
        {providers.isSuccess && !list.length && (
          <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
            尚未登记凭据服务。Agent 通过 zornu_connector_call（cred_define）或导入含密钥脚本时会自动登记。
          </div>
        )}
        {providers.isError && <div className="code-block mono">读取失败：{providers.error.message}</div>}
      </div>
    </>
  );
}

/** 生成发给 Agent 的无损结构化修改说明：完整保留原帧/标注双图绝对路径与精确 FeedbackAnchor JSON。 */
function FeedbackBody() {
  const board = useBoard();
  const { closeModal, toast } = useStore.getState();
  const refresh = useRefreshProject();
  if (!board?.cp) {
    return <DialogTop icon={Send} title="阶段修改说明" />;
  }
  const { project, timeline, cps, cp, anns } = board;
  const code = cpCode(cp, cps);
  const open = anns.filter((a) => a.status === "open");
  const resolvedCount = anns.filter((a) => a.status === "resolved").length;
  const drafts = anns.filter((a) => a.draft);
  const lines = open.length
    ? [
        `请根据以下针对项目 ${project.workspace_dir}（时间线「${timeline.name}」，阶段 ${code}：${cp.title}）的批注修改对应内容。完成后调用 zornu_project_push（timeline="${timeline.name}"）提交新阶段成果并告知推送的时间线，再以 zornu_project_pull_feedback（checkpoint_id=${cp.id}，mark_resolved=true）归档：`,
        "",
        ...open.flatMap((a) => {
          const item = cp.items.find((i) => i.id === a.itemId);
          const raw = a.record?.raw_snapshot_path;
          const marked = a.record?.marked_snapshot_path;
          const shots = [
            ...(raw ? [`原帧截图: ${raw}`] : []),
            ...(marked ? [`标注截图: ${marked}`] : []),
          ].join(" | ");
          return [
            `[#${a.seq}] 文件: ${item ? itemLocation(item) : a.itemId} (${item?.title ?? ""})`,
            `    位置摘要: ${anchorLabel(a.anchor)}`,
            `    精确锚点: ${JSON.stringify(a.anchor)}`,
            ...(shots ? [`    对比双图: ${shots}`] : []),
            `    修改要求: ${a.note || "请按标记位置检查调整"}`,
          ];
        }),
      ]
    : [`# 项目：${project.manifest.name} (${project.workspace_dir})`, `# 阶段：${code} ${cp.title}`, "当前暂无待处理批注。"];
  const text = lines.join("\n");

  const activeCp = cp;
  async function setAll(nextStatus: "open" | "resolved") {
    try {
      await api.setCheckpointFeedbackStatus(project.manifest.project_id, activeCp.id, nextStatus);
      refresh(project.manifest.project_id);
      if (nextStatus === "resolved") closeModal();
      toast(nextStatus === "resolved" ? `已将 ${code} 的批注标为已解决` : `已将 ${code} 的批注重新标为待处理`);
    } catch (error) {
      toast(`操作失败：${errorText(error)}`);
    }
  }

  return (
    <>
      <DialogTop icon={Send} title={`${code} 阶段修改说明`} />
      <div style={{ fontSize: 11.5, color: "var(--ink-2)", marginBottom: 10, lineHeight: 1.5 }}>
        原帧与标注合成双图已保存至项目 <span className="mono">.zornu/feedback/</span> 目录，导出文本完整保留四位小数坐标、画笔轨迹与三维法线锚点。
        {drafts.length > 0 && <span style={{ color: "var(--warn)" }}> 另有 {drafts.length} 条草稿尚未提交，不包含在内。</span>}
      </div>
      <div className="code-block mono" style={{ maxHeight: 240, overflowY: "auto", marginBottom: 14 }}>
        {text}
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
          共 {open.length} 条待处理批注{resolvedCount > 0 ? `（另有 ${resolvedCount} 条已解决）` : ""}
        </span>
        <div style={{ display: "flex", gap: 8 }}>
          {open.length > 0 ? (
            <button type="button" className="btn btn-soft btn-sm" onClick={() => void setAll("resolved")}>
              <Check className="lu lu-sm" />
              <span>标为已解决</span>
            </button>
          ) : resolvedCount > 0 ? (
            <button type="button" className="btn btn-soft btn-sm" onClick={() => void setAll("open")}>
              <span>标为待处理</span>
            </button>
          ) : null}
          <button type="button" className="btn btn-primary btn-sm" onClick={() => void copyText(text, "已复制修改说明至剪贴板")}>
            <Copy className="lu lu-sm" />
            <span>复制内容</span>
          </button>
        </div>
      </div>
    </>
  );
}

/** 项目内搜索添加资产面板：走后端 FTS5 与无限分页，不受固定条数上限截断。 */
function PickerBody() {
  const projectId = useStore((s) => s.projectId);
  const { closeModal, toast } = useStore.getState();
  const projects = useProjects().data ?? [];
  const refresh = useRefreshProject();
  const [q, setQ] = useState("");
  const [role, setRole] = useState<AssetRole | "all">("all");
  const base = useMemo(
    () => ({
      ...(q.trim() ? { query: q.trim() } : {}),
      ...(role === "all" ? {} : { role }),
    }),
    [q, role],
  );
  const search = useInfiniteSearch(base, 80);
  const matched = useMemo(() => search.data?.pages.flat() ?? [], [search.data]);

  const project = projects.find((p) => p.manifest.project_id === projectId);
  if (!project) return <DialogTop icon={Plus} title="添加资产" />;
  const id = project.manifest.project_id;
  const pending = project.manifest.assets.filter((a) => a.state === "pending").length;

  async function toggle(uid: string, name: string, state: "pending" | "copied" | undefined) {
    try {
      if (!state) await api.stage(id, { uid: uid as `${string}@${string}`, note: "用户在项目面板选入，待 Agent 确认需求后物理复制" });
      else if (state === "pending") await api.unstage(id, uid);
      refresh(id);
      if (!state) toast(`已将「${name}」加入待复制清单`);
    } catch (error) {
      toast(`写入 zornu.json 失败：${errorText(error)}`);
    }
  }

  return (
    <>
      <DialogTop
        icon={Plus}
        title={`添加资产至《${project.manifest.name}》`}
        sub={`写入 ${project.workspace_dir}/zornu.json 待复制清单，由 Agent 确认目录后物理复制`}
      />
      <div className="pap-toolbar">
        <label className="search-bar" style={{ width: "100%" }}>
          <Search className="lu" />
          <input autoFocus placeholder="搜索资产名称、标签、格式或说明…" value={q} onChange={(e) => setQ(e.target.value)} />
        </label>
        <div className="pap-roles">
          {(["all", ...ROLES] as const).map((r) => (
            <button key={r} type="button" className={`pap-role-chip ${role === r ? "on" : ""}`} onClick={() => setRole(r)}>
              {r === "all" ? "全部" : ROLE_META[r].label}
            </button>
          ))}
        </div>
      </div>
      <div className="pap-list">
        {matched.map((a) => {
          const uid = uidOf(a);
          const state = project.manifest.assets.find((r) => r.uid === uid)?.state;
          return (
            <div key={uid} className={`pap-row ${state === "pending" ? "staged" : ""}`}>
              <div className="pap-thumb">
                <AssetThumb uid={uid} shape={shapeOf(a)} p={0.4} />
              </div>
              <div style={{ flex: 1, minWidth: 0 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <span style={{ fontSize: 12.5, fontWeight: 580, color: "var(--ink)" }}>{a.name}</span>
                  <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)" }}>
                    v{a.version}
                  </span>
                  <span className="pill neutral" style={{ height: 18, padding: "0 5px", fontSize: 10 }}>
                    {ROLE_META[a.role].label} · {FORM_META[a.form].label}
                  </span>
                </div>
                <div style={{ fontSize: 11, color: "var(--ink-2)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis", marginTop: 2 }}>
                  {a.summary}
                </div>
              </div>
              {!state ? (
                <button type="button" className="btn btn-primary btn-sm" style={{ flexShrink: 0 }} onClick={() => void toggle(uid, a.name, state)}>
                  <Plus className="lu lu-sm" />
                  <span>加入</span>
                </button>
              ) : state === "pending" ? (
                <button
                  type="button"
                  className="btn btn-soft btn-sm"
                  style={{ flexShrink: 0 }}
                  title="点击从待复制清单移出"
                  onClick={() => void toggle(uid, a.name, state)}
                >
                  <Check className="lu lu-sm" />
                  <span>待复制 · 移出</span>
                </button>
              ) : (
                <span className="pill ok" style={{ flexShrink: 0 }}>
                  已在目录中
                </span>
              )}
            </div>
          );
        })}
        {search.hasNextPage && (
          <div style={{ display: "flex", justifyContent: "center", padding: "8px 0" }}>
            <button
              type="button"
              className="btn btn-soft btn-sm mono"
              disabled={search.isFetchingNextPage}
              onClick={() => void search.fetchNextPage()}
            >
              {search.isFetchingNextPage ? "加载中…" : "加载更多"}
            </button>
          </div>
        )}
        {!matched.length && !search.isPending && (
          <div style={{ padding: "28px 12px", textAlign: "center", color: "var(--ink-3)" }}>未找到匹配资产</div>
        )}
      </div>
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          marginTop: 12,
          paddingTop: 10,
          boxShadow: "inset 0 1px 0 var(--hairline)",
        }}
      >
        <span style={{ fontSize: 11.5, color: "var(--ink-3)" }}>
          当前项目共关联 {project.manifest.assets.length} 项资产（{pending} 项待 Agent 复制）
        </span>
        <button type="button" className="btn btn-primary btn-sm" onClick={closeModal}>
          完成
        </button>
      </div>
    </>
  );
}

/** 索引本地项目目录：创建或读取 zornu.json 并纳入多项目监听。 */
function IndexBody() {
  const { closeModal, openProject, toast } = useStore.getState();
  const refresh = useRefreshProject();
  const [dir, setDir] = useState("");
  const [name, setName] = useState("");
  const [type, setType] = useState<ProjectType>("video");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function submit() {
    setBusy(true);
    setError(null);
    try {
      const snapshot = await api.indexProject({
        project_dir: dir.trim(),
        ...(name.trim() ? { name: name.trim() } : {}),
        project_type: type,
      });
      refresh(snapshot.manifest.project_id);
      closeModal();
      openProject(snapshot.manifest.project_id);
      toast(`已索引 ${snapshot.workspace_dir}/zornu.json`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <DialogTop icon={FolderOpen} title="索引本地项目目录" sub="已有 zornu.json 时只读解析，不会执行其中的任何入口命令" />
      <div style={{ display: "flex", flexDirection: "column", gap: 12, marginBottom: 16 }}>
        <div>
          <div style={fieldLabel}>项目目录（本机绝对路径）</div>
          <input
            autoFocus
            className="text-field mono"
            placeholder="D:/Projects/rain-robot-film"
            value={dir}
            onChange={(e) => setDir(e.target.value)}
          />
        </div>
        <div>
          <div style={fieldLabel}>项目名称（新建清单时使用，可留空）</div>
          <input className="text-field" placeholder="雨夜机器人与漂移短片" value={name} onChange={(e) => setName(e.target.value)} />
        </div>
        <div>
          <div style={fieldLabel}>项目类型</div>
          <Seg
            value={type}
            options={[
              ["video", "视频短片"],
              ["game", "交互游戏"],
              ["hybrid", "混合项目"],
            ]}
            onChange={setType}
          />
        </div>
      </div>
      {error && (
        <div className="code-block mono" style={{ color: "var(--danger)", marginBottom: 12 }}>
          {error}
        </div>
      )}
      <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
        <button type="button" className="btn btn-soft btn-sm" onClick={closeModal}>
          取消
        </button>
        <button type="button" className="btn btn-primary btn-sm" disabled={busy || !dir.trim()} onClick={() => void submit()}>
          {busy ? "索引中…" : "索引项目"}
        </button>
      </div>
    </>
  );
}

/** command 入口启动前的明文确认：发送确认时的完整入口快照，若期间 zornu.json 被修改则由服务端拒绝执行。 */
export function CommandConfirm() {
  const confirm = useStore((s) => s.confirm);
  const { setConfirm, setRunning, toast } = useStore.getState();
  const refresh = useRefreshProject();
  async function run() {
    if (!confirm) return;
    try {
      const receipt = await api.launch(confirm.projectId, confirm.entry.id, {
        workspace_dir: confirm.workspaceDir,
        entry: confirm.entry,
      });
      setRunning(entryKey(confirm.projectId, confirm.entry.id), receipt.state === "running");
      toast(`已启动「${confirm.entry.label}」${confirm.entry.url ? ` · ${confirm.entry.url}` : ""}`);
      setConfirm(null);
    } catch (error) {
      if (error instanceof ApiError && error.status === 409) {
        refresh(confirm.projectId);
        setConfirm(null);
        toast("项目入口命令在确认期间已变更，已刷新配置，请重新核对后再运行");
        return;
      }
      toast(`启动失败：${errorText(error)}`);
    }
  }
  return (
    <div className={`modal ${confirm ? "on" : ""}`}>
      <div className="modal-scrim" onClick={() => setConfirm(null)} />
      <div className="dialog" style={{ width: 520 }}>
        {confirm && (
          <>
            <div className="dlg-top">
              <span className="dlg-title">
                <Terminal className="lu" />
                <span>确认运行项目入口</span>
              </span>
              <button type="button" className="icon-btn" onClick={() => setConfirm(null)}>
                <X className="lu" />
              </button>
            </div>
            <div style={{ fontSize: 11.5, color: "var(--ink-2)", marginBottom: 10, lineHeight: 1.5 }}>
              「{confirm.entry.label}」来自项目的 zornu.json。ZORNU 不会自动执行外部命令，请核对以下内容后再运行：
            </div>
            <div className="code-block mono" style={{ marginBottom: 14 }}>
              {`$ ${confirm.entry.command}\n# 工作目录: ${confirm.workspaceDir}${confirm.entry.url ? `\n# 预览地址: ${confirm.entry.url}` : ""}`}
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
              <button type="button" className="btn btn-soft btn-sm" onClick={() => setConfirm(null)}>
                取消
              </button>
              <button type="button" className="btn btn-primary btn-sm" onClick={() => void run()}>
                运行
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

interface SpotItem {
  label: string;
  icon: LucideIcon;
  meta: string;
  run: () => void;
}

function SpotlightBody() {
  const [q, setQ] = useState("");
  const [index, setIndex] = useState(0);
  const view = useStore((s) => s.view);
  const layout = useStore((s) => s.layout);
  const projectId = useStore((s) => s.projectId);
  const s = useStore.getState();
  const client = useQueryClient();
  const matchedAssets = useSearch({ ...(q.trim() ? { query: q.trim() } : {}), limit: 8 }).data ?? [];
  const projects = useProjects().data ?? [];
  const list = useRef<HTMLDivElement>(null);
  const current = projects.find((p) => p.manifest.project_id === projectId);

  const items = useMemo((): SpotItem[] => {
    const text = q.trim().toLowerCase();
    const assets = matchedAssets.slice(0, 6).map((a) => ({
      label: a.name,
      icon: ROLE_META[a.role].icon,
      meta: `${FORM_META[a.form].label} · ${ROLE_META[a.role].label}`,
      run: () => {
        s.openAssets();
        s.openAssetDetail(uidOf(a));
      },
    }));
    const commands: SpotItem[] = [
      {
        label: "切换网格 / 列表视图",
        icon: layout === "grid" ? Rows3 : LayoutGrid,
        meta: "视图",
        run: () => {
          s.openAssets();
          s.setLayout(layout === "grid" ? "list" : "grid");
        },
      },
      { label: "导入资产", icon: Upload, meta: "操作", run: () => s.openModal("import") },
      ...(view === "project" && current
        ? [{ label: `向《${current.manifest.name}》添加资产`, icon: Plus, meta: "当前项目", run: () => s.openModal("picker") }]
        : []),
      ...projects.map((p) => ({
        label: `打开项目：${p.manifest.name}`,
        icon: PROJECT_ICON[p.manifest.project_type],
        meta: "项目",
        run: () => s.openProject(p.manifest.project_id),
      })),
      { label: "索引本地项目目录", icon: FolderOpen, meta: "项目", run: () => s.openModal("index") },
      { label: "打开系统设置（开机自启 / 桌面快捷方式）", icon: Settings, meta: "设置", run: () => s.openModal("settings") },
      { label: "管理 API 密钥", icon: KeyRound, meta: "设置", run: () => s.openModal("keys") },
      {
        label: "检查 GitHub Release 版本更新",
        icon: ArrowUpFromLine,
        meta: "系统",
        run: () => {
          void api
            .checkUpdate()
            .then((u) => {
              client.setQueryData(qk.update, u);
              s.toast(
                u.state === "available"
                  ? `发现新版本 v${u.latest ?? ""}，可在左下角一键更新`
                  : u.state === "offline"
                    ? "无法连接 GitHub Releases，请检查网络后重试"
                    : `当前已是最新版本 v${u.current}`,
              );
            })
            .catch((e) => s.toast(`检查更新失败：${errorText(e)}`));
        },
      },
      { label: "切换浅色 / 深色外观", icon: Moon, meta: "外观", run: s.toggleTheme },
    ].filter((c) => !text || c.label.toLowerCase().includes(text));
    return [...assets, ...commands];
  }, [q, matchedAssets, projects, layout, view, current, s, client]);

  useEffect(() => setIndex(0), [q]);
  const exec = (i: number) => {
    const item = items[i];
    s.closeModal();
    item?.run();
  };

  return (
    <>
      <div className="spot-bar">
        <Search className="lu" style={{ color: "var(--ink-3)" }} />
        <input
          autoFocus
          placeholder="跳转资产、切换视图或执行动作…"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (!items.length) return;
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setIndex((i) => (i + 1) % items.length);
            }
            if (e.key === "ArrowUp") {
              e.preventDefault();
              setIndex((i) => (i - 1 + items.length) % items.length);
            }
            if (e.key === "Enter") exec(index);
          }}
        />
        <kbd>ESC</kbd>
      </div>
      <div className="spot-results" ref={list}>
        {items.map((item, i) => (
          <button
            key={`${item.meta}-${item.label}`}
            type="button"
            className={`spot-row ${i === index ? "sel" : ""}`}
            onMouseEnter={() => setIndex(i)}
            onClick={() => exec(i)}
          >
            <item.icon className="lu lu-sm" />
            <span>{item.label}</span>
            <span className="meta">{item.meta}</span>
          </button>
        ))}
      </div>
    </>
  );
}

function SwitchRow({
  icon: Icon,
  title,
  desc,
  checked,
  disabled,
  onToggle,
}: {
  icon: LucideIcon;
  title: string;
  desc: string;
  checked: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  return (
    <div
      style={{
        padding: "10px 12px",
        borderRadius: 8,
        background: "var(--well)",
        border: "1px solid var(--line)",
        display: "flex",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 12,
      }}
    >
      <div style={{ display: "flex", alignItems: "flex-start", gap: 10, minWidth: 0 }}>
        <Icon className="lu" style={{ color: "var(--ink-2)", marginTop: 2, flexShrink: 0 }} />
        <div style={{ minWidth: 0 }}>
          <div style={{ fontSize: 12.5, fontWeight: 560, color: "var(--ink-1)" }}>{title}</div>
          <div style={{ fontSize: 11, color: "var(--ink-3)", marginTop: 2, lineHeight: 1.45 }}>{desc}</div>
        </div>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        disabled={disabled}
        onClick={onToggle}
        style={{
          width: 36,
          height: 20,
          padding: 2,
          borderRadius: 10,
          border: "1px solid",
          borderColor: checked ? "var(--brand)" : "var(--line-2)",
          background: checked ? "var(--brand)" : "var(--card)",
          display: "inline-flex",
          alignItems: "center",
          justifyContent: checked ? "flex-end" : "flex-start",
          cursor: disabled ? "default" : "pointer",
          opacity: disabled ? 0.55 : 1,
          flexShrink: 0,
          transition: "background 0.14s ease, border-color 0.14s ease",
        }}
      >
        <span
          style={{
            width: 14,
            height: 14,
            borderRadius: 7,
            background: checked ? "#FFFFFF" : "var(--ink-3)",
          }}
        />
      </button>
    </div>
  );
}

function PathInfoRow({
  label,
  value,
  actionIcon: ActionIcon,
  actionTitle,
  onAction,
}: {
  label: string;
  value: string;
  actionIcon: LucideIcon;
  actionTitle: string;
  onAction: () => void;
}) {
  return (
    <div
      style={{
        display: "flex",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 8,
        padding: "6px 10px",
        borderRadius: 6,
        background: "var(--well)",
        fontSize: 11,
      }}
    >
      <span style={{ color: "var(--ink-3)", flexShrink: 0 }}>{label}</span>
      <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
        <span
          className="mono"
          title={value}
          style={{
            color: "var(--ink-2)",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {value}
        </span>
        <button
          type="button"
          className="pencil-btn with-label"
          style={{ height: 22, padding: "0 6px", fontSize: 10.5, background: "var(--card-bg)" }}
          title={actionTitle}
          onClick={onAction}
        >
          <ActionIcon className="lu-xs" />
          <span>打开</span>
        </button>
        <button
          type="button"
          className="icon-btn"
          style={{ width: 22, height: 22, borderRadius: 5, flexShrink: 0 }}
          title="复制路径"
          onClick={() => void copyText(value, `已复制${label}`)}
        >
          <Copy className="lu lu-sm" />
        </button>
      </div>
    </div>
  );
}

/** 系统设置：管理桌面/开始菜单无黑框快捷方式、开机后台常驻与版本检查开关。 */
function SettingsBody() {
  const open = useStore((s) => s.modal === "settings");
  const toast = useStore((s) => s.toast);
  const client = useQueryClient();
  const query = useDesktopSettings(open);
  const [busyKey, setBusyKey] = useState<keyof DesktopSettingsPatch | null>(null);
  const data = query.data;

  async function openSystemPath(target: SystemPathTarget, label: string) {
    try {
      const res = await api.revealSystemPath(target);
      if (res.opened) {
        toast(`已在本地资源管理器打开${label}`);
      } else {
        await copyText(res.path, `当前服务由 AI 隔离终端启动，无法直接弹窗；已自动复制${label}路径`);
      }
    } catch (error) {
      toast(`打开${label}失败：${errorText(error)}`);
    }
  }

  async function toggle(key: keyof DesktopSettingsPatch, next: boolean, onMsg: string, offMsg: string) {
    if (busyKey) return;
    setBusyKey(key);
    try {
      const updated = await api.updateDesktopSettings({ [key]: next });
      client.setQueryData(qk.desktopSettings, updated);
      if (key === "check_updates") {
        void client.invalidateQueries({ queryKey: qk.update });
      }
      toast(next ? onMsg : offMsg);
    } catch (error) {
      toast(`设置失败：${errorText(error)}`);
    } finally {
      setBusyKey(null);
    }
  }

  return (
    <>
      <DialogTop icon={Settings} title="系统设置" sub="配置桌面快捷方式、开机后台常驻与自动检查更新（无需管理员权限）" />
      {!data ? (
        <div style={{ padding: "24px 0", textAlign: "center", fontSize: 12, color: "var(--ink-3)" }}>
          {query.isError ? `读取系统设置失败：${errorText(query.error)}` : "正在读取本机配置…"}
        </div>
      ) : (
        <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <div style={fieldLabel}>启动入口与后台服务</div>
            <SwitchRow
              icon={Power}
              title="开机后台静默自启"
              desc="登录系统时自动在后台无黑框运行 zornu serve，随时秒开且实时接收 Agent 交片推送"
              checked={data.autostart}
              disabled={busyKey !== null}
              onToggle={() =>
                void toggle("autostart", !data.autostart, "已开启开机后台静默自启", "已关闭开机后台静默自启")
              }
            />
            <SwitchRow
              icon={Monitor}
              title="桌面快捷方式"
              desc="在桌面生成带专属图标的「ZORNU 工作台」，双击自动探活拉起服务并打开界面"
              checked={data.desktop_shortcut}
              disabled={busyKey !== null}
              onToggle={() =>
                void toggle(
                  "desktop_shortcut",
                  !data.desktop_shortcut,
                  "已在桌面创建「ZORNU 工作台」快捷方式",
                  "已移除桌面快捷方式",
                )
              }
            />
            <SwitchRow
              icon={LayoutGrid}
              title="开始菜单 / 启动台入口"
              desc="加入系统开始菜单，按 Win 键或系统搜索输入 ZORNU 即可直接启动"
              checked={data.start_menu_shortcut}
              disabled={busyKey !== null}
              onToggle={() =>
                void toggle(
                  "start_menu_shortcut",
                  !data.start_menu_shortcut,
                  "已加入开始菜单「ZORNU 工作台」",
                  "已从开始菜单移除入口",
                )
              }
            />
            <SwitchRow
              icon={AppWindow}
              title="独立应用窗口模式"
              desc="通过快捷方式打开时优先使用 Edge / Chrome 独立桌面窗口（隐藏浏览器地址栏与标签栏）"
              checked={data.app_window}
              disabled={busyKey !== null}
              onToggle={() =>
                void toggle(
                  "app_window",
                  !data.app_window,
                  "快捷方式已切换为独立应用窗口模式",
                  "快捷方式已切换为默认浏览器标签页打开",
                )
              }
            />
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <div style={fieldLabel}>版本更新</div>
            <SwitchRow
              icon={ArrowUpFromLine}
              title="打开工作台时自动检查新版本"
              desc="每 12 小时静默检查一次 GitHub Releases；关闭后仍可在左下角手动点击「检查更新」"
              checked={data.check_updates}
              disabled={busyKey !== null}
              onToggle={() =>
                void toggle("check_updates", !data.check_updates, "已开启自动检查版本更新", "已关闭自动检查版本更新")
              }
            />
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
            <div style={fieldLabel}>本机运行路径</div>
            <PathInfoRow
              label="资产母库"
              value={data.data_home}
              actionIcon={FolderOpen}
              actionTitle="在本地资源管理器中打开资产母库目录"
              onAction={() => void openSystemPath("data_home", "资产母库")}
            />
            <PathInfoRow
              label="程序位置"
              value={data.binary_path}
              actionIcon={FolderOpen}
              actionTitle="在本地资源管理器中打开所在目录并选中程序"
              onAction={() => void openSystemPath("binary_location", "程序所在目录")}
            />
            <PathInfoRow
              label="工作台地址"
              value={data.workbench_url}
              actionIcon={ExternalLink}
              actionTitle="在新标签页中打开工作台"
              onAction={() => window.open(data.workbench_url, "_blank", "noopener,noreferrer")}
            />
          </div>
        </div>
      )}
    </>
  );
}

export function Modals() {
  return (
    <>
      <Modal name="asset" className="asset-modal-wrap">
        <AssetDetailModal />
      </Modal>
      <Modal name="import" width={540}>
        <ImportWizard />
      </Modal>
      <Modal name="keys">
        <KeysBody />
      </Modal>
      <Modal name="settings" width={520}>
        <SettingsBody />
      </Modal>
      <Modal name="feedback" width={580}>
        <FeedbackBody />
      </Modal>
      <Modal name="picker" width={620}>
        <PickerBody />
      </Modal>
      <Modal name="index" width={480}>
        <IndexBody />
      </Modal>
      <Modal name="spotlight" className="spotlight">
        <SpotlightBody />
      </Modal>
      <CommandConfirm />
    </>
  );
}
