import type {
  AssetManifest,
  AssetSummary,
  ControlledTag,
  CredentialDefinition,
  CredentialPromptEvent,
  CredentialStatus,
  EntryReceipt,
  FeedbackNote,
  ImportReport,
  PackageReceipt,
  ProjectIndexRequest,
  ProjectSnapshot,
  SearchRequest,
  StageAssetRequest,
  UpdateStatus,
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

/** 仅本机工作台可触发的控制请求（外部入口启停、自更新、凭据录入）。 */
const ui = (): RequestInit => ({ method: "POST", headers: { "x-zornu-ui": "1" } });

const seg = (value: string) => encodeURIComponent(value);
const rel = (path: string) => path.split("/").map(encodeURIComponent).join("/");

export const projectFileUrl = (projectId: string, path: string) => `/api/projects/${seg(projectId)}/files/${rel(path)}`;
export const assetFileUrl = (uid: string, path: string) => `/api/assets/${seg(uid)}/files/${rel(path)}`;
export const archiveUrl = (uid: string) => `/api/assets/${seg(uid)}/archive`;

export type ProviderEntry = [CredentialDefinition, CredentialStatus];

export const api = {
  health: () => request<{ status: string; version: string }>("/api/health"),
  search: (q: SearchRequest) => request<AssetSummary[]>("/api/assets/search", json(q)),
  manifest: (uid: string) => request<AssetManifest>(`/api/assets/${seg(uid)}`),
  guide: (uid: string) => request<string>(`/api/assets/${seg(uid)}/guide`),
  tags: () => request<ControlledTag[]>("/api/tags"),
  register: (folder_path: string) => request<PackageReceipt>("/api/assets", json({ folder_path })),
  importArchive: (archive_path: string) => request<ImportReport>("/api/assets/import", json({ archive_path })),
  projects: () => request<ProjectSnapshot[]>("/api/projects"),
  project: (id: string) => request<ProjectSnapshot>(`/api/projects/${seg(id)}`),
  indexProject: (q: ProjectIndexRequest) => request<ProjectSnapshot>("/api/projects", json(q)),
  stage: (id: string, q: StageAssetRequest) => request<undefined>(`/api/projects/${seg(id)}/assets`, json(q)),
  unstage: (id: string, uid: string) =>
    request<undefined>(`/api/projects/${seg(id)}/assets/${seg(uid)}`, { method: "DELETE" }),
  markRead: (id: string, cp: string) =>
    request<undefined>(`/api/projects/${seg(id)}/checkpoints/${seg(cp)}/read`, { method: "POST" }),
  feedback: (id: string) => request<FeedbackNote[]>(`/api/projects/${seg(id)}/feedback`),
  resolve: (id: string, cp: string) =>
    request<FeedbackNote[]>(`/api/projects/${seg(id)}/feedback`, json({ checkpoint_id: cp, mark_resolved: true })),
  addFeedback: (id: string, cp: string, form: FormData) =>
    request<FeedbackNote>(`/api/projects/${seg(id)}/checkpoints/${seg(cp)}/feedback`, { method: "POST", body: form }),
  launch: (id: string, entry: string) =>
    request<EntryReceipt>(`/api/projects/${seg(id)}/entries/${seg(entry)}/launch`, ui()),
  stop: (id: string, entry: string) =>
    request<EntryReceipt>(`/api/projects/${seg(id)}/entries/${seg(entry)}/stop`, ui()),
  update: () => request<UpdateStatus>("/api/update"),
  applyUpdate: () => request<UpdateStatus>("/api/update/apply", ui()),
  providers: () => request<ProviderEntry[]>("/api/credentials/providers"),
  promptCredential: (provider: string) =>
    request<CredentialPromptEvent>(`/api/credentials/providers/${seg(provider)}/prompt`, ui()),
};
