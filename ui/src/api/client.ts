import type { UploadEntry } from "../lib/dropFiles";
import type {
  AssetDetailInfo,
  AssetManifest,
  AssetMetadataPatch,
  AssetStats,
  AssetSummary,
  ControlledTag,
  CredentialDefinition,
  CredentialPromptEvent,
  CredentialReceipt,
  CredentialStatus,
  DesktopSettings,
  DesktopSettingsPatch,
  EntryReceipt,
  FeedbackNote,
  FeedbackStatus,
  ImportReport,
  LaunchEntryRequest,
  MediaProbe,
  OnboardCommitRequest,
  OnboardProbeReport,
  OnboardReorientRequest,
  PackageReceipt,
  ProjectIndexRequest,
  ProjectSnapshot,
  ProjectTimeline,
  RevealReceipt,
  SafeRelPath,
  SearchRequest,
  SpatialProfile,
  StageAssetRequest,
  SystemPathTarget,
  UpdateStatus,
  UpdateTimelineRequest,
} from "../types/generated";

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, init);
  if (!res.ok) {
    const text = (await res.text()).trim();
    throw new ApiError(res.status, text || `${res.status} ${res.statusText}`);
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

const json = (body: unknown, method = "POST"): RequestInit => ({
  method,
  headers: { "content-type": "application/json" },
  body: JSON.stringify(body),
});

/** 仅本机工作台可触发的控制请求（外部入口启停、自更新、凭据录入、原始资产导入）。 */
const ui = (): RequestInit => ({ method: "POST", headers: { "x-zornu-ui": "1" } });

const uiJson = (body: unknown, method = "POST"): RequestInit => ({
  method,
  headers: { "content-type": "application/json", "x-zornu-ui": "1" },
  body: JSON.stringify(body),
});

const uiForm = (body: FormData): RequestInit => ({
  method: "POST",
  headers: { "x-zornu-ui": "1" },
  body,
});

const seg = (value: string) => encodeURIComponent(value);
const rel = (path: string) => path.split("/").map(encodeURIComponent).join("/");

export const projectFileUrl = (projectId: string, path: string) => `/api/projects/${seg(projectId)}/files/${rel(path)}`;
export const assetPreviewUrl = (uid: string, rev?: number) =>
  rev ? `/api/assets/${seg(uid)}/preview?v=${rev}` : `/api/assets/${seg(uid)}/preview`;
export const assetFileUrl = (uid: string, path: string) => `/api/assets/${seg(uid)}/files/${rel(path)}`;
export const archiveUrl = (uid: string) => `/api/assets/${seg(uid)}/archive`;

export type ProviderEntry = [CredentialDefinition, CredentialStatus];

export const api = {
  health: () => request<{ status: string; version: string }>("/api/health"),
  search: (q: SearchRequest) => request<AssetSummary[]>("/api/assets/search", json(q)),
  stats: (q: SearchRequest) => request<AssetStats>("/api/assets/stats", json(q)),
  manifest: (uid: string) => request<AssetManifest>(`/api/assets/${seg(uid)}`),
  assetDetail: (uid: string) => request<AssetDetailInfo>(`/api/assets/${seg(uid)}/detail`),
  assetTextFile: async (uid: string, path: string): Promise<string> => {
    const res = await fetch(assetFileUrl(uid, path));
    if (!res.ok) throw new ApiError(res.status, await res.text());
    return res.text();
  },
  deleteAsset: (uid: string) =>
    request<undefined>(`/api/assets/${seg(uid)}/package`, { method: "DELETE", headers: { "x-zornu-ui": "1" } }),
  updateAssetMetadata: (uid: string, patch: AssetMetadataPatch) =>
    request<AssetManifest>(`/api/assets/${seg(uid)}/metadata`, uiJson(patch)),
  revealAsset: (uid: string, rel_path?: SafeRelPath | null) =>
    request<RevealReceipt>(`/api/assets/${seg(uid)}/reveal`, uiJson(rel_path ? { rel_path } : {})),
  setPrimaryPreview: (uid: string, key: string) =>
    request<AssetDetailInfo>(`/api/assets/${seg(uid)}/primary-preview`, uiJson({ key })),
  uploadAssetPreview: (uid: string, file: File, setPrimary = false) => {
    const form = new FormData();
    form.set("file", file, file.name);
    form.set("set_primary", setPrimary ? "true" : "false");
    return request<AssetDetailInfo>(`/api/assets/${seg(uid)}/previews`, uiForm(form));
  },
  deleteAssetPreview: (uid: string, name: string) =>
    request<AssetDetailInfo>(`/api/assets/${seg(uid)}/previews/${seg(name)}`, {
      method: "DELETE",
      headers: { "x-zornu-ui": "1" },
    }),
  guide: (uid: string) => request<string>(`/api/assets/${seg(uid)}/guide`),
  tags: () => request<ControlledTag[]>("/api/tags"),
  register: (folder_path: string) => request<PackageReceipt>("/api/assets", json({ folder_path })),
  importArchive: (archive_path: string) => request<ImportReport>("/api/assets/import", json({ archive_path })),
  importArchiveUpload: (file: File) => {
    const form = new FormData();
    form.set("file", file, file.name);
    return request<ImportReport>("/api/assets/import-upload", uiForm(form));
  },
  onboardProbe: (entries: readonly UploadEntry[]) => {
    const form = new FormData();
    form.set("paths", JSON.stringify(entries.map((e) => e.relPath)));
    for (const entry of entries) {
      form.append("file", entry.file, entry.relPath);
    }
    return request<OnboardProbeReport>("/api/onboarding/probe", uiForm(form));
  },
  onboardReorient: (session: string, q: OnboardReorientRequest) =>
    request<SpatialProfile>(`/api/onboarding/${seg(session)}/reorient`, uiJson(q)),
  onboardCommit: (session: string, q: OnboardCommitRequest) =>
    request<PackageReceipt>(`/api/onboarding/${seg(session)}/commit`, uiJson(q)),
  onboardAbort: (session: string) =>
    request<undefined>(`/api/onboarding/${seg(session)}`, { method: "DELETE", headers: { "x-zornu-ui": "1" } }),
  projects: () => request<ProjectSnapshot[]>("/api/projects"),
  project: (id: string) => request<ProjectSnapshot>(`/api/projects/${seg(id)}`),
  revealProjectPath: (id: string, rel_path?: SafeRelPath | null) =>
    request<RevealReceipt>(`/api/projects/${seg(id)}/reveal`, uiJson(rel_path ? { rel_path } : {})),
  indexProject: (q: ProjectIndexRequest) => request<ProjectSnapshot>("/api/projects", json(q)),
  stage: (id: string, q: StageAssetRequest) => request<undefined>(`/api/projects/${seg(id)}/assets`, json(q)),
  unstage: (id: string, uid: string) =>
    request<undefined>(`/api/projects/${seg(id)}/assets/${seg(uid)}`, { method: "DELETE" }),
  createTimeline: (id: string, name: string) =>
    request<ProjectTimeline>(`/api/projects/${seg(id)}/timelines`, json({ name })),
  updateTimeline: (id: string, timelineId: string, patch: UpdateTimelineRequest) =>
    request<ProjectTimeline>(`/api/projects/${seg(id)}/timelines/${seg(timelineId)}`, json(patch, "PATCH")),
  deleteTimeline: (id: string, timelineId: string) =>
    request<undefined>(`/api/projects/${seg(id)}/timelines/${seg(timelineId)}`, { method: "DELETE" }),
  markRead: (id: string, cp: string) =>
    request<undefined>(`/api/projects/${seg(id)}/checkpoints/${seg(cp)}/read`, { method: "POST" }),
  feedback: (id: string, cp?: string) =>
    request<FeedbackNote[]>(cp ? `/api/projects/${seg(id)}/feedback?checkpoint_id=${seg(cp)}` : `/api/projects/${seg(id)}/feedback`),
  updateFeedbackStatus: (id: string, noteId: string, status: FeedbackStatus) =>
    request<FeedbackNote>(`/api/projects/${seg(id)}/feedback/${seg(noteId)}`, json({ status }, "PATCH")),
  setCheckpointFeedbackStatus: (id: string, cp: string, status: FeedbackStatus) =>
    request<FeedbackNote[]>(`/api/projects/${seg(id)}/checkpoints/${seg(cp)}/feedback-status`, json({ status })),
  deleteFeedback: (id: string, noteId: string) =>
    request<undefined>(`/api/projects/${seg(id)}/feedback/${seg(noteId)}`, { method: "DELETE" }),
  addFeedback: (id: string, cp: string, form: FormData) =>
    request<FeedbackNote>(`/api/projects/${seg(id)}/checkpoints/${seg(cp)}/feedback`, { method: "POST", body: form }),
  mediaProbe: (id: string, path: string) =>
    request<MediaProbe>(`/api/projects/${seg(id)}/media-probe/${rel(path)}`),
  launch: (id: string, entry: string, body: LaunchEntryRequest) =>
    request<EntryReceipt>(`/api/projects/${seg(id)}/entries/${seg(entry)}/launch`, uiJson(body)),
  stop: (id: string, entry: string) =>
    request<EntryReceipt>(`/api/projects/${seg(id)}/entries/${seg(entry)}/stop`, ui()),
  update: () => request<UpdateStatus>("/api/update"),
  checkUpdate: () => request<UpdateStatus>("/api/update/check", ui()),
  applyUpdate: () => request<UpdateStatus>("/api/update/apply", ui()),
  desktopSettings: () => request<DesktopSettings>("/api/settings/desktop", { headers: { "x-zornu-ui": "1" } }),
  updateDesktopSettings: (patch: DesktopSettingsPatch) =>
    request<DesktopSettings>("/api/settings/desktop", uiJson(patch)),
  revealSystemPath: (target: SystemPathTarget) =>
    request<RevealReceipt>("/api/settings/reveal", uiJson({ target })),
  providers: () => request<ProviderEntry[]>("/api/credentials/providers"),
  defineProvider: (definition: CredentialDefinition) =>
    request<CredentialReceipt>("/api/credentials/providers", uiJson({ definition })),
  promptCredential: (provider: string) =>
    request<CredentialPromptEvent>(`/api/credentials/providers/${seg(provider)}/prompt`, ui()),
  submitCredentialPrompt: (url: string, fields: Record<string, string>) =>
    request<CredentialReceipt>(url, uiJson(fields)),
};
