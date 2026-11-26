import { useState } from "react";
import asset from "../../../schemas/asset.schema.json";
import assetUrl from "../../../schemas/asset.schema.json?url&no-inline";
import project from "../../../schemas/zornu.schema.json";
import projectUrl from "../../../schemas/zornu.schema.json?url&no-inline";
import type {
  AssetForm,
  AssetManifest,
  AssetRole,
  Category,
  FeedbackAnchor,
  Modality,
  ProjectManifest,
} from "../types/generated";

type SchemaField = { description: string; type?: string | string[] };
type Fields<T> = Record<keyof T, SchemaField>;

const ASSET_ROLES: readonly AssetRole[] = [
  "material",
  "template",
  "skill",
  "generator",
  "controller",
  "tool",
];

const ASSET_FORMS: readonly AssetForm[] = [
  "solid",
  "kit",
  "blueprint",
  "preset",
  "connector",
];

const MODALITIES: readonly Modality[] = ["3d", "2d", "audio", "video", "code", "doc"];

const CATEGORIES: readonly Category[] = [
  "角色与物体",
  "环境与材质",
  "动作与表演",
  "镜头与视觉",
  "声音与文字",
  "制作与工具",
];

const ANCHOR_SPEC: ReadonlyArray<{ kind: FeedbackAnchor["kind"]; label: string; detail: string }> = [
  {
    kind: "spatial2d",
    label: "2D 画面与视频暂停帧",
    detail: "标号图钉、矩形框、箭头、自由画笔、像素吸管拾色、两点比例尺 + 帧号时间戳",
  },
  {
    kind: "video_range",
    label: "视频时间区间",
    detail: "入出点秒数与起止帧号区间标记",
  },
  {
    kind: "audio_range",
    label: "音频波形区间",
    detail: "起止秒数框选与循环试听定位",
  },
  {
    kind: "surface3d",
    label: "3D 模型表面打点",
    detail: "命中 Mesh 部件名、局部/世界 XYZ 坐标、法线与相机轨道角",
  },
];

const contracts = {
  asset: {
    name: "标准资产包契约",
    file: "asset.json",
    schemaId: asset.$id,
    download: "asset.schema.json",
    url: assetUrl,
    fields: asset.properties satisfies Fields<AssetManifest>,
    required: asset.required,
    description: asset.description,
  },
  project: {
    name: "项目索引与阶段看板契约",
    file: "zornu.json",
    schemaId: project.$id,
    download: "zornu.schema.json",
    url: projectUrl,
    fields: project.properties satisfies Fields<ProjectManifest>,
    required: project.required,
    description: project.description,
  },
};

type ContractKey = keyof typeof contracts;

export function ContractPage() {
  const [theme, setTheme] = useState<"light" | "dark">("light");
  const [selected, setSelected] = useState<ContractKey>("project");
  const [search, setSearch] = useState("");
  const [selectedField, setSelectedField] = useState<string>("checkpoints");

  const contract = contracts[selected];
  const query = search.trim().toLowerCase();
  const entries = Object.entries(contract.fields) as Array<[string, SchemaField]>;
  const filtered = entries.filter(([name, field]) =>
    `${name} ${field.description}`.toLowerCase().includes(query),
  );
  const activeEntry = filtered.find(([name]) => name === selectedField) ?? filtered[0];

  function toggleTheme() {
    const next = theme === "light" ? "dark" : "light";
    setTheme(next);
    document.documentElement.dataset.theme = next;
  }

  function switchContract(key: ContractKey) {
    setSelected(key);
    setSearch("");
    setSelectedField(key === "project" ? "checkpoints" : "role");
  }

  return (
    <div className="studio-shell">
      <aside className="left-rail" aria-label="工作台导航">
        <div className="brand-bar">
          <svg className="wordmark-svg" viewBox="0 0 504 100" role="img" aria-label="ZORNU">
            <g fill="var(--wordmark-ink)" fillRule="evenodd">
              <path d="M8 0 H87 V18 L29 81 H89 V92 L81 100 H0 V82 L58.5 19 H0 V8 Z" />
              <path
                d="M18 0 H68 L88 20 V80 L68 100 H18 L0 82 V18 Z M26 18 L19 25 V74 L27 82 H60 L69 73 V27 L60 18 Z"
                transform="translate(104 0)"
              />
              <path
                d="M0 0 H66 L86 19.5 V46.5 L70 62.5 H62.5 L90 100 H66 L40.5 64 H19 V100 H0 Z M19 18 V46.2 H58 L67 37.5 V26.6 L58.5 18 Z"
                transform="translate(208 0)"
              />
              <path
                d="M0 0 H19.5 L68.6 67 V0 H87.5 V100 H68 L19 33.4 V100 H0 Z"
                transform="translate(312 0)"
              />
              <path
                d="M0 0 H19 V72.7 L28 81.7 H59 L68.5 72.3 V0 H87.5 V80.3 L67.7 100 H19.7 L0 80.3 Z"
                transform="translate(416 0)"
              />
            </g>
          </svg>
          <button
            type="button"
            className="icon-btn"
            onClick={toggleTheme}
            title="切换浅色 / 深色外观"
            aria-label="切换浅色或深色外观"
          >
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
              {theme === "light" ? (
                <path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" />
              ) : (
                <>
                  <circle cx="12" cy="12" r="4" />
                  <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" />
                </>
              )}
            </svg>
          </button>
        </div>

        <nav className="rail-section" aria-label="同源数据契约">
          <div className="sec-label">同源数据契约</div>
          {(["project", "asset"] as const).map((key) => (
            <button
              key={key}
              type="button"
              className="nav-item"
              aria-pressed={selected === key}
              onClick={() => switchContract(key)}
            >
              <span className="nav-item-main">
                <code>{contracts[key].file}</code>
              </span>
              <span className="nav-count mono">{Object.keys(contracts[key].fields).length}</span>
            </button>
          ))}
        </nav>

        <div className="rail-section">
          <div className="sec-label">资产六角色</div>
          {ASSET_ROLES.map((role) => (
            <div key={role} className="nav-item" style={{ cursor: "default" }}>
              <span className="mono">{role}</span>
              <span className="nav-count">
                {role === "template" ? "工作流模板" : role === "skill" ? "AI 技能" : "标准角色"}
              </span>
            </div>
          ))}
        </div>

        <div className="rail-footer">
          <div className="status-bar">
            <span className="status-dot" />
            <span>Phase 0 契约底座已对齐</span>
          </div>
        </div>
      </aside>

      <main className="center-stage">
        <header className="stage-header">
          <div className="stage-title-group">
            <h1 className="stage-title">{contract.name}</h1>
            <span className="pill pill-info mono">{contract.file}</span>
          </div>
          <div className="stage-actions">
            <input
              type="search"
              className="search-input"
              aria-label="筛选字段名称或说明"
              placeholder="筛选字段名称或说明…"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
            <a className="btn-primary" href={contract.url} download={contract.download}>
              下载 Schema
            </a>
          </div>
        </header>

        <div className="stage-body">
          <div className="summary-banner">{contract.description}</div>

          <section aria-label="字段列表" className="field-list">
            {filtered.map(([name, field]) => {
              const isRequired = contract.required.includes(name);
              const isSelected = activeEntry?.[0] === name;
              return (
                <button
                  key={name}
                  type="button"
                  className={`field-card ${isSelected ? "selected" : ""}`}
                  onClick={() => setSelectedField(name)}
                >
                  <code className="field-name">{name}</code>
                  <span className="field-desc">{field.description}</span>
                  <span className={`pill ${isRequired ? "pill-req" : "pill-opt"}`}>
                    {isRequired ? "必填" : "可选"}
                  </span>
                </button>
              );
            })}
            {filtered.length === 0 && (
              <div className="empty-state" role="status">
                未找到匹配的协议字段
              </div>
            )}
          </section>
        </div>
      </main>

      <aside className="right-rail" aria-label="规格详情与多模态锚点">
        <div className="insp-card">
          <h2 className="insp-heading">当前选中字段</h2>
          {activeEntry ? (
            <>
              <div className="kv-row">
                <span className="kv-key">字段名</span>
                <code className="kv-val">{activeEntry[0]}</code>
              </div>
              <div className="kv-row">
                <span className="kv-key">约束</span>
                <span className="kv-val">
                  {contract.required.includes(activeEntry[0]) ? "必填字段" : "可选 / 默认空集合"}
                </span>
              </div>
              <div className="kv-row">
                <span className="kv-key">Schema ID</span>
                <code className="kv-val" style={{ fontSize: "11px" }}>
                  {contract.schemaId}
                </code>
              </div>
              <p style={{ margin: "4px 0 0", color: "var(--ink-2)" }}>{activeEntry[1].description}</p>
            </>
          ) : (
            <span style={{ color: "var(--ink-3)" }}>选择左侧字段查看规格说明</span>
          )}
        </div>

        <div className="insp-card">
          <h2 className="insp-heading">五形态 × 六分类 × 六格式枚举</h2>
          <div className="tag-wrap">
            {ASSET_FORMS.map((f) => (
              <span key={f} className="pill pill-info mono">
                {f}
              </span>
            ))}
            {MODALITIES.map((m) => (
              <span key={m} className="pill pill-opt mono">
                {m}
              </span>
            ))}
          </div>
          <div className="tag-wrap">
            {CATEGORIES.map((c) => (
              <span key={c} className="pill pill-agent">
                {c}
              </span>
            ))}
          </div>
        </div>

        <div className="insp-card">
          <h2 className="insp-heading">多模态精准批注锚点 (FeedbackAnchor)</h2>
          {ANCHOR_SPEC.map((item) => (
            <div key={item.kind} className="kv-row" style={{ flexDirection: "column", gap: "2px" }}>
              <div style={{ display: "flex", justifyContent: "space-between", width: "100%" }}>
                <span style={{ fontWeight: 560 }}>{item.label}</span>
                <code style={{ color: "var(--ink-3)", fontSize: "11px" }}>{item.kind}</code>
              </div>
              <span style={{ color: "var(--ink-2)", fontSize: "11px" }}>{item.detail}</span>
            </div>
          ))}
        </div>
      </aside>
    </div>
  );
}
