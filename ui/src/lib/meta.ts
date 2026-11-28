import {
  BookOpen,
  Box,
  CloudRain,
  Compass,
  Cpu,
  ExternalLink,
  FileCode,
  FileType,
  Film,
  FolderKanban,
  FolderOpen,
  Frame,
  Gauge,
  Image,
  PackageCheck,
  Palette,
  Plug,
  Puzzle,
  Shapes,
  SlidersHorizontal,
  Volume2,
  WandSparkles,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import type {
  AssetFilter,
  AssetForm,
  AssetRole,
  AssetSummary,
  Category,
  ControlledTag,
  DeliverableItem,
  MatchMode,
  Modality,
  ProjectSnapshot,
  Selection,
  TagFacet,
} from "../types/generated";

export type Tone = "ok" | "info" | "agent" | "warn";

export const ROLES: readonly AssetRole[] = ["material", "template", "skill", "generator", "controller", "tool"];

export const ROLE_META: Record<AssetRole, { label: string; icon: LucideIcon }> = {
  material: { label: "素材", icon: Box },
  template: { label: "模板", icon: Frame },
  skill: { label: "技能", icon: BookOpen },
  generator: { label: "生成器", icon: WandSparkles },
  controller: { label: "控制器", icon: Gauge },
  tool: { label: "工具", icon: Wrench },
};

export const FORMS: readonly AssetForm[] = ["solid", "preset", "connector", "kit", "blueprint"];

export const FORM_META: Record<AssetForm, { label: string; icon: LucideIcon; tone: Tone }> = {
  solid: { label: "成品", icon: PackageCheck, tone: "ok" },
  preset: { label: "预设", icon: SlidersHorizontal, tone: "info" },
  connector: { label: "连接器", icon: Plug, tone: "info" },
  kit: { label: "组件包", icon: Puzzle, tone: "agent" },
  blueprint: { label: "蓝图", icon: FileCode, tone: "warn" },
};

export const MODALITIES: readonly Modality[] = ["3d", "2d", "audio", "video", "code", "doc"];

export const MOD_META: Record<Modality, string> = {
  "3d": "3D",
  "2d": "2D 图像",
  audio: "音频",
  video: "视频",
  code: "代码",
  doc: "文档",
};

export const CATEGORIES: readonly Category[] = [
  "角色与物体",
  "环境与材质",
  "动作与表演",
  "镜头与视觉",
  "声音与文字",
  "制作与工具",
];

export const ITEM_KIND_META: Record<DeliverableItem["kind"], { label: string; icon: LucideIcon }> = {
  video: { label: "视频", icon: Film },
  image: { label: "截图", icon: Image },
  link: { label: "Demo 入口", icon: ExternalLink },
  audio: { label: "音频", icon: Volume2 },
  "3d": { label: "3D 模型", icon: Box },
};

/* 9 个正交筛选维度，与 zornu-types 的 AssetFilter 一一对应。 */
export type DimKey = "form" | "role" | "cat" | "mod" | "domain" | "style" | "mood" | "spec" | "project";
export type CondOp = "in" | "all" | "not_in";
export interface Cond {
  dim: DimKey;
  op: CondOp;
  values: string[];
}
export interface DimOption {
  value: string;
  label: string;
}
export interface Dim {
  key: DimKey;
  label: string;
  short: string;
  icon: LucideIcon;
  facet?: TagFacet;
}

export const DIMS: readonly Dim[] = [
  { key: "form", label: "资产形态", short: "形态", icon: PackageCheck },
  { key: "role", label: "资产角色", short: "角色", icon: Shapes },
  { key: "cat", label: "所属分类", short: "分类", icon: FolderKanban },
  { key: "mod", label: "文件格式", short: "格式", icon: FileType },
  { key: "domain", label: "题材", short: "题材", icon: Compass, facet: "题材" },
  { key: "style", label: "视觉风格", short: "风格", icon: Palette, facet: "风格" },
  { key: "mood", label: "情绪氛围", short: "氛围", icon: CloudRain, facet: "氛围" },
  { key: "spec", label: "工程特性", short: "特性", icon: Cpu, facet: "特性" },
  { key: "project", label: "项目使用", short: "项目", icon: FolderOpen },
];

export function dim(key: DimKey): Dim {
  const found = DIMS.find((d) => d.key === key);
  if (!found) throw new Error(`未知筛选维度 ${key}`);
  return found;
}

export function tagLabel(tag: string): string {
  const cut = tag.indexOf(":");
  return cut >= 0 ? tag.slice(cut + 1) : tag;
}

export function dimOptions(key: DimKey, tags: readonly ControlledTag[]): DimOption[] {
  switch (key) {
    case "form":
      return FORMS.map((value) => ({ value, label: FORM_META[value].label }));
    case "role":
      return ROLES.map((value) => ({ value, label: ROLE_META[value].label }));
    case "cat":
      return CATEGORIES.map((value) => ({ value, label: value }));
    case "mod":
      return MODALITIES.map((value) => ({ value, label: MOD_META[value] }));
    case "project":
      return [
        { value: "mounted", label: "已在项目中使用" },
        { value: "unmounted", label: "暂未使用" },
      ];
    case "domain":
    case "style":
    case "mood":
    case "spec": {
      const facet = dim(key).facet;
      return tags.filter((t) => t.startsWith(`${facet}:`)).map((value) => ({ value, label: tagLabel(value) }));
    }
  }
}

export function extract(asset: AssetSummary, key: DimKey): string[] {
  switch (key) {
    case "form":
      return [asset.form];
    case "role":
      return [asset.role];
    case "cat":
      return [asset.category];
    case "mod":
      return [asset.modality];
    case "project":
      return [asset.project_count > 0 ? "mounted" : "unmounted"];
    case "domain":
    case "style":
    case "mood":
    case "spec":
      return asset.tags.filter((t) => t.startsWith(`${dim(key).facet}:`));
  }
}

export function matchCond(asset: AssetSummary, cond: Cond): boolean {
  if (!cond.values.length) return true;
  const own = extract(asset, cond.dim);
  if (cond.op === "not_in") return cond.values.every((v) => !own.includes(v));
  if (cond.op === "all") return cond.values.every((v) => own.includes(v));
  return cond.values.some((v) => own.includes(v));
}

export function matchText(asset: AssetSummary, q: string): boolean {
  if (!q) return true;
  const hay = `${asset.name} ${asset.summary} ${asset.id} ${asset.category} ${FORM_META[asset.form].label} ${
    ROLE_META[asset.role].label
  } ${MOD_META[asset.modality]} ${asset.tags.join(" ")}`.toLowerCase();
  return hay.includes(q.toLowerCase());
}

/** 本地计数使用与后端相同的组合语义，用于浮层选项旁的命中数。 */
export function filterLocal(
  assets: readonly AssetSummary[],
  conds: readonly Cond[],
  mode: MatchMode,
  q: string,
  ignore?: DimKey,
): AssetSummary[] {
  const active = conds.filter((c) => c.values.length && c.dim !== ignore);
  return assets.filter((a) => {
    if (!matchText(a, q)) return false;
    if (!active.length) return true;
    return mode === "any" ? active.some((c) => matchCond(a, c)) : active.every((c) => matchCond(a, c));
  });
}

function select<T>(op: CondOp, values: T[]): Selection<T> {
  if (op === "not_in") return { exclude: values };
  if (op === "all") return { all: values };
  const [only] = values;
  return values.length === 1 && only !== undefined ? { is: only } : { any: values };
}

export function toFilters(conds: readonly Cond[]): AssetFilter[] {
  return conds
    .filter((c) => c.values.length)
    .map((c): AssetFilter => {
      switch (c.dim) {
        case "form":
          return { form: select(c.op, c.values as AssetForm[]) };
        case "role":
          return { role: select(c.op, c.values as AssetRole[]) };
        case "cat":
          return { category: select(c.op, c.values as Category[]) };
        case "mod":
          return { modality: select(c.op, c.values as Modality[]) };
        case "project":
          return { project_use: select(c.op, c.values.map((v) => v === "mounted")) };
        case "domain":
        case "style":
        case "mood":
        case "spec":
          return { tags: select(c.op, c.values as ControlledTag[]) };
      }
    });
}

export function formatOp(cond: Cond): string {
  if (cond.op === "not_in") return "排除";
  if (cond.op === "all") return "同时含";
  return cond.values.length > 1 ? "任一" : "是";
}

export const uidOf = (a: { id: string; version: string }) => `${a.id}@${a.version}` as const;

/** 程序化线框预览的形体，用于缺少预览图的资产与交付物。 */
export type Shape = "car" | "robot" | "city" | "blocks" | "audio" | "skilldoc" | "wave" | "cam" | "grid";

export function shapeOf(a: Pick<AssetSummary, "role" | "modality" | "category" | "tags">): Shape {
  const vehicle = a.tags.some((t) => t.endsWith("交通载具"));
  if (a.role === "template") return "cam";
  if (a.role === "skill") return "skilldoc";
  switch (a.modality) {
    case "audio":
      return "audio";
    case "2d":
      return "grid";
    case "doc":
      return "wave";
    case "video":
      return "cam";
    case "3d":
      if (a.category === "角色与物体" || a.category === "动作与表演") return vehicle ? "car" : "robot";
      return a.category === "环境与材质" ? "city" : "blocks";
    case "code":
      if (vehicle) return "car";
      return a.role === "tool" ? "grid" : a.role === "generator" ? "city" : "wave";
  }
}

export function projectUses(projects: readonly ProjectSnapshot[], uid: string) {
  return projects.flatMap((p) => {
    const record = p.manifest.assets.find((a) => a.uid === uid);
    return record ? [{ project: p, record }] : [];
  });
}

export function modelFile(paths: readonly string[]): string | undefined {
  return paths.find((p) => /\.(glb|gltf)$/i.test(p));
}
