import { ApiError, api, projectFileUrl } from "../api/client";
import { useFeedback, useProject } from "../api/queries";
import { exportDualPng, grabVideoFrame, loadImage, type FrameSource } from "../lib/annotate";
import { useStore, type Draft } from "../store";
import type {
  Checkpoint,
  DeliverableItem,
  FeedbackAnchor,
  FeedbackNote,
  ProjectManifest,
  ProjectSnapshot,
  ProjectTimeline,
} from "../types/generated";

export const DEFAULT_TIMELINE_ID = "main";
export const DEFAULT_TIMELINE_NAME = "默认时间线";

export const cpTimelineId = (cp: Checkpoint): string => cp.timeline_id ?? DEFAULT_TIMELINE_ID;

export function timelinesFor(manifest: ProjectManifest): ProjectTimeline[] {
  const list = manifest.timelines ?? [];
  if (list.length === 0) {
    return [{ id: DEFAULT_TIMELINE_ID, name: DEFAULT_TIMELINE_NAME, archived: false }];
  }
  const out = [...list];
  if (
    manifest.checkpoints.some((c) => cpTimelineId(c) === DEFAULT_TIMELINE_ID) &&
    !out.some((t) => t.id === DEFAULT_TIMELINE_ID)
  ) {
    out.unshift({ id: DEFAULT_TIMELINE_ID, name: DEFAULT_TIMELINE_NAME, archived: false });
  }
  for (const cp of manifest.checkpoints) {
    const tid = cpTimelineId(cp);
    if (!out.some((t) => t.id === tid)) {
      out.push({ id: tid, name: tid, archived: false });
    }
  }
  return out;
}

export function resolveActiveTimeline(
  manifest: ProjectManifest,
  preferredId: string | null | undefined,
  lastMap: Record<string, string>,
): ProjectTimeline {
  const timelines = timelinesFor(manifest);
  if (preferredId) {
    const hit = timelines.find((t) => t.id === preferredId);
    if (hit) return hit;
  }
  const remembered = lastMap[manifest.project_id];
  if (remembered) {
    const hit = timelines.find((t) => t.id === remembered);
    if (hit) return hit;
  }
  const latestCp = manifest.checkpoints[0];
  if (latestCp) {
    const hit = timelines.find((t) => t.id === cpTimelineId(latestCp) && !t.archived);
    if (hit) return hit;
  }
  return timelines.find((t) => !t.archived) ?? timelines[0]!;
}

export interface AnnView {
  key: string;
  seq: number;
  itemId: string;
  anchor: FeedbackAnchor;
  note: string;
  status: "open" | "resolved" | "draft";
  draft?: Draft;
  record?: FeedbackNote;
}

export interface BoardContext {
  project: ProjectSnapshot;
  timelines: ProjectTimeline[];
  timeline: ProjectTimeline;
  cps: Checkpoint[];
  cp: Checkpoint | undefined;
  item: DeliverableItem | undefined;
  anns: AnnView[];
  notes: FeedbackNote[];
}

export function annsFor(project: ProjectSnapshot, cp: Checkpoint, notes: readonly FeedbackNote[], drafts: readonly Draft[]) {
  const persisted = notes.filter((n) => n.checkpoint_id === cp.id).sort((a, b) => a.seq_num - b.seq_num);
  const max = persisted.reduce((m, n) => Math.max(m, n.seq_num), 0);
  const own = drafts.filter((d) => d.projectId === project.manifest.project_id && d.cpId === cp.id);
  return [
    ...persisted.map(
      (n): AnnView => ({
        key: n.id,
        seq: n.seq_num,
        itemId: n.item_id,
        anchor: n.anchor,
        note: n.note,
        status: n.status,
        record: n,
      }),
    ),
    ...own.map(
      (d, i): AnnView => ({
        key: d.key,
        seq: max + i + 1,
        itemId: d.itemId,
        anchor: d.anchor,
        note: d.note,
        status: "draft",
        draft: d,
      }),
    ),
  ];
}

export function useBoard(): BoardContext | null {
  const projectId = useStore((s) => s.projectId);
  const timelineId = useStore((s) => s.timelineId);
  const lastTimelineByProject = useStore((s) => s.lastTimelineByProject);
  const cpId = useStore((s) => s.cpId);
  const itemId = useStore((s) => s.itemId);
  const drafts = useStore((s) => s.drafts);
  const project = useProject(projectId).data;
  const notes = useFeedback(projectId).data ?? [];
  if (!project) return null;
  const timelines = timelinesFor(project.manifest);
  const timeline = resolveActiveTimeline(project.manifest, timelineId, lastTimelineByProject);
  const cps = project.manifest.checkpoints.filter((c) => cpTimelineId(c) === timeline.id);
  const cp = cps.find((c) => c.id === cpId) ?? cps[0];
  const item = cp ? (cp.items.find((i) => i.id === itemId) ?? cp.items.find((i) => i.kind === "video") ?? cp.items[0]) : undefined;
  return { project, timelines, timeline, cps, cp, item, anns: cp ? annsFor(project, cp, notes, drafts) : [], notes };
}

async function frameSource(project: ProjectSnapshot, item: DeliverableItem, draft: Draft): Promise<FrameSource | null> {
  if (draft.anchor.kind !== "spatial2d") return null;
  const frozen = draft.captureBlob ?? (draft.captureReady ? await draft.captureReady : undefined);
  if (frozen) {
    const bitmap = await createImageBitmap(frozen);
    return { image: bitmap, width: bitmap.width, height: bitmap.height, close: () => bitmap.close() };
  }
  if (item.kind === "image") {
    const img = await loadImage(projectFileUrl(project.manifest.project_id, item.path));
    return { image: img, width: img.naturalWidth, height: img.naturalHeight };
  }
  if (item.kind === "video") {
    const atSec = draft.anchor.video_frame?.time_sec ?? draft.captureTimeSec ?? 0;
    const video = await grabVideoFrame(projectFileUrl(project.manifest.project_id, item.path), atSec);
    return { image: video, width: video.videoWidth, height: video.videoHeight };
  }
  return null;
}

/**
 * 提交草稿：向服务端拉取当前节点最新已持久化序号计算 nextSeq，
 * 使合成图上的 #N 与数据库 seq_num / ann_N_marked.png 严格一致；并发冲突时自动重绘重试。
 */
export async function submitDraft(project: ProjectSnapshot, cp: Checkpoint, ann: AnnView) {
  const draft = ann.draft;
  const item = cp.items.find((i) => i.id === ann.itemId);
  if (!draft || !item) throw new Error("批注草稿已失效");
  const projectId = project.manifest.project_id;
  const source = await frameSource(project, item, draft);
  try {
    for (let attempt = 0; attempt < 2; attempt++) {
      const latest = await api.feedback(projectId, cp.id);
      const targetSeq = latest.reduce((m, n) => Math.max(m, n.seq_num), 0) + 1;
      const form = new FormData();
      form.set("item_id", draft.itemId);
      form.set("anchor_json", JSON.stringify(draft.anchor));
      form.set("note", draft.note.trim());
      form.set("expected_seq", String(targetSeq));
      if (source && draft.anchor.kind === "spatial2d") {
        const { raw, marked } = await exportDualPng(source, draft.anchor.shape, targetSeq);
        form.set("raw.png", raw, "raw.png");
        form.set("marked.png", marked, "marked.png");
      }
      try {
        return await api.addFeedback(projectId, cp.id, form);
      } catch (error) {
        if (error instanceof ApiError && error.status === 409 && attempt === 0) continue;
        throw error;
      }
    }
    throw new Error("批注序号冲突，请重试");
  } finally {
    source?.close?.();
  }
}
