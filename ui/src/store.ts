import { create } from "zustand";
import type { UploadEntry } from "./lib/dropFiles";
import type { Cond, DimKey } from "./lib/meta";
import type { FeedbackAnchor, MatchMode, ProjectEntry } from "./types/generated";

export type View = "assets" | "project";
export type AnnTool = "browse" | "pin" | "rect" | "arrow" | "pen" | "eyedropper" | "ruler" | "pin3d";
export type ModalName = "import" | "keys" | "feedback" | "picker" | "spotlight" | "index" | "settings" | "asset";
export type VpMode = "model" | "image" | "axis" | "3d" | "rig" | "quad";

/** 尚未提交的批注草稿；提交后由后端分配序号并落盘双图。 */
export interface Draft {
  key: string;
  projectId: string;
  cpId: string;
  itemId: string;
  anchor: FeedbackAnchor;
  note: string;
  /** 创建草稿瞬间冻结的原始画面（Demo 抓拍或暂停视频当前帧），杜绝跨帧/回退 0s 截错图。 */
  captureBlob?: Blob;
  captureReady?: Promise<Blob>;
  /** 视频在缺少帧率元数据下打点时保留的播放秒数。 */
  captureTimeSec?: number;
}

export interface Capture {
  blob: Blob;
  url: string;
  width: number;
  height: number;
}

export interface ToastItem {
  id: number;
  msg: string;
  action?: { label: string; run: () => void };
}

export interface CommandConfirm {
  projectId: string;
  workspaceDir: string;
  entry: ProjectEntry & { kind: "command" };
}

interface Seek {
  itemId: string;
  sec: number;
  end?: number;
  nonce: number;
}

interface Store {
  theme: "light" | "dark";
  view: View;
  projectId: string | null;
  /** 当前选中的任务时间线 ID；null 时自动落入该项目上次停留或最近活跃的时间线。 */
  timelineId: string | null;
  lastTimelineByProject: Record<string, string>;
  expandedProjects: Record<string, boolean>;
  /** null 表示跟随当前时间线最新阶段节点。 */
  cpId: string | null;
  itemId: string | null;
  rightTab: "timeline" | "assets";
  tool: AnnTool;
  selected: string | null;
  drafts: Draft[];
  captures: Record<string, Capture>;
  seek: Seek | null;
  query: string;
  filters: Cond[];
  matchMode: MatchMode;
  layout: "grid" | "list";
  scale: number;
  cpScale: number;
  selectedUid: string | null;
  coverRev: number;
  inspTab: "spec" | "guide";
  vpMode: VpMode | null;
  studioFullscreen: boolean;
  modal: ModalName | null;
  droppedFiles: UploadEntry[];
  confirm: CommandConfirm | null;
  running: Record<string, boolean>;
  picker: DOMRect | null;
  filterPop: { dim: DimKey; anchor: DOMRect } | null;
  credentialUrl: string | null;
  toasts: ToastItem[];

  toggleTheme: () => void;
  openAssets: () => void;
  openProject: (id: string, cpId?: string | null, tab?: "timeline" | "assets", timelineId?: string | null) => void;
  selectTimeline: (projectId: string, timelineId: string, cpId?: string | null) => void;
  toggleProjectExpand: (projectId: string) => void;
  selectCheckpoint: (cpId: string | null) => void;
  selectItem: (itemId: string, tool?: AnnTool) => void;
  setTool: (tool: AnnTool) => void;
  select: (key: string | null) => void;
  addDraft: (draft: Omit<Draft, "key" | "note">) => void;
  undoDraftStroke: (key: string) => void;
  updateDraft: (key: string, note: string) => void;
  removeDraft: (key: string) => void;
  clearDrafts: (projectId: string, cpId: string) => void;
  setCapture: (key: string, capture: Capture | null) => void;
  requestSeek: (itemId: string, sec: number, end?: number) => void;
  setRightTab: (tab: "timeline" | "assets") => void;

  setQuery: (q: string) => void;
  toggleValue: (dim: DimKey, value: string) => void;
  cycleOp: (dim: DimKey) => void;
  removeDim: (dim: DimKey) => void;
  setRole: (role: string | null) => void;
  resetFilters: () => void;
  toggleMatchMode: () => void;
  setLayout: (layout: "grid" | "list") => void;
  setScale: (scale: number) => void;
  setCpScale: (scale: number) => void;
  pickAsset: (uid: string | null) => void;
  openAssetDetail: (uid: string) => void;
  bumpCoverRev: () => void;
  setInspTab: (tab: "spec" | "guide") => void;
  setVpMode: (mode: VpMode) => void;
  setStudioFullscreen: (full: boolean) => void;

  openModal: (modal: ModalName) => void;
  openImportWithFiles: (files: UploadEntry[]) => void;
  consumeDroppedFiles: () => void;
  closeModal: () => void;
  setConfirm: (confirm: CommandConfirm | null) => void;
  setRunning: (key: string, running: boolean) => void;
  setPicker: (anchor: DOMRect | null) => void;
  setFilterPop: (pop: { dim: DimKey; anchor: DOMRect } | null) => void;
  setCredentialUrl: (url: string | null) => void;
  toast: (msg: string, action?: ToastItem["action"]) => void;
  dismissToast: (id: number) => void;
}

let toastSeq = 0;
let draftSeq = 0;

const initialTheme = (): "light" | "dark" => (localStorage.getItem("zornu-theme") === "dark" ? "dark" : "light");
const initialCpScale = (): number => {
  const n = Number(localStorage.getItem("zornu-cp-scale"));
  return Number.isInteger(n) && n >= 1 && n <= 5 ? n : 3;
};
const initialLastTimelines = (): Record<string, string> => {
  try {
    const raw = localStorage.getItem("zornu-project-timelines");
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return Object.fromEntries(
        Object.entries(parsed).filter((entry): entry is [string, string] => typeof entry[1] === "string"),
      );
    }
  } catch {
    // Ignore corrupted local preference
  }
  return {};
};

export const captureKey = (projectId: string, cpId: string, itemId: string) => `${projectId}/${cpId}/${itemId}`;

function isSamePenDraftTarget(existing: Draft, incoming: Omit<Draft, "key" | "note">): boolean {
  if (
    existing.projectId !== incoming.projectId ||
    existing.cpId !== incoming.cpId ||
    existing.itemId !== incoming.itemId
  ) {
    return false;
  }
  if (existing.anchor.kind !== "spatial2d" || incoming.anchor.kind !== "spatial2d") return false;
  if (existing.anchor.shape.tool !== "pen" || incoming.anchor.shape.tool !== "pen") return false;
  if (incoming.captureBlob !== undefined && existing.captureBlob !== incoming.captureBlob) return false;
  const vfA = existing.anchor.video_frame;
  const vfB = incoming.anchor.video_frame;
  if (!vfA && !vfB) return true;
  if (!vfA || !vfB) return false;
  if (vfA.frame != null && vfB.frame != null) {
    return vfA.frame === vfB.frame;
  }
  return Math.abs(vfA.time_sec - vfB.time_sec) < 0.02;
}

export const useStore = create<Store>()((set, get) => ({
  theme: initialTheme(),
  view: "assets",
  projectId: null,
  timelineId: null,
  lastTimelineByProject: initialLastTimelines(),
  expandedProjects: {},
  cpId: null,
  itemId: null,
  rightTab: "timeline",
  tool: "browse",
  selected: null,
  drafts: [],
  captures: {},
  seek: null,
  query: "",
  filters: [],
  matchMode: "all",
  layout: "grid",
  scale: 3,
  cpScale: initialCpScale(),
  selectedUid: null,
  coverRev: 0,
  inspTab: "guide",
  vpMode: null,
  studioFullscreen: false,
  modal: null,
  droppedFiles: [],
  confirm: null,
  running: {},
  picker: null,
  filterPop: null,
  credentialUrl: null,
  toasts: [],

  toggleTheme: () => {
    const theme = get().theme === "dark" ? "light" : "dark";
    localStorage.setItem("zornu-theme", theme);
    set({ theme });
  },
  openAssets: () => set({ view: "assets", picker: null, filterPop: null, studioFullscreen: false }),
  openProject: (id, cpId = null, tab, timelineId) =>
    set((s) => {
      const nextTimeline = timelineId !== undefined ? timelineId : (s.lastTimelineByProject[id] ?? null);
      const nextMap =
        nextTimeline !== null ? { ...s.lastTimelineByProject, [id]: nextTimeline } : s.lastTimelineByProject;
      if (nextTimeline !== null) {
        localStorage.setItem("zornu-project-timelines", JSON.stringify(nextMap));
      }
      return {
        view: "project",
        projectId: id,
        timelineId: nextTimeline,
        lastTimelineByProject: nextMap,
        expandedProjects: { ...s.expandedProjects, [id]: true },
        cpId,
        itemId: null,
        tool: "browse",
        selected: null,
        picker: null,
        filterPop: null,
        studioFullscreen: false,
        rightTab: tab ?? s.rightTab,
      };
    }),
  selectTimeline: (projectId, timelineId, cpId = null) =>
    set((s) => {
      const nextMap = { ...s.lastTimelineByProject, [projectId]: timelineId };
      localStorage.setItem("zornu-project-timelines", JSON.stringify(nextMap));
      return {
        view: "project",
        projectId,
        timelineId,
        lastTimelineByProject: nextMap,
        expandedProjects: { ...s.expandedProjects, [projectId]: true },
        cpId,
        itemId: null,
        tool: "browse",
        selected: null,
        picker: null,
        filterPop: null,
        studioFullscreen: false,
        rightTab: "timeline",
      };
    }),
  toggleProjectExpand: (projectId) =>
    set((s) => ({
      expandedProjects: {
        ...s.expandedProjects,
        [projectId]: !(s.expandedProjects[projectId] ?? s.projectId === projectId),
      },
    })),
  selectCheckpoint: (cpId) => set({ cpId, itemId: null, tool: "browse", selected: null }),
  selectItem: (itemId, tool = "browse") => set({ itemId, tool, selected: null }),
  setTool: (tool) => set({ tool }),
  select: (selected) => set({ selected }),
  addDraft: (draft) => {
    set((s) => {
      if (draft.anchor.kind === "spatial2d" && draft.anchor.shape.tool === "pen") {
        const incomingPen = draft.anchor.shape;
        let matchIdx = -1;
        for (let i = s.drafts.length - 1; i >= 0; i--) {
          if (isSamePenDraftTarget(s.drafts[i]!, draft)) {
            matchIdx = i;
            break;
          }
        }
        if (matchIdx >= 0) {
          const target = s.drafts[matchIdx]!;
          if (target.anchor.kind === "spatial2d" && target.anchor.shape.tool === "pen") {
            const nextStrokes = [
              ...(target.anchor.shape.strokes ?? []),
              incomingPen.points,
              ...(incomingPen.strokes ?? []),
            ];
            const updated: Draft = {
              ...target,
              anchor: {
                ...target.anchor,
                shape: {
                  tool: "pen",
                  points: target.anchor.shape.points,
                  strokes: nextStrokes,
                },
              },
            };
            const drafts = [...s.drafts];
            drafts[matchIdx] = updated;
            return { drafts, selected: target.key };
          }
        }
      }
      const key = `draft-${++draftSeq}`;
      return { drafts: [...s.drafts, { ...draft, key, note: "" }], selected: key };
    });
  },
  undoDraftStroke: (key) =>
    set((s) => {
      const hit = s.drafts.find((d) => d.key === key);
      if (!hit) return {};
      if (hit.anchor.kind === "spatial2d" && hit.anchor.shape.tool === "pen") {
        const extra = hit.anchor.shape.strokes ?? [];
        if (extra.length > 0) {
          const nextExtra = extra.slice(0, -1);
          return {
            drafts: s.drafts.map((d) =>
              d.key === key && d.anchor.kind === "spatial2d" && d.anchor.shape.tool === "pen"
                ? {
                    ...d,
                    anchor: {
                      ...d.anchor,
                      shape: {
                        tool: "pen",
                        points: d.anchor.shape.points,
                        ...(nextExtra.length > 0 ? { strokes: nextExtra } : {}),
                      },
                    },
                  }
                : d,
            ),
          };
        }
      }
      return {
        drafts: s.drafts.filter((d) => d.key !== key),
        selected: s.selected === key ? null : s.selected,
      };
    }),
  updateDraft: (key, note) => set((s) => ({ drafts: s.drafts.map((d) => (d.key === key ? { ...d, note } : d)) })),
  removeDraft: (key) =>
    set((s) => ({ drafts: s.drafts.filter((d) => d.key !== key), selected: s.selected === key ? null : s.selected })),
  clearDrafts: (projectId, cpId) =>
    set((s) => ({ drafts: s.drafts.filter((d) => d.projectId !== projectId || d.cpId !== cpId) })),
  setCapture: (key, capture) =>
    set((s) => {
      const captures = { ...s.captures };
      const previous = captures[key];
      if (previous) URL.revokeObjectURL(previous.url);
      if (capture) captures[key] = capture;
      else delete captures[key];
      return { captures };
    }),
  requestSeek: (itemId, sec, end) =>
    set((s) => ({ seek: { itemId, sec, ...(end === undefined ? {} : { end }), nonce: (s.seek?.nonce ?? 0) + 1 } })),
  setRightTab: (rightTab) => set({ rightTab }),

  setQuery: (query) => set({ query }),
  toggleValue: (dim, value) =>
    set((s) => {
      const existing = s.filters.find((f) => f.dim === dim);
      if (!existing) return { filters: [...s.filters, { dim, op: "in", values: [value] }] };
      const values = existing.values.includes(value)
        ? existing.values.filter((v) => v !== value)
        : [...existing.values, value];
      if (!values.length) return { filters: s.filters.filter((f) => f.dim !== dim) };
      const op = values.length === 1 && existing.op === "all" ? "in" : existing.op;
      return { filters: s.filters.map((f) => (f.dim === dim ? { ...f, values, op } : f)) };
    }),
  cycleOp: (dim) =>
    set((s) => ({
      filters: s.filters.map((f) => {
        if (f.dim !== dim) return f;
        const tagDim = dim === "domain" || dim === "style" || dim === "mood" || dim === "spec";
        const op =
          tagDim && f.values.length > 1
            ? f.op === "in"
              ? "all"
              : f.op === "all"
                ? "not_in"
                : "in"
            : f.op === "in"
              ? "not_in"
              : "in";
        return { ...f, op };
      }),
    })),
  removeDim: (dim) => set((s) => ({ filters: s.filters.filter((f) => f.dim !== dim) })),
  setRole: (role) =>
    set((s) => {
      const rest = s.filters.filter((f) => f.dim !== "role");
      return {
        view: "assets",
        filters: role ? [{ dim: "role", op: "in", values: [role] }, ...rest] : rest,
      };
    }),
  resetFilters: () => set({ filters: [], matchMode: "all", query: "", filterPop: null }),
  toggleMatchMode: () => set((s) => ({ matchMode: s.matchMode === "all" ? "any" : "all" })),
  setLayout: (layout) => set({ layout }),
  setScale: (scale) => set({ scale: Math.max(1, Math.min(5, scale)) }),
  setCpScale: (scale) => {
    const cpScale = Math.max(1, Math.min(5, scale));
    localStorage.setItem("zornu-cp-scale", String(cpScale));
    set({ cpScale });
  },
  pickAsset: (selectedUid) => set((s) => (s.selectedUid === selectedUid ? {} : { selectedUid, vpMode: null })),
  openAssetDetail: (selectedUid) =>
    set({ selectedUid, modal: "asset", vpMode: null, picker: null, filterPop: null }),
  bumpCoverRev: () => set((s) => ({ coverRev: s.coverRev + 1 })),
  setInspTab: (inspTab) => set({ inspTab }),
  setVpMode: (vpMode) => set({ vpMode }),
  setStudioFullscreen: (studioFullscreen) => set({ studioFullscreen }),

  openModal: (modal) => set({ modal, picker: null, filterPop: null }),
  openImportWithFiles: (droppedFiles) => set({ modal: "import", droppedFiles, picker: null, filterPop: null }),
  consumeDroppedFiles: () => set({ droppedFiles: [] }),
  closeModal: () => set({ modal: null, droppedFiles: [], confirm: null }),
  setConfirm: (confirm) => set({ confirm }),
  setRunning: (key, running) => set((s) => ({ running: { ...s.running, [key]: running } })),
  setPicker: (picker) => set({ picker, filterPop: null }),
  setFilterPop: (filterPop) => set({ filterPop, picker: null }),
  setCredentialUrl: (credentialUrl) => set({ credentialUrl }),
  toast: (msg, action) => {
    const id = ++toastSeq;
    set((s) => ({ toasts: [...s.toasts, { id, msg, ...(action ? { action } : {}) }] }));
    window.setTimeout(() => get().dismissToast(id), 2800);
  },
  dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
}));
