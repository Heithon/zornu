import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "./client";
import type { SearchRequest } from "../types/generated";

export const qk = {
  library: ["library"] as const,
  search: (q: SearchRequest) => ["search", q] as const,
  tags: ["tags"] as const,
  projects: ["projects"] as const,
  project: (id: string) => ["project", id] as const,
  feedback: (id: string) => ["feedback", id] as const,
  manifest: (uid: string) => ["manifest", uid] as const,
  guide: (uid: string) => ["guide", uid] as const,
  health: ["health"] as const,
  update: ["update"] as const,
  providers: ["providers"] as const,
};

/** 整个资产库的 L0 摘要，用于角色计数、浮层计数、选片面板与 Spotlight。 */
export const useLibrary = () => useQuery({ queryKey: qk.library, queryFn: () => api.search({ limit: 5000 }) });

export const useSearch = (q: SearchRequest) =>
  useQuery({ queryKey: qk.search(q), queryFn: () => api.search(q), placeholderData: keepPreviousData });

export const useTags = () => useQuery({ queryKey: qk.tags, queryFn: api.tags, staleTime: 60_000 });

export const useProjects = () => useQuery({ queryKey: qk.projects, queryFn: api.projects });

export const useProject = (id: string | null) =>
  useQuery({ queryKey: qk.project(id ?? ""), queryFn: () => api.project(id ?? ""), enabled: id !== null });

export const useFeedback = (id: string | null) =>
  useQuery({ queryKey: qk.feedback(id ?? ""), queryFn: () => api.feedback(id ?? ""), enabled: id !== null });

export const useManifest = (uid: string | null) =>
  useQuery({ queryKey: qk.manifest(uid ?? ""), queryFn: () => api.manifest(uid ?? ""), enabled: uid !== null });

export const useGuide = (uid: string | null, enabled: boolean) =>
  useQuery({ queryKey: qk.guide(uid ?? ""), queryFn: () => api.guide(uid ?? ""), enabled: enabled && uid !== null });

export const useHealth = () => useQuery({ queryKey: qk.health, queryFn: api.health, refetchInterval: 15_000 });

export const useUpdate = () => useQuery({ queryKey: qk.update, queryFn: api.update, staleTime: 600_000 });

export const useProviders = () => useQuery({ queryKey: qk.providers, queryFn: api.providers });

/** 项目相关写操作后统一刷新快照、批注与资产使用计数。 */
export function useRefreshProject() {
  const client = useQueryClient();
  return (id?: string) => {
    void client.invalidateQueries({ queryKey: qk.projects });
    void client.invalidateQueries({ queryKey: qk.library });
    void client.invalidateQueries({ queryKey: ["search"] });
    if (id) {
      void client.invalidateQueries({ queryKey: qk.project(id) });
      void client.invalidateQueries({ queryKey: qk.feedback(id) });
    }
  };
}
