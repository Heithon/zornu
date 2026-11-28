import { Check, ChevronDown, LayoutGrid, ListFilter, Minus, Plus, Rows3, Search, Trash, X } from "lucide-react";
import { useEffect, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { useStats, useTags } from "../../api/queries";
import { DIMS, dim, dimOptions, facetStatKey, formatOp, type DimKey } from "../../lib/meta";
import { useStore } from "../../store";
import { searchBase } from "../shell/StageHeader";

const QUICK: readonly DimKey[] = ["form", "mod", "cat", "style", "spec", "project"];

export function FilterBar() {
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const query = useStore((s) => s.query);
  const layout = useStore((s) => s.layout);
  const scale = useStore((s) => s.scale);
  const pop = useStore((s) => s.filterPop);
  const tags = useTags().data ?? [];
  const { cycleOp, removeDim, setFilterPop, toggleMatchMode, resetFilters, setScale, setLayout } = useStore.getState();

  const open = (e: ReactMouseEvent<HTMLElement>, key: DimKey) => {
    e.stopPropagation();
    const anchor = e.currentTarget.getBoundingClientRect();
    if (pop && pop.dim === key && pop.anchor.left === anchor.left) setFilterPop(null);
    else setFilterPop({ dim: key, anchor });
  };
  const active = new Set(filters.map((f) => f.dim));
  const candidates = QUICK.filter((k) => !active.has(k));
  const quick = filters.length < 4 ? candidates.slice(0, Math.max(0, 5 - filters.length)) : [];

  return (
    <div className="filter-workbench">
      <div className="cond-chain">
        {filters.map((cond) => {
          const d = dim(cond.dim);
          const options = dimOptions(cond.dim, tags);
          const labels = cond.values.map((v) => options.find((o) => o.value === v)?.label ?? v);
          const text = labels.length <= 2 ? labels.join("、") : `${labels.slice(0, 2).join("、")} +${labels.length - 2}`;
          return (
            <div key={cond.dim} className="cond-pill">
              <span className="cond-dim">
                <d.icon className="lu lu-sm" />
                <span>{d.short}</span>
              </span>
              <button
                type="button"
                className={`cond-op ${cond.op === "not_in" ? "exclude" : ""}`}
                title="点击切换包含 / 排除逻辑"
                onClick={(e) => {
                  e.stopPropagation();
                  cycleOp(cond.dim);
                }}
              >
                {formatOp(cond)}
              </button>
              <button type="button" className="cond-vals" onClick={(e) => open(e, cond.dim)}>
                <span>{text}</span>
                <ChevronDown className="lu lu-sm" />
              </button>
              <button
                type="button"
                className="cond-del"
                title="移除条件"
                onClick={(e) => {
                  e.stopPropagation();
                  removeDim(cond.dim);
                }}
              >
                <X className="lu lu-sm" />
              </button>
            </div>
          );
        })}
        <div className="add-filter-wrap">
          <button
            type="button"
            className={`btn-add-filter ${pop ? "open" : ""}`}
            onClick={(e) => open(e, candidates[0] ?? "form")}
          >
            <ListFilter className="lu lu-sm" />
            <span>添加筛选</span>
          </button>
          {quick.map((k) => (
            <button key={k} type="button" className="quick-dim-btn" onClick={(e) => open(e, k)}>
              <Plus className="lu lu-sm" />
              <span>{dim(k).short}</span>
            </button>
          ))}
        </div>
      </div>
      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
        {filters.length >= 2 && (
          <button type="button" className="btn btn-soft btn-sm" onClick={toggleMatchMode} title="切换多维度之间的交集 / 并集关系">
            <span>{matchMode === "all" ? "满足全部" : "满足任一"}</span>
          </button>
        )}
        {(filters.length >= 1 || query.trim()) && (
          <button type="button" className="btn btn-ghost btn-sm" onClick={resetFilters}>
            <Trash className="lu lu-sm" />
            <span>清空</span>
          </button>
        )}
        {(filters.length >= 1 || query.trim()) && <span className="tool-divider" />}
        <div className="display-tools">
          <div className="scale-ctrl" title="调节显示尺寸与信息密度">
            <button type="button" className="scale-step-btn" onClick={() => setScale(scale - 1)}>
              <Minus className="lu lu-sm" />
            </button>
            <input
              type="range"
              className="scale-slider"
              min={1}
              max={5}
              step={1}
              value={scale}
              onChange={(e) => setScale(Number(e.target.value))}
            />
            <button type="button" className="scale-step-btn" onClick={() => setScale(scale + 1)}>
              <Plus className="lu lu-sm" />
            </button>
          </div>
          <div className="view-toggle">
            <button type="button" className={layout === "grid" ? "on" : ""} title="网格视图" onClick={() => setLayout("grid")}>
              <LayoutGrid className="lu lu-sm" />
            </button>
            <button type="button" className={layout === "list" ? "on" : ""} title="高密列表视图" onClick={() => setLayout("list")}>
              <Rows3 className="lu lu-sm" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** 9 维级联筛选浮层：计数直接读取 SQLite 聚合结果，支持超大资产库精确筛选。 */
export function FilterPopover() {
  const pop = useStore((s) => s.filterPop);
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const query = useStore((s) => s.query);
  const stats = useStats(searchBase(query, filters, matchMode)).data;
  const tags = useTags().data ?? [];
  const { toggleValue, cycleOp, removeDim, setFilterPop } = useStore.getState();
  const [search, setSearch] = useState("");
  const [activeDim, setActiveDim] = useState<DimKey>("form");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!pop) return;
    setSearch("");
    setActiveDim(pop.dim);
    const timer = window.setTimeout(() => input.current?.focus(), 20);
    return () => window.clearTimeout(timer);
  }, [pop]);

  const popW = Math.min(456, window.innerWidth - 24);
  const left = pop ? Math.max(12, Math.min(window.innerWidth - popW - 12, pop.anchor.left)) : 0;
  const top = pop ? Math.max(12, Math.min(window.innerHeight - 372, pop.anchor.bottom + 8)) : 0;
  const q = search.trim().toLowerCase();

  const row = (key: DimKey, value: string, label: string, prefix?: boolean) => {
    const d = dim(key);
    const cond = filters.find((f) => f.dim === key);
    const checked = cond?.values.includes(value) ?? false;
    const count = stats?.facets[facetStatKey(key, value)] ?? 0;
    return (
      <button
        key={`${key}:${value}`}
        type="button"
        className={`fp-val-row ${checked ? "checked" : ""}`}
        onClick={() => toggleValue(key, value)}
      >
        <span className="fp-check">
          <Check className="lu lu-sm" />
        </span>
        {prefix && (
          <span style={{ color: "var(--ink-3)", fontSize: 11.5, display: "inline-flex", alignItems: "center", gap: 4 }}>
            <d.icon className="lu lu-sm" />
            {d.short} ·
          </span>
        )}
        <span style={prefix ? { fontWeight: 520 } : checked ? { fontWeight: 580 } : undefined}>{label}</span>
        <span className="fp-val-count mono">{count}</span>
      </button>
    );
  };

  let body;
  if (q) {
    const matches = DIMS.flatMap((d) =>
      dimOptions(d.key, tags)
        .filter((o) => `${d.label} ${d.short} ${o.label}`.toLowerCase().includes(q))
        .map((o) => ({ d, o })),
    );
    body = matches.length ? (
      <div className="fp-vals" style={{ height: 288 }}>
        <div className="fp-vals-hdr">
          <span>跨维度匹配 ({matches.length})</span>
          <span>点击直接勾选组合</span>
        </div>
        {matches.map(({ d, o }) => row(d.key, o.value, o.label, true))}
      </div>
    ) : (
      <div style={{ height: 220, display: "grid", placeItems: "center", color: "var(--ink-3)", fontSize: 13 }}>
        无匹配的筛选维度或标签
      </div>
    );
  } else {
    const current = dim(activeDim);
    const cond = filters.find((f) => f.dim === activeDim);
    const options = dimOptions(activeDim, tags);
    body = (
      <div className="fp-body">
        <div className="fp-dims">
          {DIMS.map((d) => {
            const n = filters.find((f) => f.dim === d.key)?.values.length ?? 0;
            return (
              <button
                key={d.key}
                type="button"
                className={`fp-dim-item ${d.key === activeDim ? "active" : ""}`}
                onClick={() => setActiveDim(d.key)}
              >
                <d.icon className="lu lu-sm" />
                <span>{d.label}</span>
                {n > 0 && <span className="fp-dim-badge mono">{n}</span>}
              </button>
            );
          })}
        </div>
        <div className="fp-vals">
          <div className="fp-vals-hdr">
            <span>{current.label}</span>
            {cond ? (
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <button
                  type="button"
                  style={{ color: cond.op === "not_in" ? "var(--danger)" : "var(--ink-2)", fontWeight: 600 }}
                  onClick={() => cycleOp(activeDim)}
                >
                  模式：{formatOp(cond)}
                </button>
                <button type="button" style={{ color: "var(--ink-3)" }} onClick={() => removeDim(activeDim)}>
                  清空
                </button>
              </div>
            ) : (
              <span>可多选</span>
            )}
          </div>
          {options.map((o) => row(activeDim, o.value, o.label))}
          {!options.length && (
            <div style={{ padding: "24px 8px", color: "var(--ink-3)", fontSize: 11.5 }}>
              标准标签词表中暂无该维度的词条
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div
      className={`filter-popover ${pop ? "on" : ""}`}
      style={{ left, top }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="fp-search">
        <Search className="lu lu-sm" style={{ color: "var(--ink-3)" }} />
        <input
          ref={input}
          placeholder="搜索筛选维度或标签（如：成品、3D、雨夜、已绑骨骼）…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && setFilterPop(null)}
        />
      </div>
      {pop && body}
    </div>
  );
}
