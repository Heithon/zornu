import { FolderOpen, Plus } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { useInfiniteSearch, useStats } from "../../api/queries";
import { FORM_META, MOD_META, ROLE_META, shapeOf, uidOf } from "../../lib/meta";
import { useStore } from "../../store";
import { Mascot } from "../brand";
import { AssetThumb } from "../common";
import { searchBase } from "../shell/StageHeader";

const GRID_MIN = ["156px", "192px", "232px", "280px", "336px"];

export function AssetGrid() {
  const query = useStore((s) => s.query);
  const filters = useStore((s) => s.filters);
  const matchMode = useStore((s) => s.matchMode);
  const layout = useStore((s) => s.layout);
  const scale = useStore((s) => s.scale);
  const selectedUid = useStore((s) => s.selectedUid);
  const modal = useStore((s) => s.modal);
  const { openAssetDetail, resetFilters, openModal } = useStore.getState();
  const base = useMemo(() => searchBase(query, filters, matchMode), [query, filters, matchMode]);
  const result = useInfiniteSearch(base);
  const stats = useStats(base).data;
  const list = useMemo(() => result.data?.pages.flat() ?? [], [result.data]);
  const density = scale <= 2 ? "density-compact" : scale >= 4 ? "density-large" : "density-std";
  const sentinel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    document.documentElement.style.setProperty("--grid-min", GRID_MIN[scale - 1] ?? "232px");
  }, [scale]);

  const { hasNextPage, isFetchingNextPage, fetchNextPage } = result;
  useEffect(() => {
    const node = sentinel.current;
    if (!node || !hasNextPage) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !isFetchingNextPage) {
          void fetchNextPage();
        }
      },
      { rootMargin: "240px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage, list.length, layout]);

  if (result.isError) {
    return (
      <div className="asset-grid">
        <div className="empty-card">资产检索失败：{result.error.message}</div>
      </div>
    );
  }

  if (!list.length && !result.isPending) {
    return (
      <div className="asset-grid">
        <div
          style={{
            gridColumn: "1/-1",
            padding: "48px 24px",
            borderRadius: 10,
            background: "var(--card-bg)",
            boxShadow: "var(--shadow-card)",
            textAlign: "center",
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            gap: 10,
          }}
        >
          <Mascot size={66} />
          <div style={{ fontSize: 13.5, fontWeight: 600, marginTop: 2 }}>
            {filters.length || query ? "当前筛选组合下暂无匹配资产" : "资产库还是空的"}
          </div>
          <div style={{ display: "flex", gap: 8, marginTop: 4 }}>
            {(filters.length > 0 || query) && (
              <button type="button" className="btn btn-soft btn-sm" onClick={resetFilters}>
                清空筛选条件
              </button>
            )}
            <button type="button" className="btn btn-primary btn-sm" onClick={() => openModal("import")}>
              <Plus className="lu lu-sm" />
              <span>导入资产</span>
            </button>
          </div>
        </div>
      </div>
    );
  }

  const moreControl = hasNextPage ? (
    <div ref={sentinel} className="load-more-row">
      <button
        type="button"
        className="btn btn-soft btn-sm mono"
        disabled={isFetchingNextPage}
        onClick={() => void fetchNextPage()}
      >
        {isFetchingNextPage
          ? "正在加载更多资产…"
          : `加载更多（已显示 ${list.length}${stats ? ` / ${stats.matched}` : ""} 项）`}
      </button>
    </div>
  ) : null;

  if (layout === "list") {
    return (
      <>
        <div className={`asset-list ${density}`}>
          <div className="list-head">
            <span>资产名称</span>
            <span>形态</span>
            <span>角色 · 分类</span>
            <span>格式</span>
            <span>标签</span>
            <span>使用项目</span>
          </div>
          {list.map((a) => {
            const uid = uidOf(a);
            const fm = FORM_META[a.form];
            const rm = ROLE_META[a.role];
            const tags = a.tags.map((t) => t.slice(t.indexOf(":") + 1));
            return (
              <div
                key={uid}
                className={`list-row ${modal === "asset" && selectedUid === uid ? "selected" : ""}`}
                onClick={() => openAssetDetail(uid)}
              >
                <div className="list-name-cell">
                  <div className="list-thumb">
                    <AssetThumb uid={uid} shape={shapeOf(a)} scrub />
                  </div>
                  <div className="list-title-wrap">
                    <div className="list-title">
                      {a.name}{" "}
                      <span className="mono" style={{ color: "var(--ink-3)", fontWeight: 400, fontSize: 10.5, marginLeft: 4 }}>
                        v{a.version}
                      </span>
                    </div>
                    <div className="list-sub">{a.summary}</div>
                  </div>
                </div>
                <div>
                  <span className="pill neutral">
                    <fm.icon className="lu lu-sm" />
                    <span>{fm.label}</span>
                  </span>
                </div>
                <div className="role-inline">
                  <rm.icon className="lu lu-sm" />
                  <span>
                    {rm.label} · {a.category}
                  </span>
                </div>
                <div className="mono" style={{ fontSize: 11, color: "var(--ink-2)" }}>
                  {MOD_META[a.modality]}
                </div>
                <div className="list-tags-cell">
                  {tags.slice(0, 3).map((t) => (
                    <span key={t} className="micro-tag">
                      {t}
                    </span>
                  ))}
                  {tags.length > 3 && (
                    <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)" }}>
                      +{tags.length - 3}
                    </span>
                  )}
                </div>
                <div>
                  {a.project_count ? (
                    <span style={{ color: "var(--ink-2)", fontSize: 11, display: "inline-flex", alignItems: "center", gap: 4 }}>
                      <FolderOpen className="lu lu-sm" />
                      <span>{a.project_count} 个项目</span>
                    </span>
                  ) : (
                    <span style={{ color: "var(--ink-4)" }}>—</span>
                  )}
                </div>
              </div>
            );
          })}
        </div>
        {moreControl}
      </>
    );
  }

  return (
    <div className={`asset-grid ${density}`}>
      {list.map((a) => {
        const uid = uidOf(a);
        const fm = FORM_META[a.form];
        const rm = ROLE_META[a.role];
        return (
          <article
            key={uid}
            className={`asset-card ${modal === "asset" && selectedUid === uid ? "selected" : ""}`}
            onClick={() => openAssetDetail(uid)}
          >
            <div className="card-preview">
              <AssetThumb uid={uid} shape={shapeOf(a)} scrub />
              <span className="badge-overlay tl">
                <fm.icon className="lu lu-sm" />
                <span>{fm.label}</span>
              </span>
              {a.project_count > 0 && (
                <span className="badge-overlay tr">
                  <FolderOpen className="lu lu-sm" />
                  <span>{a.project_count} 项目在用</span>
                </span>
              )}
            </div>
            <div className="card-info">
              <div className="card-title-line">
                <span className="card-title">{a.name}</span>
                <span className="card-ver mono">v{a.version}</span>
              </div>
              <div className="card-desc">{a.summary}</div>
              <div className="card-meta-row">
                <span className="role-inline">
                  <rm.icon className="lu lu-sm" />
                  <span>
                    {rm.label} · {a.category}
                  </span>
                </span>
                <span className="mono">{MOD_META[a.modality]}</span>
              </div>
            </div>
          </article>
        );
      })}
      {moreControl}
    </div>
  );
}
