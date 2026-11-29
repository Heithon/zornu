import { keepPreviousData, useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "./client";
import type { SearchRequest } from "../types/generated";

export const PAGE_SIZE = 120;

export const qk = {
  search: (q: SearchRequest) => ["search", q] as const,
  infiniteSearch: (q: SearchRequest) => ["search", "infinite", q] as const,
  stats: (q: SearchRequest) => ["stats", q] as const,
  tags: ["tags"] as const,
  projects: ["projects"] as const,
  project: (id: string) => ["project", id] as const,
  feedback: (id: string) => ["feedback", id] as const,
  mediaProbe: (projectId: string, path: string) => ["mediaProbe", projectId, path] as const,
  manifest: (uid: string) => ["manifest", uid] as const,
  assetDetail: (uid: string) => ["assetDetail", uid] as const,
  assetText: (uid: string, path: string) => ["assetText", uid, path] as const,
  guide: (uid: string) => ["guide", uid] as const,
  health: ["health"] as const,
  update: ["update"] as const,
  providers: ["providers"] as const,
  desktopSettings: ["desktopSettings"] as const,
};

export const useSearch = (q: SearchRequest) =>
  useQuery({ queryKey: qk.search(q), queryFn: () => api.search(q), placeholderData: keepPreviousData });

export const useInfiniteSearch = (base: Omit<SearchRequest, "limit" | "offset">, pageSize = PAGE_SIZE) =>
  useInfiniteQuery({
    queryKey: qk.infiniteSearch({ ...base, limit: pageSize }),
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api.search({ ...base, limit: pageSize, offset: pageParam }),
    getNextPageParam: (lastPage, allPages) =>
      lastPage.length < pageSize ? undefined : allPages.reduce((sum, page) => sum + page.length, 0),
    placeholderData: keepPreviousData,
  });

export const useStats = (q: SearchRequest) =>
  useQuery({ queryKey: qk.stats(q), queryFn: () => api.stats(q), placeholderData: keepPreviousData });

export const useTags = () => useQuery({ queryKey: qk.tags, queryFn: api.tags, staleTime: 60_000 });

export const useProjects = () => useQuery({ queryKey: qk.projects, queryFn: api.projects });

export const useProject = (id: string | null) =>
  useQuery({ queryKey: qk.project(id ?? ""), queryFn: () => api.project(id ?? ""), enabled: id !== null });

export const useFeedback = (id: string | null) =>
  useQuery({ queryKey: qk.feedback(id ?? ""), queryFn: () => api.feedback(id ?? ""), enabled: id !== null });

export const useMediaProbe = (projectId: string | null, path: string | null) =>
  useQuery({
    queryKey: qk.mediaProbe(projectId ?? "", path ?? ""),
    queryFn: () => api.mediaProbe(projectId ?? "", path ?? ""),
    enabled: projectId !== null && path !== null,
    staleTime: 60_000,
  });

export const useManifest = (uid: string | null) =>
  useQuery({ queryKey: qk.manifest(uid ?? ""), queryFn: () => api.manifest(uid ?? ""), enabled: uid !== null });

export const useAssetDetail = (uid: string | null, enabled = true) =>
  useQuery({
    queryKey: qk.assetDetail(uid ?? ""),
    queryFn: () => api.assetDetail(uid ?? ""),
    enabled: enabled && uid !== null,
  });

export const useAssetTextFile = (uid: string | null, path: string | null, enabled = true) =>
  useQuery({
    queryKey: qk.assetText(uid ?? "", path ?? ""),
    queryFn: () => api.assetTextFile(uid ?? "", path ?? ""),
    enabled: enabled && uid !== null && path !== null,
  });

export const useGuide = (uid: string | null, enabled: boolean) =>
  useQuery({ queryKey: qk.guide(uid ?? ""), queryFn: () => api.guide(uid ?? ""), enabled: enabled && uid !== null });

export const useHealth = () => useQuery({ queryKey: qk.health, queryFn: api.health, refetchInterval: 15_000 });

export const useUpdate = () => useQuery({ queryKey: qk.update, queryFn: api.update, staleTime: 600_000 });

export const useProviders = () => useQuery({ queryKey: qk.providers, queryFn: api.providers });

export const useDesktopSettings = (enabled = true) =>
  useQuery({ queryKey: qk.desktopSettings, queryFn: api.desktopSettings, enabled });

/** 项目相关写操作后统一刷新快照、批注与资产使用计数。 */
export function useRefreshProject() {
  const client = useQueryClient();
  return (id?: string) => {
    void client.invalidateQueries({ queryKey: qk.projects });
    void client.invalidateQueries({ queryKey: ["stats"] });
    void client.invalidateQueries({ queryKey: ["search"] });
    if (id) {
      void client.invalidateQueries({ queryKey: qk.project(id) });
      void client.invalidateQueries({ queryKey: qk.feedback(id) });
    }
  };
}
