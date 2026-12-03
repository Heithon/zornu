import { useQueryClient } from "@tanstack/react-query";
import {
  Archive,
  Camera,
  Check,
  ChevronLeft,
  ChevronRight,
  Code2,
  Copy,
  FileText,
  Film,
  FolderOpen,
  Image as ImageIcon,
  KeyRound,
  Layers,
  Maximize2,
  Music,
  Pause,
  Pencil,
  Play,
  Plus,
  Repeat,
  Star,
  Trash2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ChangeEvent } from "react";
import { api, archiveUrl, assetFileUrl } from "../../api/client";
import {
  qk,
  useAssetDetail,
  useAssetTextFile,
  useGuide,
  useManifest,
  useProjects,
  useProviders,
  useRefreshProject,
  useTags,
} from "../../api/queries";
import { errorText } from "../../lib/format";
import { CATEGORIES, FORM_META, MOD_META, ROLES, ROLE_META, projectUses, shapeOf, tagLabel } from "../../lib/meta";
import { useStore } from "../../store";
import type {
  AssetDetailInfo,
  AssetManifest,
  AssetMetadataPatch,
  AssetPreviewItem,
  AssetRole,
  Category,
  ControlledTag,
  TagFacet,
} from "../../types/generated";
import { ModelView } from "../annotator/LazyModelView";
import { VideoSpeedControl, clampVideoRate, isTypingElement } from "../annotator/Stage2D";
import { OrbitPreview } from "../assets/AssetInspector";
import { PreviewCanvas, Seg, copyText } from "../common";

const TAG_FACETS: readonly TagFacet[] = ["题材", "风格", "氛围", "特性"];

function normalizeTagInput(facet: TagFacet, raw: string): ControlledTag | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const colonIdx = trimmed.indexOf(":") >= 0 ? trimmed.indexOf(":") : trimmed.indexOf("：");
  if (colonIdx > 0) {
    const maybeFacet = trimmed.slice(0, colonIdx).trim() as TagFacet;
    const body = trimmed.slice(colonIdx + 1).trim();
    if (TAG_FACETS.includes(maybeFacet) && body && !body.includes(":") && !body.includes("：")) {
      return `${maybeFacet}:${body}`;
    }
  }
  const cleanBody = trimmed.replace(/[:：]/g, "").trim();
  if (!cleanBody) return null;
  return `${facet}:${cleanBody}`;
}

const STATUS_TEXT = {
  unconfigured: "未配置",
  invalid: "验证失败",
  configured: "已配置",
  verified: "已验证",
} as const;

type StageTab = "model" | "video" | "audio" | "gallery" | "code" | "guide" | "axis" | "quad";
type RightPaneTab = "spec" | "files" | "guide";
type BackdropTone = "checker" | "dark" | "light";

const MODEL_EXTS = new Set(["glb", "gltf"]);
const VIDEO_EXTS = new Set(["mp4", "webm", "mov", "mkv", "m4v"]);
const AUDIO_EXTS = new Set(["wav", "mp3", "flac", "ogg", "m4a", "aac"]);
const CODE_EXTS = new Set([
  "py",
  "js",
  "mjs",
  "cjs",
  "ts",
  "tsx",
  "jsx",
  "json",
  "toml",
  "yaml",
  "yml",
  "glsl",
  "wgsl",
  "vert",
  "frag",
  "sh",
  "ps1",
  "html",
  "css",
  "lua",
  "cs",
  "gd",
  "rs",
  "txt",
  "md",
]);

function extOf(path: string): string {
  const idx = path.lastIndexOf(".");
  return idx >= 0 ? path.slice(idx + 1).toLowerCase() : "";
}

function shortName(path: string): string {
  return path.replace(/^files\//, "");
}

function formatBytes(bytes: number | undefined): string {
  if (bytes === undefined) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatSec(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "00:00";
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function AssetDetailModal() {
  const uid = useStore((s) => s.selectedUid);
  const closeModal = useStore((s) => s.closeModal);
  const manifestQuery = useManifest(uid);
  const detailQuery = useAssetDetail(uid, uid !== null);

  if (!uid) return null;

  if (manifestQuery.isPending) {
    return (
      <div style={{ padding: "48px 24px", textAlign: "center", color: "var(--ink-3)", fontSize: 12.5 }}>
        正在读取资产 <span className="mono">{uid}</span>…
      </div>
    );
  }

  if (!manifestQuery.data) {
    return (
      <div style={{ padding: 20 }}>
        <div className="dlg-top">
          <div className="dlg-title">读取资产失败</div>
          <button type="button" className="icon-btn" onClick={closeModal}>
            <X className="lu" />
          </button>
        </div>
        <div style={{ color: "var(--danger)", fontSize: 12 }}>{errorText(manifestQuery.error)}</div>
      </div>
    );
  }

  return (
    <AssetStudioBody
      key={uid}
      uid={uid}
      manifest={manifestQuery.data}
      detail={detailQuery.data ?? null}
    />
  );
}

function AssetStudioBody({
  uid,
  manifest,
  detail,
}: {
  uid: string;
  manifest: AssetManifest;
  detail: AssetDetailInfo | null;
}) {
  const client = useQueryClient();
  const refreshProjects = useRefreshProject();
  const { closeModal, openProject, setPicker, openModal, openAssetDetail, bumpCoverRev, toggleValue, openAssets, toast } =
    useStore.getState();
  const projects = useProjects().data ?? [];
  const providers = useProviders().data ?? [];
  const allTags = useTags().data ?? [];
  const guide = useGuide(uid, true);

  const fm = FORM_META[manifest.form];
  const rm = ROLE_META[manifest.role];
  const shape = shapeOf(manifest);
  const uses = projectUses(projects, uid);

  const filePaths = useMemo(() => manifest.files.map((f) => f.path), [manifest.files]);
  const modelFiles = useMemo(() => filePaths.filter((p) => MODEL_EXTS.has(extOf(p))), [filePaths]);
  const videoFiles = useMemo(() => filePaths.filter((p) => VIDEO_EXTS.has(extOf(p))), [filePaths]);
  const audioFiles = useMemo(() => filePaths.filter((p) => AUDIO_EXTS.has(extOf(p))), [filePaths]);
  const codeFiles = useMemo(
    () => [...filePaths.filter((p) => CODE_EXTS.has(extOf(p))), "asset.json"],
    [filePaths],
  );
  const previews = detail?.previews ?? [];
  const wire3d = manifest.modality === "3d" || ["car", "robot", "city", "blocks"].includes(shape);

  const availableTabs = useMemo<Array<[StageTab, string]>>(() => {
    const out: Array<[StageTab, string]> = [];
    if (modelFiles.length > 0) out.push(["model", "3D 交互视口"]);
    if (videoFiles.length > 0) out.push(["video", "视频试看"]);
    if (audioFiles.length > 0) out.push(["audio", "声波试听"]);
    if (previews.length > 0 || manifest.modality === "2d") out.push(["gallery", `例图画廊 (${previews.length})`]);
    if (manifest.modality === "code" || filePaths.some((p) => CODE_EXTS.has(extOf(p)))) {
      out.push(["code", "源码检视"]);
    }
    if (manifest.modality === "doc" || manifest.role === "skill" || manifest.role === "template") {
      out.push(["guide", manifest.role === "skill" ? "技能规范全文" : "工作流文档"]);
    }
    if (wire3d) {
      out.push(["axis", "空间标尺"]);
      out.push(["quad", "四视图"]);
    }
    if (!out.some(([k]) => k === "gallery")) {
      out.push(["gallery", `例图画廊 (${previews.length})`]);
    }
    if (!out.some(([k]) => k === "guide")) {
      out.push(["guide", "使用指南"]);
    }
    return out;
  }, [modelFiles.length, videoFiles.length, audioFiles.length, previews.length, manifest.modality, manifest.role, filePaths, wire3d]);

  const defaultStage = useMemo<StageTab>(() => {
    if (manifest.modality === "3d" && modelFiles.length > 0) return "model";
    if (manifest.modality === "video" && videoFiles.length > 0) return "video";
    if (manifest.modality === "audio" && audioFiles.length > 0) return "audio";
    if (manifest.modality === "code") return "code";
    if (manifest.modality === "doc" || manifest.role === "skill" || manifest.role === "template") return "guide";
    if (modelFiles.length > 0) return "model";
    if (videoFiles.length > 0) return "video";
    if (audioFiles.length > 0) return "audio";
    if (previews.length > 0) return "gallery";
    if (wire3d) return "axis";
    return "guide";
  }, [manifest.modality, manifest.role, modelFiles.length, videoFiles.length, audioFiles.length, previews.length, wire3d]);

  const [stageTab, setStageTab] = useState<StageTab>(defaultStage);
  const [rightTab, setRightTab] = useState<RightPaneTab>("spec");
  const [selectedModel, setSelectedModel] = useState<string>(modelFiles[0] ?? "");
  const [selectedVideo, setSelectedVideo] = useState<string>(videoFiles[0] ?? "");
  const [selectedAudio, setSelectedAudio] = useState<string>(audioFiles[0] ?? "");
  const [selectedCode, setSelectedCode] = useState<string>(codeFiles[0] ?? "asset.json");
  const [selectedPreviewKey, setSelectedPreviewKey] = useState<string | null>(null);
  const [backdrop, setBackdrop] = useState<BackdropTone>("checker");
  const [zoom, setZoom] = useState<number>(1);
  const [imgDim, setImgDim] = useState<{ w: number; h: number } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [busyCover, setBusyCover] = useState(false);

  /* 铅笔内联快速编辑状态：名称 / 规格说明与标签 / AGENT_GUIDE.md 文档 */
  const [savingMeta, setSavingMeta] = useState(false);
  const [editingName, setEditingName] = useState(false);
  const [draftName, setDraftName] = useState(manifest.name);

  const [editingSpec, setEditingSpec] = useState(false);
  const [draftSummary, setDraftSummary] = useState(manifest.summary);
  const [draftRole, setDraftRole] = useState<AssetRole>(manifest.role);
  const [draftCategory, setDraftCategory] = useState<Category>(manifest.category);
  const [draftTags, setDraftTags] = useState<ControlledTag[]>(manifest.tags);
  const [tagFacet, setTagFacet] = useState<TagFacet>("风格");
  const [tagInput, setTagInput] = useState("");

  const [editingGuide, setEditingGuide] = useState(false);
  const [draftGuide, setDraftGuide] = useState("");

  const facetTagSuggestions = useMemo(
    () => allTags.filter((t) => t.startsWith(`${tagFacet}:`) && !draftTags.includes(t)),
    [allTags, tagFacet, draftTags],
  );

  const joinBtnRef = useRef<HTMLButtonElement>(null);
  const uploadInputRef = useRef<HTMLInputElement>(null);
  const filmstripRef = useRef<HTMLDivElement>(null);

  const activeStage: StageTab = availableTabs.some(([k]) => k === stageTab) ? stageTab : (availableTabs[0]?.[0] ?? "gallery");

  const activePreview: AssetPreviewItem | undefined = useMemo(() => {
    if (!previews.length) return undefined;
    if (selectedPreviewKey) {
      const hit = previews.find((p) => p.key === selectedPreviewKey);
      if (hit) return hit;
    }
    return previews.find((p) => p.is_primary) ?? previews[0];
  }, [previews, selectedPreviewKey]);

  const activePreviewIndex = useMemo(() => {
    if (!activePreview) return -1;
    return previews.findIndex((p) => p.key === activePreview.key);
  }, [previews, activePreview]);

  function selectPreview(key: string) {
    setSelectedPreviewKey(key);
    setImgDim(null);
    setZoom(1);
    setStageTab("gallery");
  }

  function stepPreview(delta: -1 | 1) {
    if (previews.length <= 1 || activePreviewIndex < 0) return;
    const nextIndex = (activePreviewIndex + delta + previews.length) % previews.length;
    const target = previews[nextIndex];
    if (target) selectPreview(target.key);
  }

  useEffect(() => {
    if (activeStage !== "gallery" || !activePreview) return;
    const selectedEl = filmstripRef.current?.querySelector<HTMLElement>(".filmstrip-item.selected");
    selectedEl?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [activeStage, activePreview]);

  useEffect(() => {
    if (activeStage !== "gallery" || previews.length <= 1 || activePreviewIndex < 0) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (useStore.getState().picker) return;
      const target = e.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT")
      ) {
        return;
      }
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        e.stopImmediatePropagation();
        const prev = previews[(activePreviewIndex - 1 + previews.length) % previews.length];
        if (prev) selectPreview(prev.key);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        e.stopImmediatePropagation();
        const next = previews[(activePreviewIndex + 1) % previews.length];
        if (next) selectPreview(next.key);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [activeStage, previews, activePreviewIndex]);

  const provider = manifest.auth ? providers.find(([d]) => d.provider === manifest.auth?.provider) : undefined;
  const providerStatus = provider?.[1];
  const keyMissing =
    manifest.auth != null && (providerStatus === undefined || providerStatus === "unconfigured" || providerStatus === "invalid");

  async function revealFolder(relPath?: string) {
    try {
      const res = await api.revealAsset(uid, relPath ?? null);
      if (res.opened) {
        toast(relPath ? `已在资源管理器定位 ${relPath}` : "已在本地资源管理器打开资产目录");
      } else {
        await copyText(res.path, "当前服务由 AI 隔离终端启动，无法直接弹窗；已自动复制本机路径");
      }
    } catch (error) {
      toast(`打开目录失败：${errorText(error)}`);
    }
  }

  async function makePrimary(key: string) {
    if (busyCover) return;
    setBusyCover(true);
    try {
      const next = await api.setPrimaryPreview(uid, key);
      client.setQueryData(qk.assetDetail(uid), next);
      bumpCoverRev();
      toast("已更新资产封面主图");
    } catch (error) {
      toast(`设置主图失败：${errorText(error)}`);
    } finally {
      setBusyCover(false);
    }
  }

  async function handleUploadPreviews(e: ChangeEvent<HTMLInputElement>) {
    const files = Array.from(e.target.files ?? []);
    e.target.value = "";
    if (!files.length) return;
    setBusyCover(true);
    try {
      let latest: AssetDetailInfo | null = null;
      for (let i = 0; i < files.length; i++) {
        const file = files[i]!;
        const setAsPrimary = previews.length === 0 && i === 0;
        latest = await api.uploadAssetPreview(uid, file, setAsPrimary);
      }
      if (latest) {
        client.setQueryData(qk.assetDetail(uid), latest);
        const added = latest.previews[latest.previews.length - 1];
        if (added) {
          setSelectedPreviewKey(added.key);
          setStageTab("gallery");
        }
        bumpCoverRev();
        toast(`已添加 ${files.length} 张例图${previews.length === 0 ? "并设为主图" : ""}`);
      }
    } catch (error) {
      toast(`上传例图失败：${errorText(error)}`);
    } finally {
      setBusyCover(false);
    }
  }

  async function handleRemoveExtraPreview(item: AssetPreviewItem) {
    if (item.source !== "extra" || busyCover) return;
    const name = item.key.replace(/^extra\//, "");
    setBusyCover(true);
    try {
      const next = await api.deleteAssetPreview(uid, name);
      client.setQueryData(qk.assetDetail(uid), next);
      if (selectedPreviewKey === item.key) setSelectedPreviewKey(null);
      bumpCoverRev();
      toast(`已移除例图 ${item.label}`);
    } catch (error) {
      toast(`移除例图失败：${errorText(error)}`);
    } finally {
      setBusyCover(false);
    }
  }

  async function handleCaptureVideoFrame(blob: Blob) {
    setBusyCover(true);
    try {
      const file = new File([blob], `frame_${Date.now()}.png`, { type: "image/png" });
      const next = await api.uploadAssetPreview(uid, file, true);
      client.setQueryData(qk.assetDetail(uid), next);
      if (next.primary_key) setSelectedPreviewKey(next.primary_key);
      bumpCoverRev();
      toast("已截取当前视频画面并设为资产主图");
    } catch (error) {
      toast(`截取封面失败：${errorText(error)}`);
    } finally {
      setBusyCover(false);
    }
  }

  async function confirmPermanentDelete() {
    if (deleting) return;
    setDeleting(true);
    try {
      await api.deleteAsset(uid);
      setPicker(null);
      closeModal();
      useStore.getState().pickAsset(null);
      void client.invalidateQueries({ queryKey: ["search"] });
      void client.invalidateQueries({ queryKey: ["stats"] });
      refreshProjects();
      toast(`已从资产库永久删除「${manifest.name} v${manifest.version}」`);
    } catch (error) {
      toast(`删除失败：${errorText(error)}`);
      setDeleting(false);
    }
  }

  async function promptKey() {
    if (!manifest.auth) return;
    try {
      const event = await api.promptCredential(manifest.auth.provider);
      useStore.getState().setCredentialUrl(event.url);
      toast("已打开本机安全密钥录入表单");
    } catch (error) {
      toast(`无法发起录入：${errorText(error)}`);
      openModal("keys");
    }
  }

  async function savePatch(patch: AssetMetadataPatch, okMsg: string): Promise<boolean> {
    if (savingMeta) return false;
    setSavingMeta(true);
    try {
      const updated = await api.updateAssetMetadata(uid, patch);
      client.setQueryData(qk.manifest(uid), updated);
      if (patch.guide !== undefined && patch.guide !== null) {
        client.setQueryData(qk.guide(uid), patch.guide);
      }
      void client.invalidateQueries({ queryKey: qk.assetText(uid, "asset.json") });
      void client.invalidateQueries({ queryKey: ["search"] });
      void client.invalidateQueries({ queryKey: ["stats"] });
      void client.invalidateQueries({ queryKey: qk.tags });
      toast(okMsg);
      return true;
    } catch (error) {
      toast(`保存失败：${errorText(error)}`);
      return false;
    } finally {
      setSavingMeta(false);
    }
  }

  function startEditName() {
    setDraftName(manifest.name);
    setEditingName(true);
  }

  async function commitName() {
    const next = draftName.trim();
    if (!next) {
      toast("资产名称不能为空");
      return;
    }
    if (next === manifest.name) {
      setEditingName(false);
      return;
    }
    if (await savePatch({ name: next }, "已更新资产名称")) {
      setEditingName(false);
    }
  }

  function startEditSpec() {
    setDraftSummary(manifest.summary);
    setDraftRole(manifest.role);
    setDraftCategory(manifest.category);
    setDraftTags([...manifest.tags]);
    setTagInput("");
    setEditingSpec(true);
  }

  function addDraftTag(): ControlledTag[] {
    const parsed = normalizeTagInput(tagFacet, tagInput);
    if (!parsed) return draftTags;
    setTagInput("");
    if (draftTags.includes(parsed)) return draftTags;
    const next = [...draftTags, parsed];
    setDraftTags(next);
    return next;
  }

  async function commitSpec() {
    const nextSummary = draftSummary.trim();
    if (!nextSummary) {
      toast("资产说明不能为空");
      return;
    }
    const finalTags = tagInput.trim() ? addDraftTag() : draftTags;
    if (
      await savePatch(
        {
          summary: nextSummary,
          role: draftRole,
          category: draftCategory,
          tags: finalTags,
        },
        "已更新资产说明与规格信息",
      )
    ) {
      setEditingSpec(false);
    }
  }

  function startEditGuide() {
    if (guide.isPending) return;
    setDraftGuide(guide.data ?? "");
    setEditingGuide(true);
  }

  async function commitGuide() {
    if (await savePatch({ guide: draftGuide }, "已保存 AGENT_GUIDE.md 文档")) {
      setEditingGuide(false);
    }
  }

  return (
    <div className="asset-modal-shell">
      {/* 顶栏：身份胶囊 + 快捷动作 */}
      <header className="asset-modal-head">
        <div className="asset-modal-title-group">
          <span className="pill neutral">
            <fm.icon className="lu lu-sm" />
            <span>{fm.label}</span>
          </span>
          <span className="pill neutral">
            <rm.icon className="lu lu-sm" />
            <span>{rm.label}</span>
          </span>
          <span className="pill neutral">{MOD_META[manifest.modality]}</span>
          {editingName ? (
            <div className="inline-name-edit">
              <input
                type="text"
                className="inline-name-input"
                value={draftName}
                autoFocus
                disabled={savingMeta}
                onChange={(e) => setDraftName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void commitName();
                  } else if (e.key === "Escape") {
                    e.stopPropagation();
                    setEditingName(false);
                  }
                }}
              />
              <button
                type="button"
                className="btn btn-primary btn-sm"
                style={{ height: 26, padding: "0 8px" }}
                disabled={savingMeta || !draftName.trim()}
                title="保存名称 (Enter)"
                onClick={() => void commitName()}
              >
                <Check className="lu-xs" />
              </button>
              <button
                type="button"
                className="icon-btn"
                style={{ width: 26, height: 26 }}
                disabled={savingMeta}
                title="取消 (Esc)"
                onClick={() => setEditingName(false)}
              >
                <X className="lu-xs" />
              </button>
            </div>
          ) : (
            <>
              <h2 className="asset-modal-title">{manifest.name}</h2>
              <button
                type="button"
                className="pencil-btn"
                title="修改资产名称"
                onClick={startEditName}
              >
                <Pencil className="lu-xs" />
              </button>
            </>
          )}
          <span className="mono asset-modal-ver">v{manifest.version}</span>
          <button
            type="button"
            className="micro-tag mono"
            style={{ cursor: "pointer" }}
            title="点击复制资产唯一标识"
            onClick={() => void copyText(uid, `已复制 ${uid}`)}
          >
            {uid}
          </button>
        </div>
        <div className="asset-modal-actions">
          <button
            type="button"
            className="btn btn-soft btn-sm"
            title={detail?.storage_dir ? `在资源管理器打开：${detail.storage_dir}` : "在本地资源管理器中打开资产目录"}
            onClick={() => void revealFolder()}
          >
            <FolderOpen className="lu lu-sm" />
            <span>打开文件夹</span>
          </button>
          <button
            type="button"
            className="btn btn-soft btn-sm"
            title="复制给 Agent 使用的 @id@version 引用"
            onClick={() => void copyText(`@${uid}（${manifest.name}）`, `已复制「@${uid}」引用`)}
          >
            <Copy className="lu lu-sm" />
            <span>复制引用</span>
          </button>
          <a
            className="btn btn-soft btn-sm"
            href={archiveUrl(uid)}
            download={`${uid}.zornu.zip`}
            title="导出包含依赖的自包含 .zornu.zip 分享包"
          >
            <Archive className="lu lu-sm" />
            <span>导出包</span>
          </a>
          <button type="button" className="icon-btn" onClick={closeModal} title="关闭 (ESC)">
            <X className="lu" />
          </button>
        </div>
      </header>

      {/* 主体：左侧大空间多模态预览台 + 右侧精炼规格与项目操作栏 */}
      <div className="asset-modal-body">
        <div className="asset-stage-col">
          {/* 视图模式切换条 */}
          <div className="asset-stage-bar">
            <div className="asset-stage-tabs">
              {availableTabs.map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  className={`vp-pill ${activeStage === key ? "on" : ""}`}
                  onClick={() => setStageTab(key)}
                >
                  {key === "model" && <Layers className="lu-xs" />}
                  {key === "video" && <Film className="lu-xs" />}
                  {key === "audio" && <Music className="lu-xs" />}
                  {key === "gallery" && <ImageIcon className="lu-xs" />}
                  {key === "code" && <Code2 className="lu-xs" />}
                  {key === "guide" && <FileText className="lu-xs" />}
                  <span>{label}</span>
                </button>
              ))}
            </div>

            {/* 特定模态的辅助工具条 */}
            {activeStage === "model" && modelFiles.length > 1 && (
              <select
                className="asset-mini-select mono"
                value={selectedModel}
                onChange={(e) => setSelectedModel(e.target.value)}
              >
                {modelFiles.map((m) => (
                  <option key={m} value={m}>
                    {shortName(m)}
                  </option>
                ))}
              </select>
            )}

            {activeStage === "gallery" && activePreview && (
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                {imgDim && (
                  <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
                    {imgDim.w} × {imgDim.h} px
                  </span>
                )}
                <div className="asset-mini-group">
                  {(
                    [
                      ["checker", "棋盘"],
                      ["dark", "暗底"],
                      ["light", "亮底"],
                    ] as const
                  ).map(([tone, label]) => (
                    <button
                      key={tone}
                      type="button"
                      className={`asset-mini-btn ${backdrop === tone ? "on" : ""}`}
                      onClick={() => setBackdrop(tone)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <div className="asset-mini-group">
                  <button
                    type="button"
                    className="asset-mini-btn"
                    title="缩小"
                    onClick={() => setZoom((z) => Math.max(0.5, +(z - 0.25).toFixed(2)))}
                  >
                    <ZoomOut className="lu-xs" />
                  </button>
                  <button type="button" className="asset-mini-btn mono" onClick={() => setZoom(1)} title="重置为 100%">
                    {Math.round(zoom * 100)}%
                  </button>
                  <button
                    type="button"
                    className="asset-mini-btn"
                    title="放大"
                    onClick={() => setZoom((z) => Math.min(3, +(z + 0.25).toFixed(2)))}
                  >
                    <ZoomIn className="lu-xs" />
                  </button>
                </div>
              </div>
            )}
          </div>

          {/* 核心大画布舞台 */}
          <div className={`asset-stage-canvas tone-${backdrop}`}>
            {activeStage === "model" && selectedModel ? (
              <ModelView
                url={assetFileUrl(uid, selectedModel)}
                fallback={<PreviewCanvas shape={shape} options={{ mode: "axis" }} />}
              />
            ) : activeStage === "video" && selectedVideo ? (
              <VideoAssetStage
                uid={uid}
                files={videoFiles}
                selected={selectedVideo}
                onSelect={setSelectedVideo}
                busyCover={busyCover}
                onCaptureCover={(blob) => void handleCaptureVideoFrame(blob)}
              />
            ) : activeStage === "audio" && selectedAudio ? (
              <AudioAssetStage
                uid={uid}
                files={audioFiles}
                selected={selectedAudio}
                onSelect={setSelectedAudio}
              />
            ) : activeStage === "code" ? (
              <CodeAssetStage
                uid={uid}
                files={codeFiles}
                selected={selectedCode}
                onSelect={setSelectedCode}
                onReveal={(rel) => void revealFolder(rel)}
              />
            ) : activeStage === "guide" ? (
              <GuideAssetStage
                manifest={manifest}
                guideText={guide.data ?? ""}
                loading={guide.isPending}
                dependencies={detail?.dependencies ?? []}
                editing={editingGuide}
                draftGuide={draftGuide}
                saving={savingMeta}
                onChangeDraft={setDraftGuide}
                onStartEdit={startEditGuide}
                onCancelEdit={() => setEditingGuide(false)}
                onSaveEdit={() => void commitGuide()}
                onOpenAsset={openAssetDetail}
              />
            ) : activeStage === "axis" || activeStage === "quad" ? (
              <OrbitPreview shape={shape} mode={activeStage} />
            ) : activePreview ? (
              <div className="asset-gallery-viewer">
                <div className="asset-gallery-scroll">
                  <img
                    key={activePreview.url}
                    src={activePreview.url}
                    alt={activePreview.label}
                    style={{
                      transform: `scale(${zoom})`,
                      transformOrigin: "center center",
                      transition: "transform 0.15s ease",
                    }}
                    onLoad={(e) => {
                      setImgDim({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight });
                    }}
                  />
                </div>
                {previews.length > 1 && (
                  <>
                    <button
                      type="button"
                      className="asset-gallery-nav prev"
                      aria-label="上一张例图"
                      title={`上一张 (${((activePreviewIndex - 1 + previews.length) % previews.length) + 1}/${previews.length} · ←)`}
                      onClick={() => stepPreview(-1)}
                    >
                      <ChevronLeft className="lu" />
                    </button>
                    <button
                      type="button"
                      className="asset-gallery-nav next"
                      aria-label="下一张例图"
                      title={`下一张 (${((activePreviewIndex + 1) % previews.length) + 1}/${previews.length} · →)`}
                      onClick={() => stepPreview(1)}
                    >
                      <ChevronRight className="lu" />
                    </button>
                  </>
                )}
                <div className="asset-gallery-overlay">
                  {activePreview.is_primary ? (
                    <span className="pill ok">
                      <Check className="lu lu-sm" />
                      <span>当前封面主图</span>
                    </span>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-primary btn-sm"
                      disabled={busyCover}
                      onClick={() => void makePrimary(activePreview.key)}
                    >
                      <Star className="lu lu-sm" />
                      <span>设为主图</span>
                    </button>
                  )}
                  {activePreview.source === "extra" && (
                    <button
                      type="button"
                      className="btn btn-card btn-sm"
                      disabled={busyCover}
                      onClick={() => void handleRemoveExtraPreview(activePreview)}
                      title="删除这张补充例图"
                    >
                      <Trash2 className="lu lu-sm" />
                      <span>移除例图</span>
                    </button>
                  )}
                </div>
              </div>
            ) : (
              <div style={{ width: "100%", height: "100%", position: "relative" }}>
                <OrbitPreview shape={shape} mode="axis" />
              </div>
            )}
          </div>

          {/* 底部例图胶片栏（支持查看各个例图与上传补充例图） */}
          <div className="asset-filmstrip">
            <div className="asset-filmstrip-label">
              <span>例图与封面 ({previews.length})</span>
            </div>
            <div ref={filmstripRef} className="asset-filmstrip-track">
              {previews.map((item) => {
                const isSelected = activeStage === "gallery" && activePreview?.key === item.key;
                return (
                  <div
                    key={item.key}
                    className={`filmstrip-item ${isSelected ? "selected" : ""}`}
                    onClick={() => selectPreview(item.key)}
                    title={`${item.label}${item.is_primary ? "（当前主图）" : ""}`}
                  >
                    <img src={item.url} alt={item.label} loading="lazy" />
                    {item.is_primary && <span className="filmstrip-badge primary">主图</span>}
                  </div>
                );
              })}
              <button
                type="button"
                className="filmstrip-add"
                disabled={busyCover}
                onClick={() => uploadInputRef.current?.click()}
                title="从本机上传新例图或渲染图（不改动原资产包文件校验）"
              >
                <Plus className="lu" />
                <span>添加例图</span>
              </button>
              <input
                ref={uploadInputRef}
                type="file"
                accept="image/png,image/jpeg,image/webp,image/svg+xml,image/gif,image/bmp"
                multiple
                hidden
                onChange={(e) => void handleUploadPreviews(e)}
              />
            </div>
          </div>
        </div>

        {/* 右侧信息与操作栏 */}
        <aside className="asset-side-col">
          <div style={{ padding: "0 0 10px" }}>
            <Seg
              value={rightTab}
              options={[
                ["spec", "规格概览"],
                ["files", `文件 (${manifest.files.length})`],
                ["guide", "说明"],
              ]}
              onChange={setRightTab}
            />
          </div>

          <div className="asset-side-scroll">
            {rightTab === "spec" && (
              <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                {editingSpec ? (
                  <div className="asset-meta-editor">
                    <div>
                      <label className="meta-field-label">资产说明</label>
                      <textarea
                        className="meta-textarea"
                        rows={3}
                        value={draftSummary}
                        autoFocus
                        disabled={savingMeta}
                        placeholder="一句话描述资产用途与适用场景…"
                        onChange={(e) => setDraftSummary(e.target.value)}
                        onKeyDown={(e) => {
                          if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                            e.preventDefault();
                            void commitSpec();
                          } else if (e.key === "Escape") {
                            e.stopPropagation();
                            setEditingSpec(false);
                          }
                        }}
                      />
                    </div>

                    <div className="meta-grid-2">
                      <div>
                        <label className="meta-field-label">角色类型</label>
                        <select
                          className="meta-select"
                          value={draftRole}
                          disabled={savingMeta}
                          onChange={(e) => setDraftRole(e.target.value as AssetRole)}
                        >
                          {ROLES.map((r) => (
                            <option key={r} value={r}>
                              {ROLE_META[r].label}
                            </option>
                          ))}
                        </select>
                      </div>
                      <div>
                        <label className="meta-field-label">所属分类</label>
                        <select
                          className="meta-select"
                          value={draftCategory}
                          disabled={savingMeta}
                          onChange={(e) => setDraftCategory(e.target.value as Category)}
                        >
                          {CATEGORIES.map((c) => (
                            <option key={c} value={c}>
                              {c}
                            </option>
                          ))}
                        </select>
                      </div>
                    </div>

                    <div>
                      <label className="meta-field-label">受控标签</label>
                      {draftTags.length > 0 && (
                        <div style={{ display: "flex", flexWrap: "wrap", gap: 4, marginBottom: 6 }}>
                          {draftTags.map((tag) => (
                            <span key={tag} className="meta-tag-chip">
                              <span>{tag}</span>
                              <button
                                type="button"
                                disabled={savingMeta}
                                title="移除标签"
                                onClick={() => setDraftTags((prev) => prev.filter((x) => x !== tag))}
                              >
                                <X className="lu-xs" />
                              </button>
                            </span>
                          ))}
                        </div>
                      )}
                      <div style={{ display: "flex", gap: 5 }}>
                        <select
                          className="meta-select"
                          style={{ width: 70, flexShrink: 0 }}
                          value={tagFacet}
                          disabled={savingMeta}
                          onChange={(e) => setTagFacet(e.target.value as TagFacet)}
                        >
                          {TAG_FACETS.map((f) => (
                            <option key={f} value={f}>
                              {f}
                            </option>
                          ))}
                        </select>
                        <input
                          type="text"
                          list="asset-edit-tag-options"
                          className="meta-input"
                          value={tagInput}
                          disabled={savingMeta}
                          placeholder="输入或选择词条，回车添加…"
                          onChange={(e) => setTagInput(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              addDraftTag();
                            } else if (e.key === "Escape") {
                              e.stopPropagation();
                              setEditingSpec(false);
                            }
                          }}
                        />
                        <datalist id="asset-edit-tag-options">
                          {facetTagSuggestions.map((t) => (
                            <option key={t} value={tagLabel(t)}>
                              {t}
                            </option>
                          ))}
                        </datalist>
                        <button
                          type="button"
                          className="btn btn-soft btn-sm"
                          style={{ height: 27, padding: "0 7px", flexShrink: 0 }}
                          disabled={savingMeta || !tagInput.trim()}
                          title="添加标签"
                          onClick={() => addDraftTag()}
                        >
                          <Plus className="lu-xs" />
                        </button>
                      </div>
                    </div>

                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginTop: 2 }}>
                      <span style={{ fontSize: 10.5, color: "var(--ink-3)" }}>Ctrl+Enter 保存</span>
                      <div style={{ display: "flex", gap: 6 }}>
                        <button
                          type="button"
                          className="btn btn-soft btn-sm"
                          style={{ height: 25, padding: "0 8px", fontSize: 11 }}
                          disabled={savingMeta}
                          onClick={() => setEditingSpec(false)}
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          style={{ height: 25, padding: "0 9px", fontSize: 11 }}
                          disabled={savingMeta || !draftSummary.trim()}
                          onClick={() => void commitSpec()}
                        >
                          <Check className="lu-xs" />
                          <span>{savingMeta ? "保存中…" : "保存"}</span>
                        </button>
                      </div>
                    </div>
                  </div>
                ) : (
                  <>
                    <div>
                      <div className="editable-block-head" style={{ marginBottom: 4 }}>
                        <span className="editable-block-label">资产说明</span>
                        <button
                          type="button"
                          className="pencil-btn with-label"
                          title="修改资产说明、角色、分类与受控标签"
                          onClick={startEditSpec}
                        >
                          <Pencil className="lu-xs" />
                          <span>编辑</span>
                        </button>
                      </div>
                      <p style={{ fontSize: 12.5, lineHeight: 1.55, color: "var(--ink-2)", margin: 0 }}>
                        {manifest.summary}
                      </p>
                    </div>

                    {manifest.tags.length > 0 ? (
                      <div style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: 5 }}>
                        {manifest.tags.map((tag) => {
                          const colon = tag.indexOf(":");
                          const facet = colon > 0 ? tag.slice(0, colon) : "";
                          const dim =
                            facet === "题材"
                              ? "domain"
                              : facet === "风格"
                                ? "style"
                                : facet === "氛围"
                                  ? "mood"
                                  : facet === "特性"
                                    ? "spec"
                                    : null;
                          return (
                            <button
                              key={tag}
                              type="button"
                              className="micro-tag"
                              style={{ cursor: dim ? "pointer" : "default" }}
                              title={dim ? `按「${tag}」筛选资产库` : tag}
                              onClick={() => {
                                if (!dim) return;
                                closeModal();
                                openAssets();
                                toggleValue(dim, tag);
                              }}
                            >
                              {tagLabel(tag)}
                            </button>
                          );
                        })}
                        <button
                          type="button"
                          className="pencil-btn"
                          style={{ width: 20, height: 20, minWidth: 20 }}
                          title="编辑标签"
                          onClick={startEditSpec}
                        >
                          <Pencil className="lu-xs" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        className="pencil-btn with-label"
                        style={{ alignSelf: "flex-start" }}
                        onClick={startEditSpec}
                      >
                        <Plus className="lu-xs" />
                        <span>添加标签</span>
                      </button>
                    )}
                  </>
                )}

                <dl className="spec-grid">
                  <div className="spec-row">
                    <dt>所属分类</dt>
                    <dd style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                      <span>{manifest.category}</span>
                      {!editingSpec && (
                        <button
                          type="button"
                          className="pencil-btn"
                          style={{ width: 20, height: 20, minWidth: 20 }}
                          title="修改所属分类与角色"
                          onClick={startEditSpec}
                        >
                          <Pencil className="lu-xs" />
                        </button>
                      )}
                    </dd>
                  </div>
                  {manifest.parent_uid && (
                    <div className="spec-row">
                      <dt>派生父资产</dt>
                      <dd>
                        <button
                          type="button"
                          className="micro-tag mono"
                          style={{ cursor: "pointer" }}
                          onClick={() => openAssetDetail(manifest.parent_uid!)}
                        >
                          {manifest.parent_uid}
                        </button>
                      </dd>
                    </div>
                  )}
                  {manifest.spatial_profile && (
                    <>
                      <div className="spec-row">
                        <dt>空间朝向</dt>
                        <dd className="mono">
                          {manifest.spatial_profile.up_axis} 向上 · {manifest.spatial_profile.forward_axis} 正面
                        </dd>
                      </div>
                      <div className="spec-row">
                        <dt>比例与贴地</dt>
                        <dd className="mono">
                          ×{manifest.spatial_profile.unit_scale} · 贴地 {manifest.spatial_profile.ground_offset} m
                        </dd>
                      </div>
                      {manifest.spatial_profile.host_slots && (
                        <div className="spec-row">
                          <dt>挂点槽位</dt>
                          <dd className="mono">{Object.keys(manifest.spatial_profile.host_slots).join(" · ")}</dd>
                        </div>
                      )}
                    </>
                  )}
                  {manifest.execution && (
                    <div className="spec-row">
                      <dt>执行入口</dt>
                      <dd className="mono">
                        {manifest.execution.driver} · {shortName(manifest.execution.entry)}
                      </dd>
                    </div>
                  )}
                  {manifest.requirements && manifest.requirements.runtimes.length > 0 && (
                    <div className="spec-row">
                      <dt>运行环境</dt>
                      <dd className="mono">{manifest.requirements.runtimes.join(" · ")}</dd>
                    </div>
                  )}
                  {manifest.auth && (
                    <div className="spec-row">
                      <dt>API 密钥 ({manifest.auth.provider})</dt>
                      <dd>
                        {keyMissing ? (
                          <button type="button" className="pill warn" onClick={() => void promptKey()}>
                            <KeyRound className="lu lu-sm" />
                            <span>{providerStatus ? STATUS_TEXT[providerStatus] : "未登记"} · 点击录入</span>
                          </button>
                        ) : (
                          providerStatus && <span className="pill ok">{STATUS_TEXT[providerStatus]}</span>
                        )}
                      </dd>
                    </div>
                  )}
                </dl>

                {/* 连接器调用参数表 */}
                {manifest.params && Object.keys(manifest.params).length > 0 && (
                  <div className="asset-subcard">
                    <div className="asset-subcard-title">连接器参数契约</div>
                    {Object.entries(manifest.params).map(([name, spec]) => {
                      if (!spec) return null;
                      return (
                        <div key={name} className="param-row">
                          <div>
                            <span className="mono" style={{ fontWeight: 600, color: "var(--ink)" }}>
                              {name}
                            </span>
                            <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-3)", marginLeft: 6 }}>
                              {spec.type}
                              {spec.unit ? ` (${spec.unit})` : ""}
                            </span>
                          </div>
                          <span className="mono" style={{ fontSize: 10.5, color: "var(--ink-2)" }}>
                            默认 {JSON.stringify(spec.default)}
                            {spec.min !== null && spec.min !== undefined ? ` · [${spec.min}, ${spec.max ?? "∞"}]` : ""}
                          </span>
                        </div>
                      );
                    })}
                  </div>
                )}

                {/* 关联项目状态 */}
                <div className="asset-subcard">
                  <div className="asset-subcard-title">当前使用此资产的项目 ({uses.length})</div>
                  {uses.length > 0 ? (
                    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                      {uses.map(({ project, record }) => (
                        <button
                          key={project.manifest.project_id}
                          type="button"
                          className="asset-proj-row"
                          onClick={() => {
                            closeModal();
                            openProject(project.manifest.project_id, null, "assets");
                          }}
                        >
                          <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                            {project.manifest.name}
                          </span>
                          <span className={`pill ${record.state === "pending" ? "info" : "ok"}`}>
                            {record.state === "pending" ? "待复制" : "已复制"}
                          </span>
                        </button>
                      ))}
                    </div>
                  ) : (
                    <div style={{ fontSize: 11.5, color: "var(--ink-3)" }}>暂未加入任何本地项目</div>
                  )}
                </div>

                {/* 本地存储目录快捷栏 */}
                {detail?.storage_dir && (
                  <div className="asset-subcard">
                    <div className="asset-subcard-title">本地存储路径</div>
                    <div
                      className="mono"
                      style={{
                        fontSize: 10.5,
                        color: "var(--ink-3)",
                        wordBreak: "break-all",
                        lineHeight: 1.45,
                      }}
                    >
                      {detail.storage_dir}
                    </div>
                  </div>
                )}
              </div>
            )}

            {rightTab === "files" && (
              <div style={{ display: "flex", flexDirection: "column", gap: 5 }}>
                {manifest.files.map((f) => {
                  const ext = extOf(f.path);
                  const canCode = CODE_EXTS.has(ext);
                  return (
                    <div key={f.path} className="asset-file-row">
                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div
                          className="mono"
                          style={{
                            fontSize: 11.5,
                            color: "var(--ink)",
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                          title={f.path}
                        >
                          {shortName(f.path)}
                        </div>
                        <div className="mono" style={{ fontSize: 10, color: "var(--ink-3)", marginTop: 1 }}>
                          {formatBytes(detail?.file_sizes[f.path])} · blake3:{f.blake3.slice(0, 10)}…
                        </div>
                      </div>
                      <div style={{ display: "flex", gap: 4, flexShrink: 0 }}>
                        {canCode && (
                          <button
                            type="button"
                            className="btn btn-soft btn-sm"
                            style={{ height: 24, padding: "0 7px", fontSize: 11 }}
                            onClick={() => {
                              setSelectedCode(f.path);
                              setStageTab("code");
                            }}
                          >
                            查看
                          </button>
                        )}
                        <button
                          type="button"
                          className="icon-btn"
                          style={{ width: 24, height: 24 }}
                          title="在本地资源管理器中定位此文件"
                          onClick={() => void revealFolder(f.path)}
                        >
                          <FolderOpen className="lu lu-sm" />
                        </button>
                      </div>
                    </div>
                  );
                })}
                {manifest.files.length === 0 && (
                  <div style={{ padding: "16px 8px", textAlign: "center", fontSize: 11.5, color: "var(--ink-3)" }}>
                    该资产为纯文档蓝图（仅含 AGENT_GUIDE.md 与 asset.json）
                  </div>
                )}
              </div>
            )}

            {rightTab === "guide" && (
              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <div className="editable-block-head">
                  <span className="editable-block-label mono">AGENT_GUIDE.md</span>
                  <div style={{ display: "flex", alignItems: "center", gap: 5 }}>
                    {!editingGuide && (
                      <button
                        type="button"
                        className="pencil-btn with-label"
                        disabled={guide.isPending}
                        title="快速修改 AGENT_GUIDE.md 文档"
                        onClick={startEditGuide}
                      >
                        <Pencil className="lu-xs" />
                        <span>编辑</span>
                      </button>
                    )}
                    {activeStage !== "guide" && (
                      <button
                        type="button"
                        className="pencil-btn with-label"
                        disabled={guide.isPending}
                        title="切换到左侧宽屏视图检视或编辑文档"
                        onClick={() => {
                          setStageTab("guide");
                          if (!editingGuide) startEditGuide();
                        }}
                      >
                        <Maximize2 className="lu-xs" />
                        <span>宽屏</span>
                      </button>
                    )}
                    {!editingGuide && guide.data && (
                      <button
                        type="button"
                        className="pencil-btn with-label"
                        onClick={() => void copyText(guide.data, "已复制 AGENT_GUIDE.md")}
                      >
                        <Copy className="lu-xs" />
                        <span>复制</span>
                      </button>
                    )}
                  </div>
                </div>

                {editingGuide ? (
                  <div style={{ display: "flex", flexDirection: "column", gap: 7 }}>
                    <textarea
                      className="right-guide-editor mono"
                      value={draftGuide}
                      autoFocus
                      disabled={savingMeta}
                      placeholder="编写资产的 AI 使用规范、目录约定与注意事项（Markdown）…"
                      onChange={(e) => setDraftGuide(e.target.value)}
                      onKeyDown={(e) => {
                        if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "s" || e.key === "Enter")) {
                          e.preventDefault();
                          void commitGuide();
                        } else if (e.key === "Escape") {
                          e.stopPropagation();
                          setEditingGuide(false);
                        }
                      }}
                    />
                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                      <span style={{ fontSize: 10.5, color: "var(--ink-3)" }}>Ctrl+S 保存 · Esc 取消</span>
                      <div style={{ display: "flex", gap: 6 }}>
                        <button
                          type="button"
                          className="btn btn-soft btn-sm"
                          style={{ height: 25, padding: "0 8px", fontSize: 11 }}
                          disabled={savingMeta}
                          onClick={() => setEditingGuide(false)}
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          className="btn btn-primary btn-sm"
                          style={{ height: 25, padding: "0 9px", fontSize: 11 }}
                          disabled={savingMeta}
                          onClick={() => void commitGuide()}
                        >
                          <Check className="lu-xs" />
                          <span>{savingMeta ? "保存中…" : "保存"}</span>
                        </button>
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="code-block mono" style={{ maxHeight: "none" }}>
                    {guide.isPending ? "读取 AGENT_GUIDE.md…" : guide.data}
                  </div>
                )}
              </div>
            )}
          </div>

          {/* 二次确认删除提示框 */}
          {confirmDelete && (
            <div className="asset-delete-confirm">
              <div style={{ fontSize: 12, fontWeight: 600, color: "var(--ink)" }}>
                确定永久删除「{manifest.name} v{manifest.version}」？
              </div>
              <div style={{ fontSize: 11, color: "var(--ink-2)", lineHeight: 1.45, marginTop: 3 }}>
                将从本机资产母库移除该版本包与例图。
                {uses.length > 0
                  ? `当前关联了 ${uses.length} 个项目（已物理复制到项目内的副本文件保留不变，待复制挂单将自动移除）。`
                  : "此操作不可撤销。"}
              </div>
              <div style={{ display: "flex", justifyContent: "flex-end", gap: 6, marginTop: 8 }}>
                <button
                  type="button"
                  className="btn btn-soft btn-sm"
                  disabled={deleting}
                  onClick={() => setConfirmDelete(false)}
                >
                  取消
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  style={{ background: "var(--danger)", color: "#FFFFFF" }}
                  disabled={deleting}
                  onClick={() => void confirmPermanentDelete()}
                >
                  <Trash2 className="lu lu-sm" />
                  <span>{deleting ? "正在删除…" : "确认永久删除"}</span>
                </button>
              </div>
            </div>
          )}

          {/* 右栏底部常驻主操作 */}
          <div className="asset-side-foot">
            <button
              ref={joinBtnRef}
              type="button"
              className="btn btn-primary"
              style={{ flex: 1 }}
              onClick={(e) => {
                e.stopPropagation();
                const rect = joinBtnRef.current?.getBoundingClientRect() ?? null;
                setPicker(useStore.getState().picker ? null : rect);
              }}
            >
              <Plus className="lu lu-sm" />
              <span>加入项目{uses.length ? ` (${uses.length})` : ""}</span>
            </button>
            <button
              type="button"
              className="btn btn-soft"
              style={{ color: "var(--danger)" }}
              title="从本机资产母库中删除此资产版本（需二次确认）"
              onClick={() => setConfirmDelete((v) => !v)}
            >
              <Trash2 className="lu lu-sm" />
              <span>删除</span>
            </button>
          </div>
        </aside>
      </div>
    </div>
  );
}

/** 视频资产专属预览与截帧设封面工作台。 */
function VideoAssetStage({
  uid,
  files,
  selected,
  onSelect,
  busyCover,
  onCaptureCover,
}: {
  uid: string;
  files: string[];
  selected: string;
  onSelect: (f: string) => void;
  busyCover: boolean;
  onCaptureCover: (blob: Blob) => void;
}) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [loop, setLoop] = useState(true);
  const [rate, setRate] = useState(1);
  const [meta, setMeta] = useState<{ w: number; h: number; dur: number } | null>(null);

  useEffect(() => {
    if (videoRef.current) videoRef.current.playbackRate = rate;
  }, [rate, selected]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (useStore.getState().picker) return;
      if (isTypingElement(e.target) || isTypingElement(document.activeElement)) return;
      if (e.code === "Space" || e.key === " ") {
        const v = videoRef.current;
        if (!v) return;
        e.preventDefault();
        e.stopPropagation();
        v.playbackRate = rate;
        if (v.paused) void v.play();
        else v.pause();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [rate]);

  function snapFrame() {
    const v = videoRef.current;
    if (!v || !v.videoWidth || !v.videoHeight) return;
    const canvas = document.createElement("canvas");
    canvas.width = v.videoWidth;
    canvas.height = v.videoHeight;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.drawImage(v, 0, 0, canvas.width, canvas.height);
    canvas.toBlob((blob) => {
      if (blob) onCaptureCover(blob);
    }, "image/png");
  }

  return (
    <div className="asset-media-stage">
      <div className="asset-video-wrap">
        <video
          ref={videoRef}
          key={selected}
          src={assetFileUrl(uid, selected)}
          controls
          loop={loop}
          playsInline
          crossOrigin="anonymous"
          onLoadedMetadata={(e) => {
            e.currentTarget.playbackRate = rate;
            setMeta({
              w: e.currentTarget.videoWidth,
              h: e.currentTarget.videoHeight,
              dur: e.currentTarget.duration,
            });
          }}
        />
      </div>
      <div className="asset-media-controls">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          {files.length > 1 && (
            <select className="asset-mini-select mono" value={selected} onChange={(e) => onSelect(e.target.value)}>
              {files.map((f) => (
                <option key={f} value={f}>
                  {shortName(f)}
                </option>
              ))}
            </select>
          )}
          {meta && (
            <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
              {meta.w}×{meta.h} · {formatSec(meta.dur)}
            </span>
          )}
          <VideoSpeedControl rate={rate} align="left" onChange={(next) => setRate(clampVideoRate(next))} />
          <button
            type="button"
            className={`asset-mini-btn ${loop ? "on" : ""}`}
            onClick={() => setLoop((v) => !v)}
            title="循环播放"
          >
            <Repeat className="lu-xs" />
            <span>循环</span>
          </button>
        </div>
        <button
          type="button"
          className="btn btn-soft btn-sm"
          disabled={busyCover || !meta}
          onClick={snapFrame}
          title="将视频当前画面截取保存为例图，并立即设为资产封面主图"
        >
          <Camera className="lu lu-sm" />
          <span>截取当前帧设为主图</span>
        </button>
      </div>
    </div>
  );
}

/** 音频资产专属交互声波试听台。 */
function AudioAssetStage({
  uid,
  files,
  selected,
  onSelect,
}: {
  uid: string;
  files: string[];
  selected: string;
  onSelect: (f: string) => void;
}) {
  const waveRef = useRef<HTMLDivElement>(null);
  const wsRef = useRef<{ playPause: () => void; destroy: () => void; setTime: (s: number) => void } | null>(null);
  const [playing, setPlaying] = useState(false);
  const [loop, setLoop] = useState(false);
  const loopRef = useRef(loop);
  loopRef.current = loop;
  const [cur, setCur] = useState(0);
  const [dur, setDur] = useState(0);

  useEffect(() => {
    const container = waveRef.current;
    if (!container) return;
    let disposed = false;
    setPlaying(false);
    setCur(0);
    setDur(0);
    void import("wavesurfer.js").then(({ default: WaveSurfer }) => {
      if (disposed || !waveRef.current) return;
      const styles = getComputedStyle(document.documentElement);
      const waveColor = styles.getPropertyValue("--ink-4").trim() || "#9CA0AB";
      const progressColor = styles.getPropertyValue("--brand").trim() || "#A83E42";
      const ws = WaveSurfer.create({
        container: waveRef.current,
        url: assetFileUrl(uid, selected),
        height: 128,
        barWidth: 2,
        barGap: 2,
        barRadius: 2,
        waveColor,
        progressColor,
        cursorWidth: 1.5,
      });
      ws.on("ready", (d) => setDur(d));
      ws.on("timeupdate", (t) => setCur(t));
      ws.on("play", () => setPlaying(true));
      ws.on("pause", () => setPlaying(false));
      ws.on("finish", () => {
        if (loopRef.current) {
          ws.setTime(0);
          void ws.play();
        } else {
          setPlaying(false);
        }
      });
      wsRef.current = ws;
    });
    return () => {
      disposed = true;
      wsRef.current?.destroy();
      wsRef.current = null;
    };
  }, [uid, selected]);

  return (
    <div className="asset-audio-stage">
      <div className="asset-audio-card">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 14 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Music className="lu" style={{ color: "var(--brand)" }} />
            <span className="mono" style={{ fontSize: 12.5, fontWeight: 600 }}>
              {shortName(selected)}
            </span>
          </div>
          {files.length > 1 && (
            <select className="asset-mini-select mono" value={selected} onChange={(e) => onSelect(e.target.value)}>
              {files.map((f) => (
                <option key={f} value={f}>
                  {shortName(f)}
                </option>
              ))}
            </select>
          )}
        </div>
        <div ref={waveRef} style={{ width: "100%", minHeight: 128 }} />
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginTop: 14 }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              onClick={() => wsRef.current?.playPause()}
            >
              {playing ? <Pause className="lu lu-sm" /> : <Play className="lu lu-sm" />}
              <span>{playing ? "暂停" : "播放试听"}</span>
            </button>
            <button
              type="button"
              className={`btn btn-soft btn-sm ${loop ? "active" : ""}`}
              style={loop ? { boxShadow: "inset 0 0 0 1px var(--brand-border)", background: "var(--card-sel-bg)" } : undefined}
              onClick={() => setLoop((v) => !v)}
            >
              <Repeat className="lu lu-sm" />
              <span>循环</span>
            </button>
          </div>
          <span className="mono" style={{ fontSize: 12, color: "var(--ink-2)" }}>
            {formatSec(cur)} / {formatSec(dur)}
          </span>
        </div>
      </div>
    </div>
  );
}

/** 代码与连接器源码检视器（带行号、多文件切换与一键定位）。 */
function CodeAssetStage({
  uid,
  files,
  selected,
  onSelect,
  onReveal,
}: {
  uid: string;
  files: string[];
  selected: string;
  onSelect: (f: string) => void;
  onReveal: (f: string) => void;
}) {
  const query = useAssetTextFile(uid, selected);
  const lines = useMemo(() => (query.data ?? "").split("\n"), [query.data]);

  return (
    <div className="asset-code-stage">
      <div className="asset-code-bar">
        <div className="asset-code-tabs">
          {files.map((f) => (
            <button
              key={f}
              type="button"
              className={`asset-mini-btn mono ${selected === f ? "on" : ""}`}
              onClick={() => onSelect(f)}
            >
              {shortName(f)}
            </button>
          ))}
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
          <button
            type="button"
            className="btn btn-soft btn-sm"
            style={{ height: 24, padding: "0 8px", fontSize: 11 }}
            onClick={() => onReveal(selected)}
            title="在资源管理器中选中该文件"
          >
            <FolderOpen className="lu lu-sm" />
            <span>定位</span>
          </button>
          {query.data && (
            <button
              type="button"
              className="btn btn-soft btn-sm"
              style={{ height: 24, padding: "0 8px", fontSize: 11 }}
              onClick={() => void copyText(query.data, `已复制 ${shortName(selected)}`)}
            >
              <Copy className="lu lu-sm" />
              <span>复制代码</span>
            </button>
          )}
        </div>
      </div>
      <div className="asset-code-scroll mono">
        {query.isPending ? (
          <div style={{ padding: 18, color: "var(--ink-3)" }}>正在加载 {selected}…</div>
        ) : query.isError ? (
          <div style={{ padding: 18, color: "var(--danger)" }}>读取失败：{errorText(query.error)}</div>
        ) : (
          <table className="code-lines-table">
            <tbody>
              {lines.map((line, idx) => (
                <tr key={idx}>
                  <td className="ln">{idx + 1}</td>
                  <td className="lc">{line || " "}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}

/** 技能规范（Skill）与多资产工作流模板（Template）全屏阅读与快速编辑视图。 */
function GuideAssetStage({
  manifest,
  guideText,
  loading,
  dependencies,
  editing,
  draftGuide,
  saving,
  onChangeDraft,
  onStartEdit,
  onCancelEdit,
  onSaveEdit,
  onOpenAsset,
}: {
  manifest: AssetManifest;
  guideText: string;
  loading: boolean;
  dependencies: string[];
  editing: boolean;
  draftGuide: string;
  saving: boolean;
  onChangeDraft: (next: string) => void;
  onStartEdit: () => void;
  onCancelEdit: () => void;
  onSaveEdit: () => void;
  onOpenAsset: (uid: string) => void;
}) {
  return (
    <div className="asset-doc-stage">
      {dependencies.length > 0 && (
        <div className="asset-dep-banner">
          <div style={{ fontSize: 11.5, fontWeight: 600, color: "var(--ink-2)", marginBottom: 6 }}>
            工作流锁定的配套子资产 ({dependencies.length}) · 点击可直接跳转检视
          </div>
          <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
            {dependencies.map((dep) => (
              <button
                key={dep}
                type="button"
                className="pill neutral mono"
                style={{ cursor: "pointer" }}
                onClick={() => onOpenAsset(dep)}
              >
                <Layers className="lu lu-sm" />
                <span>{dep}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      <div className={`asset-doc-paper ${editing ? "editing" : ""}`}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, marginBottom: 12 }}>
          <span className="mono" style={{ fontSize: 11, color: "var(--ink-3)" }}>
            AGENT_GUIDE.md · {manifest.role === "skill" ? "AI 创作技能规范" : "使用说明与集成规范"}
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            {editing ? (
              <>
                <span style={{ fontSize: 11, color: "var(--ink-3)", marginRight: 4 }}>Ctrl+S 保存 · Esc 取消</span>
                <button
                  type="button"
                  className="btn btn-soft btn-sm"
                  style={{ height: 24, padding: "0 8px", fontSize: 11 }}
                  disabled={saving}
                  onClick={onCancelEdit}
                >
                  取消
                </button>
                <button
                  type="button"
                  className="btn btn-primary btn-sm"
                  style={{ height: 24, padding: "0 9px", fontSize: 11 }}
                  disabled={saving}
                  onClick={onSaveEdit}
                >
                  <Check className="lu lu-sm" />
                  <span>{saving ? "保存中…" : "保存文档"}</span>
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  className="pencil-btn with-label"
                  disabled={loading}
                  title="修改 AGENT_GUIDE.md 文档内容"
                  onClick={onStartEdit}
                >
                  <Pencil className="lu-xs" />
                  <span>编辑文档</span>
                </button>
                {guideText && (
                  <button
                    type="button"
                    className="btn btn-soft btn-sm"
                    style={{ height: 24, padding: "0 8px", fontSize: 11 }}
                    onClick={() => void copyText(guideText, "已复制全文")}
                  >
                    <Copy className="lu lu-sm" />
                    <span>复制全文</span>
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        {editing ? (
          <textarea
            className="asset-doc-editor mono"
            value={draftGuide}
            autoFocus
            disabled={saving}
            placeholder="编写资产的 AI 使用规范、目录约定、参数说明与注意事项（Markdown）…"
            onChange={(e) => onChangeDraft(e.target.value)}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "s" || e.key === "Enter")) {
                e.preventDefault();
                onSaveEdit();
              } else if (e.key === "Escape") {
                e.stopPropagation();
                onCancelEdit();
              }
            }}
          />
        ) : (
          <pre className="asset-doc-pre mono">{loading ? "正在读取 AGENT_GUIDE.md…" : guideText}</pre>
        )}
      </div>
    </div>
  );
}
