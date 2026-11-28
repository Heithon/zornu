import { Archive, Check, Copy, KeyRound, Plus, Search } from "lucide-react";
import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { api, archiveUrl, assetFileUrl, assetPreviewUrl } from "../../api/client";
import { useGuide, useManifest, useProjects, useProviders, useRefreshProject } from "../../api/queries";
import { errorText } from "../../lib/format";
import { FORM_META, MOD_META, ROLE_META, modelFile, projectUses, shapeOf, tagLabel } from "../../lib/meta";
import { useStore, type VpMode } from "../../store";
import type { AssetManifest } from "../../types/generated";
import { ModelView } from "../annotator/LazyModelView";
import { PreviewCanvas, Seg, copyText } from "../common";

const STATUS_TEXT = { unconfigured: "未配置", invalid: "验证失败", configured: "已配置", verified: "已验证" } as const;

export function AssetInspector() {
  const selectedUid = useStore((s) => s.selectedUid);
  const manifest = useManifest(selectedUid);
  if (!selectedUid) {
    return (
      <>
        <div className="insp-top" />
        <div className="insp-scroll">
          <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
            选择资产查看规格信息与使用说明。
          </div>
        </div>
        <div className="insp-foot" />
      </>
    );
  }
  if (manifest.isPending) {
    return (
      <>
        <div className="insp-top">
          <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
            {selectedUid}
          </span>
        </div>
        <div className="insp-scroll">
          <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
            正在读取资产清单…
          </div>
        </div>
        <div className="insp-foot" />
      </>
    );
  }
  if (!manifest.data) {
    return (
      <>
        <div className="insp-top" />
        <div className="insp-scroll">
          <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--danger)" }}>
            读取资产失败：{manifest.error.message}
          </div>
        </div>
        <div className="insp-foot" />
      </>
    );
  }
  return <Inspector key={selectedUid} uid={selectedUid} manifest={manifest.data} />;
}

function Inspector({ uid, manifest }: { uid: string; manifest: AssetManifest }) {
  const tab = useStore((s) => s.inspTab);
  const vpMode = useStore((s) => s.vpMode);
  const { setInspTab, setVpMode, openProject, setPicker, openModal, toast } = useStore.getState();
  const guide = useGuide(uid, tab === "guide");
  const projects = useProjects().data ?? [];
  const providers = useProviders().data ?? [];
  const [hasPreview, setHasPreview] = useState(false);
  const [previewFailed, setPreviewFailed] = useState(false);
  const footBtn = useRef<HTMLButtonElement>(null);

  const fm = FORM_META[manifest.form];
  const rm = ROLE_META[manifest.role];
  const shape = shapeOf(manifest);
  const uses = projectUses(projects, uid);
  const glb = modelFile(manifest.files.map((f) => f.path));
  const provider = manifest.auth ? providers.find(([d]) => d.provider === manifest.auth?.provider) : undefined;
  const providerStatus = provider?.[1];
  const keyMissing = manifest.auth != null && (providerStatus === undefined || providerStatus === "unconfigured" || providerStatus === "invalid");
  const wire3d = ["car", "robot", "city", "blocks"].includes(shape);
  const previewSrc = assetPreviewUrl(uid);

  const modes: Array<[VpMode, string]> = [
    ...(glb ? ([["model", "3D 模型"]] as Array<[VpMode, string]>) : []),
    ...(hasPreview ? ([["image", "预览图"]] as Array<[VpMode, string]>) : []),
    ...(wire3d
      ? ([
          ["axis", "轴向"],
          ["3d", "透视"],
          ["rig", "骨骼"],
          ["quad", "四视图"],
        ] as Array<[VpMode, string]>)
      : []),
  ];
  const mode: VpMode =
    vpMode && modes.some(([m]) => m === vpMode) ? vpMode : glb ? "model" : hasPreview ? "image" : "axis";

  async function promptKey() {
    if (!manifest.auth) return;
    try {
      const event = await api.promptCredential(manifest.auth.provider);
      useStore.getState().setCredentialUrl(event.url);
      toast("已在工作台打开本机密钥录入表单");
    } catch (error) {
      toast(`无法发起录入：${errorText(error)}`);
      openModal("keys");
    }
  }

  return (
    <>
      <div className="insp-top">
        <div style={{ display: "flex", alignItems: "center", gap: 8, flex: 1, minWidth: 0 }}>
          <span className="pill neutral">
            <fm.icon className="lu lu-sm" />
            <span>{fm.label}</span>
          </span>
          <span className="pill neutral">
            <rm.icon className="lu lu-sm" />
            <span>{rm.label}</span>
          </span>
          <span className="pill neutral">{MOD_META[manifest.modality]}</span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
            {manifest.id}
          </span>
        </div>
      </div>
      <div className="insp-scroll insp-anim">
        <div className="insp-viewport">
          {!hasPreview && !previewFailed && (
            <img
              src={previewSrc}
              alt=""
              hidden
              onLoad={() => setHasPreview(true)}
              onError={() => setPreviewFailed(true)}
            />
          )}
          {mode === "model" && glb ? (
            <ModelView url={assetFileUrl(uid, glb)} fallback={<PreviewCanvas shape={shape} options={{ mode: "axis" }} />} />
          ) : mode === "image" && hasPreview ? (
            <img className="vp-image" src={previewSrc} alt={`${manifest.name} 预览`} />
          ) : (
            <OrbitPreview shape={shape} mode={mode === "model" || mode === "image" ? "axis" : mode} />
          )}
          {modes.length > 1 && (
            <div className="vp-toolbar">
              {modes.map(([k, label]) => (
                <button key={k} type="button" className={`vp-pill ${mode === k ? "on" : ""}`} onClick={() => setVpMode(k)}>
                  {label}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="insp-identity">
          <div style={{ display: "flex", alignItems: "baseline", justifyContent: "space-between", gap: 8 }}>
            <h2 className="insp-name">{manifest.name}</h2>
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
              v{manifest.version}
            </span>
          </div>
          <p className="insp-summary">{manifest.summary}</p>
        </div>

        <Seg
          value={tab}
          options={[
            ["spec", "规格信息"],
            ["guide", manifest.role === "skill" ? "技能内容" : "使用说明"],
          ]}
          onChange={setInspTab}
        />

        {tab === "spec" ? (
          <dl className="spec-grid">
            {specRows(manifest).map(([k, v]) => (
              <div key={k} className="spec-row">
                <dt>{k}</dt>
                <dd className="mono">{v}</dd>
              </div>
            ))}
            {manifest.auth && (
              <div className="spec-row">
                <dt>密钥状态</dt>
                <dd>
                  {keyMissing ? (
                    <button type="button" className="pill warn" onClick={() => void promptKey()}>
                      {providerStatus ? STATUS_TEXT[providerStatus] : "未登记"} · 点击填写
                    </button>
                  ) : (
                    providerStatus && <span className="pill ok">{STATUS_TEXT[providerStatus]}</span>
                  )}
                </dd>
              </div>
            )}
            <div className="spec-row">
              <dt>关联项目</dt>
              <dd style={{ display: "flex", gap: 4, flexWrap: "wrap", justifyContent: "flex-end" }}>
                {uses.length ? (
                  uses.map(({ project, record }) => (
                    <button
                      key={project.manifest.project_id}
                      type="button"
                      className="micro-tag"
                      style={{ cursor: "pointer" }}
                      onClick={() => openProject(project.manifest.project_id, null, "assets")}
                    >
                      {project.manifest.name}
                      {record.state === "pending" ? " · 待复制" : " · 已复制"}
                    </button>
                  ))
                ) : (
                  <span style={{ color: "var(--ink-3)" }}>暂未加入项目</span>
                )}
              </dd>
            </div>
          </dl>
        ) : (
          <div className="code-block mono">
            {guide.isPending ? "读取 AGENT_GUIDE.md…" : guide.isError ? `读取失败：${guide.error.message}` : guide.data}
            {guide.data && (
              <button type="button" className="code-copy" onClick={() => void copyText(guide.data, "已复制使用说明")}>
                <Copy className="lu lu-sm" />
                <span>复制</span>
              </button>
            )}
          </div>
        )}
      </div>
      <div className="insp-foot">
        <button
          ref={footBtn}
          type="button"
          className="btn btn-primary"
          title="搜索并勾选要加入的一个或多个项目"
          onClick={(e) => {
            e.stopPropagation();
            const rect = footBtn.current?.getBoundingClientRect() ?? null;
            setPicker(useStore.getState().picker ? null : rect);
          }}
        >
          <Plus className="lu lu-sm" />
          <span>加入项目{uses.length ? ` (${uses.length})` : ""}</span>
        </button>
        <button
          type="button"
          className="btn btn-soft"
          title="复制 @id@version 引用文本"
          onClick={() => void copyText(`@${uid}（${manifest.name}）`, `已复制「@${uid}」，可粘贴给 Agent 使用`)}
        >
          <Copy className="lu lu-sm" />
          <span>复制引用</span>
        </button>
        {keyMissing ? (
          <button type="button" className="btn btn-soft" onClick={() => void promptKey()}>
            <KeyRound className="lu lu-sm" />
            <span>密钥</span>
          </button>
        ) : (
          <a className="btn btn-soft" href={archiveUrl(uid)} download={`${uid}.zornu.zip`} title="导出 .zornu.zip（含传递依赖）">
            <Archive className="lu lu-sm" />
          </a>
        )}
      </div>
    </>
  );
}

function specRows(m: AssetManifest): Array<[string, string]> {
  const rows: Array<[string, string]> = [
    ["资产标识", `${m.id}@${m.version}`],
    ["所属分类", m.category],
  ];
  if (m.tags.length) rows.push(["标签", m.tags.map(tagLabel).join(" · ")]);
  if (m.parent_uid) rows.push(["关联父资产", m.parent_uid]);
  const sp = m.spatial_profile;
  if (sp) {
    rows.push(["空间朝向", `${sp.up_axis} 向上 · ${sp.forward_axis} 正面`]);
    rows.push(["单位与贴地", `×${sp.unit_scale} · 原点偏移 ${sp.ground_offset} m`]);
    if (sp.host_slots) rows.push(["骨骼槽位", Object.keys(sp.host_slots).join(" · ")]);
  }
  if (m.requirements) {
    if (m.requirements.runtimes.length) rows.push(["运行要求", m.requirements.runtimes.join(" · ")]);
    if (m.requirements.env_os.length) rows.push(["支持系统", m.requirements.env_os.join(" · ")]);
  }
  if (m.params) rows.push(["调用参数", Object.keys(m.params).join(" · ")]);
  if (m.execution) rows.push(["执行入口", `${m.execution.driver} · ${m.execution.entry}`]);
  rows.push([
    "包含文件",
    m.files.length
      ? `${m.files.length} 个 · ${m.files.slice(0, 2).map((f) => f.path.replace(/^files\//, "")).join("、")}${
          m.files.length > 2 ? " …" : ""
        }`
      : "纯文档蓝图",
  ]);
  return rows;
}

/** 程序化视口支持拖拽轨道旋转，与原型一致。 */
function OrbitPreview({ shape, mode }: { shape: ReturnType<typeof shapeOf>; mode: "axis" | "3d" | "rig" | "quad" }) {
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

/** 资产库右栏底部：多项目搜索与勾选浮层，写入各项目 zornu.json 的待复制清单。 */
export function ProjectPickerPopover() {
  const anchor = useStore((s) => s.picker);
  const uid = useStore((s) => s.selectedUid);
  const { setPicker, openProject, openModal, toast } = useStore.getState();
  const projects = useProjects().data ?? [];
  const manifest = useManifest(uid).data;
  const refresh = useRefreshProject();
  const [q, setQ] = useState("");
  const pop = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ right: 12, top: 12 });
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!anchor) return;
    setQ("");
    requestAnimationFrame(() => {
      const h = pop.current?.offsetHeight ?? 260;
      setPos({ right: Math.max(12, window.innerWidth - anchor.right - 96), top: Math.max(12, anchor.top - h - 8) });
      input.current?.focus();
    });
  }, [anchor]);

  const matched = projects.filter((p) => !q || `${p.manifest.name} ${p.workspace_dir}`.toLowerCase().includes(q.toLowerCase()));

  async function toggle(projectId: string, name: string) {
    if (!uid) return;
    const record = projects.find((p) => p.manifest.project_id === projectId)?.manifest.assets.find((a) => a.uid === uid);
    try {
      if (!record) {
        await api.stage(projectId, { uid: uid as `${string}@${string}`, note: "用户在工作台选入，待 Agent 确认需求后物理复制" });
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
      style={{ right: pos.right, top: pos.top }}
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
          <div style={{ padding: "18px 10px", textAlign: "center", color: "var(--ink-3)", fontSize: 11.5 }}>未找到匹配项目</div>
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
