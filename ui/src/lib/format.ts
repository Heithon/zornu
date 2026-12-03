import type { Checkpoint, DeliverableItem, FeedbackAnchor, Shape2d } from "../types/generated";

export function relTime(iso: string): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return iso;
  const diff = (Date.now() - t) / 1000;
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 172800) return "昨天";
  if (diff < 604800) return `${Math.floor(diff / 86400)} 天前`;
  return new Date(t).toLocaleDateString("zh-CN");
}

export function tc(sec: number): string {
  const s = Math.max(0, sec);
  const m = Math.floor(s / 60);
  const whole = Math.floor(s % 60);
  const cs = Math.floor((s % 1) * 100);
  return `${String(m).padStart(2, "0")}:${String(whole).padStart(2, "0")}.${String(cs).padStart(2, "0")}`;
}

/** zornu.json 中 code 可省略，按时间轴顺序（最新在前）补齐编号。 */
export function cpCode(cp: Checkpoint, all: readonly Checkpoint[]): string {
  if (cp.code) return cp.code;
  const idx = all.findIndex((c) => c.id === cp.id);
  return `#${String(all.length - idx).padStart(2, "0")}`;
}

export function itemLocation(item: DeliverableItem): string {
  return item.kind === "link" ? item.url : item.path;
}

export function itemSpec(item: DeliverableItem): string {
  switch (item.kind) {
    case "video":
      return [item.duration_sec != null ? `${item.duration_sec}s` : "", item.fps != null ? `${item.fps}fps` : ""]
        .filter(Boolean)
        .join(" · ") || "MP4";
    case "image":
      return item.width != null && item.height != null ? `${item.width}×${item.height}` : "IMG";
    case "audio":
      return item.duration_sec != null ? `${item.duration_sec}s` : "WAV";
    case "link":
      return "Live";
    case "3d":
      return "GLB";
  }
}

const n2 = (v: number) => v.toFixed(2);

function shapeLabel(s: Shape2d, prefix: string): string {
  switch (s.tool) {
    case "pin":
      return `${prefix}图钉 (${n2(s.x)}, ${n2(s.y)})`;
    case "rect":
      return `${prefix}框选 (${n2(s.x)}, ${n2(s.y)} · ${Math.round(s.w * 100)}%×${Math.round(s.h * 100)}%)`;
    case "arrow":
      return `${prefix}箭头 (${n2(s.x1)}, ${n2(s.y1)}) → (${n2(s.x2)}, ${n2(s.y2)})`;
    case "pen": {
      const strokes = [s.points, ...(s.strokes ?? [])];
      const allPts = strokes.flat();
      const xs = allPts.map((p) => p[0]);
      const ys = allPts.map((p) => p[1]);
      const countPart = strokes.length > 1 ? ` (${strokes.length} 笔)` : "";
      return `${prefix}画笔圈选${countPart} 中心 (${n2((Math.min(...xs) + Math.max(...xs)) / 2)}, ${n2(
        (Math.min(...ys) + Math.max(...ys)) / 2,
      )})`;
    }
    case "eyedropper":
      return `${prefix}拾色 ${s.hex} (明度 ${s.luminance_pct}% · ${n2(s.x)}, ${n2(s.y)})`;
    case "ruler":
      return `${prefix}测距 ${s.pixel_len}px (占画幅 ${Math.round(s.frame_ratio_pct)}%)`;
  }
}

export function anchorLabel(anchor: FeedbackAnchor): string {
  switch (anchor.kind) {
    case "spatial2d": {
      const f = anchor.video_frame;
      const prefix = f ? `${tc(f.time_sec)}${f.frame != null ? ` [F#${f.frame}]` : ""} · ` : "";
      return shapeLabel(anchor.shape, prefix);
    }
    case "video_range":
      return `时间段 ${tc(anchor.start_sec)} – ${tc(anchor.end_sec)} [F#${anchor.start_frame}–F#${anchor.end_frame}]`;
    case "audio_range":
      return `音频区间 ${anchor.start_sec.toFixed(2)}s – ${anchor.end_sec.toFixed(2)}s (时长 ${(
        anchor.end_sec - anchor.start_sec
      ).toFixed(2)}s)`;
    case "surface3d":
      return `Mesh: ${anchor.mesh_name} · XYZ (${anchor.local_xyz.map(n2).join(", ")})`;
  }
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
