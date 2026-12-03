import { ArrowDownToLine, ArrowUpToLine, ExternalLink, FolderOpen, LayoutGrid, Maximize2, Minus, Plus, Send, Star, Trash2, X } from "lucide-react";
import { lazy, Suspense, useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { api, projectFileUrl } from "../../api/client";
import { useManifest, useRefreshProject } from "../../api/queries";
import { drawLinkTile } from "../../lib/draw";
import { anchorLabel, cpCode, errorText, itemLocation, itemSpec, relTime } from "../../lib/format";
import { ITEM_KIND_META, shapeOf } from "../../lib/meta";
import { useStore } from "../../store";
import type { Checkpoint, DeliverableItem, ProjectAsset, ProjectCopyStatus, ProjectSnapshot } from "../../types/generated";
import { LinkStudio, MeshStudio } from "../annotator/MediaStudios";
import { ImageStudio, VideoStudio } from "../annotator/Stage2D";
import { Mascot } from "../brand";
import { AssetThumb, PreviewCanvas, Seg, copyText } from "../common";
import { useBoard, type AnnView } from "../board";
import { revealProjectTarget } from "../shell/StageHeader";

const AudioStudio = lazy(() => import("../annotator/AudioStudio"));

const CP_TILE_MIN = ["104px", "124px", "148px", "172px", "208px"] as const;

function LinkThumb({ url }: { url: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (canvas.current) drawLinkTile(canvas.current, url);
  }, [url]);
  return <canvas ref={canvas} />;
}

function TileThumb({ project, item }: { project: ProjectSnapshot; item: DeliverableItem }) {
  const id = project.manifest.project_id;
  switch (item.kind) {
    case "image":
      return <img className="tile-media" src={projectFileUrl(id, item.path)} alt="" loading="lazy" draggable={false} />;
    case "video":
      return <video className="tile-media" src={`${projectFileUrl(id, item.path)}#t=0.1`} muted preload="metadata" />;
    case "audio":
      return <PreviewCanvas shape="audio" p={0.45} />;
    case "3d":
      return <PreviewCanvas shape="blocks" p={0.38} options={{ mode: "axis" }} />;
    case "link":
      return <LinkThumb url={item.url} />;
  }
}

export function ProjectBoard() {
  const board = useBoard();
  const studioFullscreen = useStore((s) => s.studioFullscreen);
  const cpScale = useStore((s) => s.cpScale);
  const { selectItem, setStudioFullscreen, setCpScale } = useStore.getState();
  const refresh = useRefreshProject();
  const marked = useRef<string | null>(null);
  const tilesRef = useRef<HTMLDivElement>(null);
  const projectId = board?.project.manifest.project_id;
  const unread = board?.project.unread_checkpoint_id;
  const cpId = board?.cp?.id;
  const activeItemId = board?.item?.id;

  useEffect(() => {
    if (!projectId || !unread || cpId !== unread || marked.current === `${projectId}/${unread}`) return;
    marked.current = `${projectId}/${unread}`;
    void api.markRead(projectId, unread).then(() => refresh(projectId));
  }, [projectId, unread, cpId, refresh]);

  useEffect(() => {
    if (!activeItemId) return;
    tilesRef.current?.querySelector<HTMLElement>(".cp-tile.selected")?.scrollIntoView({ block: "nearest" });
  }, [cpId, activeItemId]);

  if (!board) return null;
  const { project, timeline, cps, cp, item, anns } = board;
  if (!cp || !item) {
    const pushCmd = `zornu push ${project.workspace_dir} --timeline "${timeline.name}" --title … --items @items.json`;
    return (
      <div className="proj-board-stack">
        <div className="cp-board-card" style={{ alignItems: "center", textAlign: "center", padding: "40px 24px", gap: 10 }}>
          <Mascot size={66} />
          <div style={{ fontSize: 13.5, fontWeight: 600 }}>时间线「{timeline.name}」等待推送首个阶段节点</div>
          <div className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
            zornu_project_push (timeline=&quot;{timeline.name}&quot;) / {pushCmd}
          </div>
          <button
            type="button"
            className="btn btn-soft btn-sm"
            style={{ marginTop: 4 }}
            onClick={() =>
              void copyText(
                `请在项目 ${project.workspace_dir} 的时间线「${timeline.name}」下推进当前任务，完成后调用 zornu_project_push（timeline="${timeline.name}"）推送阶段成果并告知我。`,
                `已复制时间线「${timeline.name}」协作提示词`,
              )
            }
          >
            <span>复制此时间线协作提示词</span>
          </button>
        </div>
      </div>
    );
  }
  const openCount = anns.filter((a) => a.status !== "resolved").length;
  const Studio = { image: ImageStudio, video: VideoStudio, audio: AudioStudio, "3d": MeshStudio, link: LinkStudio }[item.kind];

  return (
    <div className="proj-board-stack">
      <div className="cp-board-card">
        <div className="cp-board-hdr">
          <div>
            <div className="cp-board-title-row">
              <span className="cp-code-badge mono">{cpCode(cp, cps)}</span>
              <span className="cp-board-title">{cp.title}</span>
              <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }} title={cp.created_at}>
                {relTime(cp.created_at)}
              </span>
            </div>
            <div className="cp-board-desc">{cp.summary}</div>
          </div>
          <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
            <span className="pill neutral mono">{cp.items.length} 项阶段产物</span>
            {openCount > 0 && (
              <span className="pill neutral mono" style={{ color: "var(--brand)" }}>
                {openCount} 处精准批注
              </span>
            )}
            <div className="scale-ctrl" style={{ height: 22, padding: "0 5px", gap: 4 }} title="调节产物卡片尺寸以展示更多">
              <button
                type="button"
                className="scale-step-btn"
                style={{ width: 16, height: 16 }}
                onClick={() => setCpScale(cpScale - 1)}
                title="缩小卡片"
              >
                <Minus className="lu-xs" />
              </button>
              <input
                type="range"
                className="scale-slider"
                style={{ width: 48 }}
                min={1}
                max={5}
                step={1}
                value={cpScale}
                onChange={(e) => setCpScale(Number(e.target.value))}
              />
              <button
                type="button"
                className="scale-step-btn"
                style={{ width: 16, height: 16 }}
                onClick={() => setCpScale(cpScale + 1)}
                title="放大卡片"
              >
                <Plus className="lu-xs" />
              </button>
            </div>
          </div>
        </div>
        <div
          ref={tilesRef}
          className={`cp-tiles-grid ${cpScale === 1 ? "density-xs" : cpScale === 2 ? "density-sm" : ""}`}
          style={{ "--cp-tile-min": CP_TILE_MIN[cpScale - 1] ?? "148px" } as CSSProperties}
        >
          {cp.items.map((it) => {
            const km = ITEM_KIND_META[it.kind];
            const own = anns.filter((a) => a.itemId === it.id && a.status !== "resolved");
            const loc = itemLocation(it);
            const maxVisibleSeq = cpScale <= 2 ? 2 : 3;
            const annText =
              own.length > maxVisibleSeq
                ? `#${own.slice(0, maxVisibleSeq).map((a) => a.seq).join(",#")} +${own.length - maxVisibleSeq}`
                : `#${own.map((a) => a.seq).join(",#")}`;
            return (
              <article key={it.id} className={`cp-tile ${it.id === item.id ? "selected" : ""}`} onClick={() => selectItem(it.id)}>
                <div className="cp-tile-thumb">
                  <TileThumb project={project} item={it} />
                  <span className="badge-overlay tl">
                    <km.icon className="lu lu-sm" />
                    <span>{km.label}</span>
                  </span>
                  {own.length > 0 && (
                    <span className="cp-tile-ann-badge mono" title={own.map((a) => `#${a.seq}`).join(", ")}>
                      {annText}
                    </span>
                  )}
                  <button
                    type="button"
                    className="cp-tile-expand"
                    title="全屏展开预览与批注"
                    onClick={(e) => {
                      e.stopPropagation();
                      selectItem(it.id);
                      setStudioFullscreen(true);
                    }}
                  >
                    <Maximize2 className="lu-xs" />
                  </button>
                </div>
                <div className="cp-tile-meta">
                  <div className="cp-tile-title-row">
                    <div className="cp-tile-title" title={it.title}>
                      {it.title}
                    </div>
                    <button
                      type="button"
                      className="tile-open-btn"
                      title={it.kind === "link" ? `在新标签页打开：${it.url}` : `在资源管理器定位：${it.path}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (it.kind === "link") {
                          window.open(it.url, "_blank", "noopener,noreferrer");
                        } else {
                          void revealProjectTarget(project.manifest.project_id, it.title, it.path);
                        }
                      }}
                    >
                      {it.kind === "link" ? <ExternalLink className="lu-xs" /> : <FolderOpen className="lu-xs" />}
                    </button>
                  </div>
                  <div className="cp-tile-sub mono">
                    <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }} title={loc}>
                      {loc}
                    </span>
                    <span style={{ flexShrink: 0 }}>{itemSpec(it)}</span>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      </div>
      <div className={`studio-card ${studioFullscreen ? "is-fullscreen" : ""}`}>
        <Suspense fallback={<div className="studio-stage" />}>
          <Studio key={`${cp.id}/${item.id}`} project={project} cp={cp} item={item} anns={anns} />
        </Suspense>
      </div>
    </div>
  );
}

function counts(cp: Checkpoint) {
  const n = (kind: DeliverableItem["kind"]) => cp.items.filter((i) => i.kind === kind).length;
  return [
    n("video") ? `${n("video")} 视频` : "",
    n("image") ? `${n("image")} 截图` : "",
    n("link") ? "Demo 入口" : "",
    n("audio") ? `${n("audio")} 音频` : "",
    n("3d") ? `${n("3d")} 3D` : "",
  ]
    .filter(Boolean)
    .join(" · ");
}

function MountedAssetRow({
  project,
  record,
  status,
  onUnstage,
}: {
  project: ProjectSnapshot;
  record: ProjectAsset;
  status: ProjectCopyStatus | undefined;
  onUnstage: (uid: string, name: string) => void;
}) {
  const manifest = useManifest(record.uid).data;
  const { pickAsset, openAssets } = useStore.getState();
  const name = manifest?.name ?? record.uid;
  const version = record.uid.slice(record.uid.lastIndexOf("@") + 1);
  const pill =
    record.state === "pending" ? (
      <span className="pill info">待复制</span>
    ) : status?.drift_status === "modified" ? (
      <span className="pill warn">项目内已修改</span>
    ) : status?.drift_status === "missing" ? (
      <span className="pill warn">副本缺失</span>
    ) : (
      <span className="pill ok">未修改</span>
    );
  const jump = () => {
    pickAsset(record.uid);
    openAssets();
  };
  return (
    <div
      className="mounted-row"
      style={{ flexDirection: "column", alignItems: "stretch", gap: 6, padding: "9px 10px" }}
    >
      <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
        <div className="mini-sw" onClick={jump} style={{ cursor: "pointer" }}>
          <AssetThumb uid={record.uid} shape={manifest ? shapeOf(manifest) : "grid"} p={0.4} />
        </div>
        <div style={{ flex: 1, minWidth: 0, cursor: "pointer" }} onClick={jump}>
          <div style={{ fontWeight: 580, fontSize: 12, color: "var(--ink)" }}>
            {name}{" "}
            <span className="mono" style={{ color: "var(--ink-3)", fontWeight: 400, fontSize: 10.5 }}>
              v{version}
            </span>
          </div>
          <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)" }}>
            {record.state === "pending" ? "zornu.json · 等待 Agent 确认目录后复制" : record.copied_to}
          </div>
        </div>
        {pill}
      </div>
      <div style={{ fontSize: 11, color: "var(--ink-2)", display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <span>{record.note ?? ""}</span>
        {record.state === "pending" ? (
          <span style={{ display: "inline-flex", gap: 4, flexShrink: 0 }}>
            <button
              type="button"
              className="btn btn-soft btn-sm"
              style={{ height: 22, padding: "0 7px", fontSize: 10.5 }}
              title="复制提示词让 Agent 确认目录后调用 zornu_asset_checkout"
              onClick={() =>
                void copyText(
                  `请与我确认放置目录后，调用 zornu_asset_checkout 将 ${record.uid}（${name}）物理复制到项目 ${project.workspace_dir} 的合适子目录。`,
                  "已复制检出说明，可粘贴给 Agent 执行",
                )
              }
            >
              <span>复制检出说明</span>
            </button>
            <button
              type="button"
              className="icon-btn"
              style={{ width: 22, height: 22 }}
              title="移出待复制清单"
              onClick={() => onUnstage(record.uid, name)}
            >
              <X className="lu lu-sm" />
            </button>
          </span>
        ) : status?.drift_status === "modified" ? (
          <button
            type="button"
            className="btn btn-soft btn-sm"
            style={{ height: 22, padding: "0 7px", fontSize: 10.5, flexShrink: 0 }}
            title="复制提示词让 Agent 将此修改版打包入库"
            onClick={() =>
              void copyText(
                `请按 zornu-onboarder 流程，将项目 ${project.workspace_dir}/${record.copied_to} 中修改成熟的「${name}」（源 ${record.uid}）整理打包为新版本资产并调用 zornu_asset_register 入库。`,
                "已复制打包入库说明，可粘贴给 Agent 执行",
              )
            }
          >
            <span>复制入库说明</span>
          </button>
        ) : null}
      </div>
    </div>
  );
}

export function ProjectRightRail() {
  const board = useBoard();
  const tab = useStore((s) => s.rightTab);
  const selected = useStore((s) => s.selected);
  const { setRightTab, selectCheckpoint, select, selectItem, requestSeek, removeDraft, clearDrafts, openModal, openAssets, toast } =
    useStore.getState();
  const refresh = useRefreshProject();

  const timelineScrollRef = useRef<HTMLDivElement>(null);
  const [canScrollUp, setCanScrollUp] = useState(false);
  const [canScrollDown, setCanScrollDown] = useState(false);
  const [timelineOverflow, setTimelineOverflow] = useState(false);

  const syncTimelineScroll = useCallback(() => {
    const el = timelineScrollRef.current;
    if (!el) return;
    const maxTop = el.scrollHeight - el.clientHeight;
    setTimelineOverflow(maxTop > 8);
    setCanScrollUp(el.scrollTop > 10);
    setCanScrollDown(maxTop - el.scrollTop > 10);
  }, []);

  const cpCount = board?.cps.length ?? 0;
  const activeCpId = board?.cp?.id ?? null;

  useEffect(() => {
    syncTimelineScroll();
    const el = timelineScrollRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => syncTimelineScroll());
    ro.observe(el);
    return () => ro.disconnect();
  }, [cpCount, activeCpId, tab, syncTimelineScroll]);

  if (!board) return <div className="insp-scroll" />;
  const { project, timeline, cps, cp, anns, notes } = board;
  const id = project.manifest.project_id;
  const assets = project.manifest.assets;
  const pending = assets.filter((a) => a.state === "pending").length;

  const jumpTimelineTop = () => {
    timelineScrollRef.current?.scrollTo({ top: 0, behavior: "smooth" });
  };

  const jumpTimelineBottom = () => {
    const el = timelineScrollRef.current;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  };

  const focus = (a: AnnView) => {
    selectItem(a.itemId);
    select(a.key);
    switch (a.anchor.kind) {
      case "spatial2d": {
        const targetSec = a.anchor.video_frame?.time_sec ?? a.draft?.captureTimeSec;
        if (targetSec !== undefined) requestSeek(a.itemId, targetSec);
        break;
      }
      case "video_range":
      case "audio_range":
        requestSeek(a.itemId, a.anchor.start_sec, a.anchor.end_sec);
        break;
      case "surface3d":
        break;
    }
  };

  async function setAllStatus(nextStatus: "open" | "resolved") {
    if (!cp) return;
    try {
      await api.setCheckpointFeedbackStatus(id, cp.id, nextStatus);
      refresh(id);
      toast(
        nextStatus === "resolved"
          ? `已将 ${cpCode(cp, cps)} 的批注标为已解决`
          : `已将 ${cpCode(cp, cps)} 的批注重新标为待处理`,
      );
    } catch (error) {
      toast(`操作失败：${errorText(error)}`);
    }
  }

  async function toggleNoteStatus(a: AnnView) {
    if (a.draft) return;
    const nextStatus = a.status === "resolved" ? "open" : "resolved";
    try {
      await api.updateFeedbackStatus(id, a.key, nextStatus);
      refresh(id);
      toast(`批注 #${a.seq} 已标为${nextStatus === "resolved" ? "已解决" : "待处理"}`);
    } catch (error) {
      toast(`更新状态失败：${errorText(error)}`);
    }
  }

  async function removeNote(a: AnnView) {
    if (a.draft) {
      removeDraft(a.key);
      return;
    }
    try {
      await api.deleteFeedback(id, a.key);
      if (useStore.getState().selected === a.key) select(null);
      refresh(id);
      toast(`已删除批注 #${a.seq}`);
    } catch (error) {
      toast(`删除批注失败：${errorText(error)}`);
    }
  }

  async function unstage(uid: string, name: string) {
    try {
      await api.unstage(id, uid);
      refresh(id);
      toast(`已从《${project.manifest.name}》待复制清单移出「${name}」`);
    } catch (error) {
      toast(`写入 zornu.json 失败：${errorText(error)}`);
    }
  }

  const drafts = anns.filter((a) => a.draft);
  const open = anns.filter((a) => a.status === "open");
  const resolved = anns.filter((a) => a.status === "resolved");

  return (
    <>
      <div className="insp-top">
        <div style={{ display: "flex", alignItems: "center", gap: 8, flex: 1, minWidth: 0 }}>
          <Seg
            value={tab}
            options={[
              ["timeline", `阶段时间轴 (${cps.length})`],
              ["assets", `项目资产 (${assets.length}${pending ? ` · ${pending}待复制` : ""})`],
            ]}
            onChange={setRightTab}
          />
        </div>
      </div>
      {tab === "timeline" ? (
        <div className="insp-split-panes">
          {/* 上半区：独立滚动的阶段时间轴（占据更多纵向空间，默认折叠仅选中展开，含置顶/触底悬浮跳转） */}
          <section className={`insp-pane-timeline ${cp && anns.length > 0 ? "with-feedback" : "expanded"}`}>
            <div className="insp-pane-head">
              <div className="sec-label" style={{ width: "100%" }}>
                <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }} title={timeline.name}>
                  {timeline.name} · 阶段 ({cps.length})
                </span>
                {cp && (
                  <span className="mono" style={{ color: "var(--ink-3)", fontWeight: 500, flexShrink: 0 }}>
                    当前 {cpCode(cp, cps)}
                  </span>
                )}
              </div>
            </div>

            <div
              ref={timelineScrollRef}
              className={`insp-pane-scroll ${timelineOverflow ? "has-float-nav" : ""}`}
              onScroll={syncTimelineScroll}
            >
              {cps.length ? (
                <div className="cp-timeline">
                  <div className="cp-spine" />
                  {cps.map((node, index) => {
                    const isActive = node.id === cp?.id;
                    const openNotes = notes.filter((n) => n.checkpoint_id === node.id && n.status === "open").length;
                    const isUnread = node.id === project.unread_checkpoint_id;
                    return (
                      <div key={node.id} className={`cp-node-wrap ${isActive ? "active" : "collapsed"}`}>
                        <span className="cp-dot" />
                        <button
                          type="button"
                          className={`cp-node-card ${isActive ? "" : "compact"}`}
                          onClick={() => selectCheckpoint(index === 0 ? null : node.id)}
                        >
                          {isActive ? (
                            <>
                              <div className="cp-node-top">
                                <span className="mono" style={{ fontWeight: 600, color: "var(--ink-2)" }}>
                                  {cpCode(node, cps)} · {relTime(node.created_at)}
                                </span>
                                <span style={{ display: "inline-flex", alignItems: "center", gap: 5 }}>
                                  {openNotes > 0 && (
                                    <span
                                      className="pill neutral mono"
                                      style={{ height: 17, padding: "0 5px", fontSize: 10, color: "var(--brand)" }}
                                    >
                                      {openNotes} 批注
                                    </span>
                                  )}
                                  {isUnread && <span className="dot pulse" style={{ background: "var(--brand)" }} />}
                                  <span
                                    title={node.starred ? "里程碑节点" : "普通节点"}
                                    style={{ color: node.starred ? "var(--warn)" : "var(--ink-4)", display: "inline-flex" }}
                                  >
                                    <Star className="lu lu-sm" />
                                  </span>
                                </span>
                              </div>
                              <div className="cp-node-title">{node.title}</div>
                              {node.summary && <div className="cp-node-desc">{node.summary}</div>}
                              <div className="cp-node-counts mono">{counts(node)}</div>
                            </>
                          ) : (
                            <div className="cp-compact-row">
                              <span className="cp-compact-code mono">{cpCode(node, cps)}</span>
                              <span className="cp-compact-title" title={node.title}>
                                {node.title}
                              </span>
                              <span className="cp-compact-meta">
                                {openNotes > 0 && (
                                  <span className="cp-compact-ann mono" title={`${openNotes} 条待处理批注`}>
                                    {openNotes}
                                  </span>
                                )}
                                {isUnread && <span className="dot pulse" style={{ background: "var(--brand)" }} />}
                                {node.starred && (
                                  <Star className="lu-xs" style={{ color: "var(--warn)", flexShrink: 0 }} />
                                )}
                                <span className="cp-compact-time mono">{relTime(node.created_at)}</span>
                              </span>
                            </div>
                          )}
                        </button>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
                  尚无阶段节点。Agent 完成阶段工作后调用 zornu_project_push 即会出现在此处。
                </div>
              )}
            </div>

            {timelineOverflow && (
              <div className="timeline-float-nav" role="group" aria-label="时间轴快速定位">
                <button
                  type="button"
                  className="timeline-jump-btn"
                  disabled={!canScrollUp}
                  title="一键跳到顶部最新处"
                  onClick={jumpTimelineTop}
                >
                  <ArrowUpToLine className="lu-sm" />
                </button>
                <button
                  type="button"
                  className="timeline-jump-btn"
                  disabled={!canScrollDown}
                  title="一键跳到底部最早节点"
                  onClick={jumpTimelineBottom}
                >
                  <ArrowDownToLine className="lu-sm" />
                </button>
              </div>
            )}
          </section>

          {/* 下半区：独立滚动的当前阶段批注清单 */}
          {cp && (
            <section className={`insp-pane-feedback ${anns.length > 0 ? "has-items" : "empty"}`}>
              <div className="insp-pane-head">
                <div className="sec-label" style={{ width: "100%" }}>
                  <span>
                    {cpCode(cp, cps)} 批注清单 ({anns.length})
                  </span>
                  <span style={{ display: "inline-flex", gap: 8 }}>
                    {drafts.length > 0 && (
                      <button type="button" style={{ color: "var(--ink-3)", fontWeight: 500 }} onClick={() => clearDrafts(id, cp.id)}>
                        清空草稿
                      </button>
                    )}
                    {open.length > 0 ? (
                      <button type="button" style={{ color: "var(--ink-3)", fontWeight: 500 }} onClick={() => void setAllStatus("resolved")}>
                        标为已解决
                      </button>
                    ) : resolved.length > 0 ? (
                      <button type="button" style={{ color: "var(--ink-3)", fontWeight: 500 }} onClick={() => void setAllStatus("open")}>
                        标为待处理
                      </button>
                    ) : null}
                  </span>
                </div>
              </div>

              <div className="insp-pane-scroll">
                {anns.length ? (
                  <div className="fb-card-list">
                    {anns.map((a) => {
                      const target = cp.items.find((i) => i.id === a.itemId);
                      return (
                        <div key={a.key} className={`fb-row ${selected === a.key ? "active" : ""}`} onClick={() => focus(a)}>
                          <div className="fb-row-hdr">
                            <span style={{ display: "inline-flex", alignItems: "center", gap: 5, minWidth: 0, flex: 1 }}>
                              <span className="ann-num-tag mono">#{a.seq}</span>
                              <span
                                style={{ fontWeight: 560, color: "var(--ink-2)", whiteSpace: "nowrap", overflow: "hidden", textOverflow: "ellipsis" }}
                              >
                                {target?.title ?? a.itemId}
                              </span>
                            </span>
                            {a.draft ? (
                              <button
                                type="button"
                                className="icon-btn"
                                style={{ width: 18, height: 18, flexShrink: 0 }}
                                title="删除此条草稿"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  removeDraft(a.key);
                                }}
                              >
                                <X className="lu lu-sm" />
                              </button>
                            ) : (
                              <span style={{ display: "inline-flex", alignItems: "center", gap: 4, flexShrink: 0 }}>
                                <button
                                  type="button"
                                  className={`pill fb-status-btn ${a.status === "resolved" ? "ok" : "info"}`}
                                  title={a.status === "resolved" ? "点击切换为待处理" : "点击标为已解决"}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void toggleNoteStatus(a);
                                  }}
                                >
                                  {a.status === "resolved" ? "已解决" : "待处理"}
                                </button>
                                <button
                                  type="button"
                                  className="icon-btn fb-del-btn"
                                  title="删除此条批注"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    void removeNote(a);
                                  }}
                                >
                                  <Trash2 className="lu-xs" />
                                </button>
                              </span>
                            )}
                          </div>
                          <div className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)" }}>
                            {anchorLabel(a.anchor)}
                          </div>
                          <div className="fb-row-note">
                            {a.note || (
                              <span style={{ color: "var(--ink-3)" }}>
                                {a.draft ? "（在下方输入框填写修改要求并提交…）" : "（未填写修改要求）"}
                              </span>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <div style={{ padding: "10px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
                    点选画面、音频波形或 3D 模型即可添加修改标记。
                  </div>
                )}
              </div>
            </section>
          )}
        </div>
      ) : (
        <div className="insp-scroll">
          <div className="mounted-stack">
            {assets.map((record) => {
              const status =
                record.state === "copied"
                  ? project.asset_statuses.find((s) => s.uid === record.uid && s.copied_to === record.copied_to)
                  : undefined;
              return (
                <MountedAssetRow
                  key={`${record.uid}/${record.state === "copied" ? record.copied_to : ""}`}
                  project={project}
                  record={record}
                  status={status}
                  onUnstage={(uid, name) => void unstage(uid, name)}
                />
              );
            })}
            {!assets.length && (
              <div style={{ padding: "11px 12px", borderRadius: 8, background: "var(--well)", fontSize: 11.5, color: "var(--ink-3)" }}>
                项目尚未关联资产。点击下方「搜索添加资产」写入待复制清单。
              </div>
            )}
          </div>
        </div>
      )}
      <div className="insp-foot">
        {tab === "timeline" ? (
          <button type="button" className="btn btn-primary" onClick={() => openModal("feedback")}>
            <Send className="lu lu-sm" />
            <span>复制修改说明 ({anns.filter((a) => a.status !== "resolved").length})</span>
          </button>
        ) : (
          <>
            <button type="button" className="btn btn-primary" onClick={() => openModal("picker")}>
              <Plus className="lu lu-sm" />
              <span>搜索添加资产</span>
            </button>
            <button type="button" className="btn btn-soft" onClick={openAssets} title="切回资产库全屏浏览">
              <LayoutGrid className="lu lu-sm" />
            </button>
          </>
        )}
      </div>
    </>
  );
}
