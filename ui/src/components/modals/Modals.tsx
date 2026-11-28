import { useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpFromLine,
  Check,
  Copy,
  FolderOpen,
  KeyRound,
  LayoutGrid,
  Moon,
  Plus,
  Rows3,
  Search,
  Send,
  Terminal,
  Upload,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../api/client";
import { qk, useLibrary, useProjects, useProviders, useRefreshProject } from "../../api/queries";
import { anchorLabel, cpCode, errorText, itemLocation } from "../../lib/format";
import { FORM_META, ROLE_META, ROLES, matchText, shapeOf, uidOf } from "../../lib/meta";
import { useStore } from "../../store";
import type { AssetRole, ProjectType } from "../../types/generated";
import { Mascot } from "../brand";
import { useBoard } from "../board";
import { Modal, PreviewCanvas, Seg, copyText } from "../common";
import { entryKey } from "../shell/StageHeader";
import { PROJECT_ICON } from "../shell/Sidebar";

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

/** 资产导入：登记本机资产目录，或导入 .zornu.zip 分享包并报告缺失依赖。 */
function ImportBody() {
  const { closeModal, pickAsset, openAssets, toast } = useStore.getState();
  const client = useQueryClient();
  const [folder, setFolder] = useState("");
  const [archive, setArchive] = useState("");
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = () => {
    void client.invalidateQueries({ queryKey: qk.library });
    void client.invalidateQueries({ queryKey: ["search"] });
    void client.invalidateQueries({ queryKey: qk.tags });
  };

  async function register() {
    setBusy(true);
    setError(null);
    try {
      const receipt = await api.register(folder.trim());
      refresh();
      pickAsset(receipt.uid);
      openAssets();
      closeModal();
      toast(`已入库「${receipt.uid}」`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function importArchive() {
    setBusy(true);
    setError(null);
    try {
      const r = await api.importArchive(archive.trim());
      refresh();
      pickAsset(r.bundle.root);
      setReport([
        `已导入 ${r.bundle.packages.length} 个版本，主资产 ${r.bundle.root}`,
        ...(r.missing_assets.length ? [`缺少依赖资产：${r.missing_assets.join("、")}`] : []),
        ...(r.missing_runtimes.length ? [`未满足的运行时：${r.missing_runtimes.join("、")}`] : []),
        ...(r.missing_providers.length ? [`待配置凭据服务：${r.missing_providers.join("、")}`] : []),
      ]);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <DialogTop icon={Upload} title="导入资产" />
      <div
        className="drop-area"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          const name = e.dataTransfer.files[0]?.name;
          if (name) setError(`浏览器无法读取「${name}」的本机路径，请粘贴其所在目录或分享包的绝对路径。`);
        }}
      >
        <div style={{ display: "flex", justifyContent: "center", marginBottom: 8 }}>
          <Mascot size={72} />
        </div>
        <div style={{ fontSize: 13, fontWeight: 580 }}>登记自包含资产目录或导入分享包</div>
        <div className="mono" style={{ fontSize: 11, color: "var(--ink-3)", marginTop: 3 }}>
          asset.json · AGENT_GUIDE.md · previews/ · files/ · .zornu.zip
        </div>
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 12, margin: "14px 0 6px" }}>
        <div>
          <div style={fieldLabel}>资产目录（本机绝对路径，校验结构、BLAKE3 与密钥后入库）</div>
          <div style={{ display: "flex", gap: 6 }}>
            <input
              className="text-field mono"
              placeholder="D:/staging/biped-courier-rig"
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && folder.trim() && void register()}
            />
            <button type="button" className="btn btn-primary btn-sm" style={{ height: 34 }} disabled={busy || !folder.trim()} onClick={() => void register()}>
              登记入库
            </button>
          </div>
        </div>
        <div>
          <div style={fieldLabel}>分享包（.zornu.zip，含传递依赖）</div>
          <div style={{ display: "flex", gap: 6 }}>
            <input
              className="text-field mono"
              placeholder="D:/Downloads/rain-chase-workflow@1.0.0.zornu.zip"
              value={archive}
              onChange={(e) => setArchive(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && archive.trim() && void importArchive()}
            />
            <button type="button" className="btn btn-soft btn-sm" style={{ height: 34 }} disabled={busy || !archive.trim()} onClick={() => void importArchive()}>
              导入
            </button>
          </div>
        </div>
      </div>
      {error && (
        <div className="code-block mono" style={{ color: "var(--danger)", marginTop: 8 }}>
          {error}
        </div>
      )}
      {report && (
        <div className="code-block mono" style={{ marginTop: 8 }}>
          {report.join("\n")}
        </div>
      )}
    </>
  );
}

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
            尚未登记凭据服务。Agent 通过 zornu_connector_call（cred_define）登记后会显示在此处。
          </div>
        )}
        {providers.isError && <div className="code-block mono">读取失败：{providers.error.message}</div>}
      </div>
    </>
  );
}

/** 生成发给 Agent 的结构化修改说明（含合成标注图本地路径、帧号、坐标与 Mesh 名）。 */
function FeedbackBody() {
  const board = useBoard();
  const { closeModal, toast } = useStore.getState();
  const refresh = useRefreshProject();
  if (!board?.cp) {
    return <DialogTop icon={Send} title="阶段修改说明" />;
  }
  const { project, cps, cp, anns } = board;
  const code = cpCode(cp, cps);
  const open = anns.filter((a) => a.status === "open");
  const drafts = anns.filter((a) => a.draft);
  const lines = open.length
    ? [
        `请根据以下针对项目 ${project.workspace_dir}（阶段 ${code}：${cp.title}）的批注修改对应内容。完成后调用 zornu_project_push 提交新阶段成果，再以 zornu_project_pull_feedback（checkpoint_id=${cp.id}，mark_resolved=true）归档：`,
        "",
        ...open.flatMap((a) => {
          const item = cp.items.find((i) => i.id === a.itemId);
          const marked = a.record?.marked_snapshot_path;
          return [
            `[#${a.seq}] 文件: ${item ? itemLocation(item) : a.itemId} (${item?.title ?? ""})`,
            `    位置: ${anchorLabel(a.anchor)}${marked ? ` | 标注截图: ${marked}` : ""}`,
            `    修改: ${a.note || "请按标记位置检查调整"}`,
          ];
        }),
      ]
    : [`# 项目：${project.manifest.name} (${project.workspace_dir})`, `# 阶段：${code} ${cp.title}`, "当前暂无待处理批注。"];
  const text = lines.join("\n");

  async function resolve() {
    try {
      await api.resolve(project.manifest.project_id, cp.id);
      refresh(project.manifest.project_id);
      closeModal();
      toast(`已将 ${code} 的批注标记为已解决`);
    } catch (error) {
      toast(`操作失败：${errorText(error)}`);
    }
  }

  return (
    <>
      <DialogTop icon={Send} title={`${code} 阶段修改说明`} />
      <div style={{ fontSize: 11.5, color: "var(--ink-2)", marginBottom: 10, lineHeight: 1.5 }}>
        标注截图已保存至项目 <span className="mono">.zornu/feedback/</span> 目录，Agent 也可直接调用 zornu_project_pull_feedback 拉取。
        {drafts.length > 0 && <span style={{ color: "var(--warn)" }}> 另有 {drafts.length} 条草稿尚未提交，不包含在内。</span>}
      </div>
      <div className="code-block mono" style={{ maxHeight: 240, overflowY: "auto", marginBottom: 14 }}>
        {text}
      </div>
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
        <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
          共 {open.length} 条待处理批注
        </span>
        <div style={{ display: "flex", gap: 8 }}>
          {open.length > 0 && (
            <button type="button" className="btn btn-soft btn-sm" onClick={() => void resolve()}>
              <Check className="lu lu-sm" />
              <span>标记已解决</span>
            </button>
          )}
          <button type="button" className="btn btn-primary btn-sm" onClick={() => void copyText(text, "已复制修改说明至剪贴板")}>
            <Copy className="lu lu-sm" />
            <span>复制内容</span>
          </button>
        </div>
      </div>
    </>
  );
}

/** 项目内搜索添加资产面板：以当前项目为唯一目标写入待复制清单。 */
function PickerBody() {
  const projectId = useStore((s) => s.projectId);
  const { closeModal, toast } = useStore.getState();
  const projects = useProjects().data ?? [];
  const library = useLibrary().data ?? [];
  const refresh = useRefreshProject();
  const [q, setQ] = useState("");
  const [role, setRole] = useState<AssetRole | "all">("all");
  const project = projects.find((p) => p.manifest.project_id === projectId);
  if (!project) return <DialogTop icon={Plus} title="添加资产" />;
  const id = project.manifest.project_id;
  const matched = library.filter((a) => (role === "all" || a.role === role) && matchText(a, q.trim()));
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
                <PreviewCanvas shape={shapeOf(a)} p={0.4} />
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
        {!matched.length && <div style={{ padding: "28px 12px", textAlign: "center", color: "var(--ink-3)" }}>未找到匹配资产</div>}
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

/** command 入口启动前的明文确认：展示实际命令行、工作目录与预览地址。 */
export function CommandConfirm() {
  const confirm = useStore((s) => s.confirm);
  const { setConfirm, setRunning, toast } = useStore.getState();
  async function run() {
    if (!confirm) return;
    try {
      const receipt = await api.launch(confirm.projectId, confirm.entryId);
      setRunning(entryKey(confirm.projectId, confirm.entryId), receipt.state === "running");
      toast(`已启动「${confirm.label}」${confirm.url ? ` · ${confirm.url}` : ""}`);
      setConfirm(null);
    } catch (error) {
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
              「{confirm.label}」来自项目的 zornu.json。ZORNU 不会自动执行外部命令，请核对以下内容后再运行：
            </div>
            <div className="code-block mono" style={{ marginBottom: 14 }}>
              {`$ ${confirm.command}\n# 工作目录: ${confirm.dir}${confirm.url ? `\n# 预览地址: ${confirm.url}` : ""}`}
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
  const library = useLibrary().data ?? [];
  const projects = useProjects().data ?? [];
  const list = useRef<HTMLDivElement>(null);
  const current = projects.find((p) => p.manifest.project_id === projectId);

  const items = useMemo((): SpotItem[] => {
    const text = q.trim().toLowerCase();
    const assets = library
      .filter((a) => !text || `${a.name}${a.id}${FORM_META[a.form].label}`.toLowerCase().includes(text))
      .slice(0, 6)
      .map((a) => ({
        label: a.name,
        icon: ROLE_META[a.role].icon,
        meta: `${FORM_META[a.form].label} · ${ROLE_META[a.role].label}`,
        run: () => {
          s.openAssets();
          s.pickAsset(uidOf(a));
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
      { label: "管理 API 密钥", icon: KeyRound, meta: "设置", run: () => s.openModal("keys") },
      {
        label: "检查 GitHub Release 版本更新",
        icon: ArrowUpFromLine,
        meta: "系统",
        run: () => {
          void api.update().then((u) =>
            s.toast(u.state === "available" ? `发现新版本 v${u.latest ?? ""}，可在左下角一键更新` : `当前版本 v${u.current}`),
          );
        },
      },
      { label: "切换浅色 / 深色外观", icon: Moon, meta: "外观", run: s.toggleTheme },
    ].filter((c) => !text || c.label.toLowerCase().includes(text));
    return [...assets, ...commands];
  }, [q, library, projects, layout, view, current, s]);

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

export function Modals() {
  return (
    <>
      <Modal name="import">
        <ImportBody />
      </Modal>
      <Modal name="keys">
        <KeysBody />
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
