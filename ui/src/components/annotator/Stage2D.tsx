import { Brackets, Gauge, MapPin, Minus, MousePointer, MoveUpRight, Pause, PenTool, Pipette, Play, Plus, RotateCcw, Ruler, Square, StepBack, StepForward, Undo2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { projectFileUrl } from "../../api/client";
import { useMediaProbe } from "../../api/queries";
import { MARK, captureImmediateFrame, samplePixel, type FrameSource } from "../../lib/annotate";
import { anchorLabel, tc } from "../../lib/format";
import { useStore, type AnnTool } from "../../store";
import type { Shape2d, VideoFrameRef } from "../../types/generated";
import type { AnnView } from "../board";
import { ComposeBar, StudioHeader, type StudioProps } from "./StudioParts";

const TOOLS: ReadonlyArray<[AnnTool, typeof MapPin, string]> = [
  ["browse", MousePointer, "浏览"],
  ["pin", MapPin, "标记点"],
  ["rect", Square, "框选"],
  ["arrow", MoveUpRight, "箭头"],
  ["pen", PenTool, "画笔"],
  ["eyedropper", Pipette, "拾色"],
  ["ruler", Ruler, "标尺"],
];

const TIPS: Partial<Record<AnnTool, string>> = {
  pin: "点击画面放置标号图钉并记录精确像素/归一化坐标",
  rect: "拖拽框选画面局部修改区域",
  arrow: "拖拽箭头指向目标细节",
  pen: "自由画笔涂鸦（提交前在同一帧/图片上的多笔自动归属同一条批注）",
  eyedropper: "点击画面吸取精确 HEX 色值与明度百分比",
  ruler: "拖拽测量两点像素距离与画幅占比",
};

export function Toolbar2D({ items }: { items: AnnView[] }) {
  const tool = useStore((s) => s.tool);
  const { setTool, undoDraftStroke } = useStore.getState();
  const lastDraft = [...items].reverse().find((a) => a.draft);
  return (
    <div className="ann-toolbar">
      {TOOLS.map(([key, Icon, label]) => (
        <button key={key} type="button" className={`ann-tool ${tool === key ? "on" : ""}`} onClick={() => setTool(key)}>
          <Icon className="lu lu-sm" />
          <span>{label}</span>
        </button>
      ))}
      <button
        type="button"
        className="ann-tool"
        title="撤销最后一笔或最后一条未提交标记"
        onClick={() => lastDraft && undoDraftStroke(lastDraft.key)}
      >
        <Undo2 className="lu lu-sm" />
      </button>
    </div>
  );
}

export function StageHud({ children }: { children: ReactNode }) {
  return (
    <div className="studio-hud-tl">
      <span className="studio-hud-pill">{children}</span>
    </div>
  );
}

const clamp = (v: number) => Math.max(0, Math.min(1, v));
const r4 = (v: number) => Math.round(clamp(v) * 10000) / 10000;

function anchorPoint(shape: Shape2d): [number, number] {
  switch (shape.tool) {
    case "pin":
    case "eyedropper":
      return [shape.x, shape.y];
    case "rect":
      return [shape.x + shape.w / 2, shape.y + shape.h / 2];
    case "arrow":
    case "ruler":
      return [shape.x1, shape.y1];
    case "pen":
      return shape.points[0] ?? [0.5, 0.5];
  }
}

function hitShape(shape: Shape2d, nx: number, ny: number): boolean {
  if (shape.tool === "pen") {
    const allPts = [shape.points, ...(shape.strokes ?? [])].flat();
    return allPts.some(([px, py]) => Math.hypot(px - nx, py - ny) < 0.045);
  }
  const [px, py] = anchorPoint(shape);
  return Math.hypot(px - nx, py - ny) < 0.045;
}

function ShapeSvg({
  shape,
  num,
  selected,
  w,
  h,
  showBadge = true,
}: {
  shape: Shape2d;
  num: number | string;
  selected: boolean;
  w: number;
  h: number;
  showBadge?: boolean;
}) {
  const lw = selected ? 2.2 : 1.75;
  let bx = 0;
  let by = 0;
  let body: ReactNode = null;
  switch (shape.tool) {
    case "rect":
      bx = shape.x * w;
      by = shape.y * h;
      body = <rect x={bx} y={by} width={shape.w * w} height={shape.h * h} fill="rgba(200, 82, 86, 0.12)" stroke={MARK} strokeWidth={lw} />;
      break;
    case "arrow": {
      bx = shape.x1 * w;
      by = shape.y1 * h;
      const x2 = shape.x2 * w;
      const y2 = shape.y2 * h;
      const ang = Math.atan2(y2 - by, x2 - bx);
      const head = `${x2},${y2} ${x2 - 10 * Math.cos(ang - 0.42)},${y2 - 10 * Math.sin(ang - 0.42)} ${x2 - 10 * Math.cos(ang + 0.42)},${
        y2 - 10 * Math.sin(ang + 0.42)
      }`;
      body = (
        <>
          <line x1={bx} y1={by} x2={x2} y2={y2} stroke={MARK} strokeWidth={lw} />
          <polygon points={head} fill={MARK} />
        </>
      );
      break;
    }
    case "ruler":
      bx = shape.x1 * w;
      by = shape.y1 * h;
      body = (
        <>
          <line x1={bx} y1={by} x2={shape.x2 * w} y2={shape.y2 * h} stroke={MARK} strokeWidth={lw} strokeDasharray="4 3" />
          <circle cx={bx} cy={by} r={3} fill={MARK} />
          <circle cx={shape.x2 * w} cy={shape.y2 * h} r={3} fill={MARK} />
        </>
      );
      break;
    case "pen": {
      const strokes = [shape.points, ...(shape.strokes ?? [])];
      const [first] = shape.points;
      bx = (first?.[0] ?? 0) * w;
      by = (first?.[1] ?? 0) * h;
      body = (
        <>
          {strokes.map((pts, idx) =>
            pts.length === 1 ? (
              <circle key={idx} cx={pts[0]![0] * w} cy={pts[0]![1] * h} r={lw} fill={MARK} />
            ) : (
              <polyline
                key={idx}
                points={pts.map((p) => `${p[0] * w},${p[1] * h}`).join(" ")}
                fill="none"
                stroke={MARK}
                strokeWidth={lw}
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            ),
          )}
        </>
      );
      break;
    }
    case "pin":
    case "eyedropper":
      bx = shape.x * w;
      by = shape.y * h;
      body = (
        <>
          <circle cx={bx} cy={by} r={5.5} fill={MARK} stroke="#FAFAFC" strokeWidth={1.5} />
          {shape.tool === "eyedropper" && <rect x={bx + 10} y={by - 9} width={14} height={14} fill={shape.hex} stroke="#FAFAFC" strokeWidth={1.5} />}
        </>
      );
      break;
  }
  if (!showBadge) return <g>{body}</g>;
  const label = `#${num}`;
  const tw = label.length * 6.6 + 9;
  const lx = Math.max(4, Math.min(w - tw - 4, bx));
  const ly = Math.max(4, by - 21);
  return (
    <g>
      {body}
      <rect x={lx} y={ly} width={tw} height={17} rx={4} fill={selected ? "#A83E42" : "#262830"} />
      <text x={lx + 4.5} y={ly + 12} fill="#FAFAFC" fontSize={10.5} fontWeight={600} fontFamily='"JetBrains Mono", monospace'>
        {label}
      </text>
    </g>
  );
}

interface Drag {
  tool: "rect" | "arrow" | "pen" | "ruler";
  x: number;
  y: number;
  x2: number;
  y2: number;
  points: Array<[number, number]>;
}

function dragShape(d: Drag, natural: { w: number; h: number }): Shape2d {
  switch (d.tool) {
    case "rect": {
      const x = r4(Math.min(d.x, d.x2));
      const y = r4(Math.min(d.y, d.y2));
      return { tool: "rect", x, y, w: r4(Math.min(1 - x, Math.max(0.03, Math.abs(d.x2 - d.x)))), h: r4(Math.min(1 - y, Math.max(0.04, Math.abs(d.y2 - d.y)))) };
    }
    case "arrow":
      return { tool: "arrow", x1: r4(d.x), y1: r4(d.y), x2: r4(d.x2), y2: r4(d.y2) };
    case "ruler":
      return {
        tool: "ruler",
        x1: r4(d.x),
        y1: r4(d.y),
        x2: r4(d.x2),
        y2: r4(d.y2),
        pixel_len: Math.round(Math.hypot((d.x2 - d.x) * natural.w, (d.y2 - d.y) * natural.h)),
        frame_ratio_pct: Math.round(Math.hypot(d.x2 - d.x, d.y2 - d.y) * 1000) / 10,
      };
    case "pen": {
      const step = Math.max(1, Math.ceil(d.points.length / 256));
      return { tool: "pen", points: d.points.filter((_, i) => i % step === 0).map(([x, y]) => [r4(x), r4(y)]) };
    }
  }
}

/**
 * 归一化 SVG 矢量交互层：叠加在媒体实际显示区域上，按源像素尺寸换算标尺长度，
 * 拾色从源媒体原始像素读取。
 */
export function Stage2D({
  media,
  natural,
  source,
  anns,
  videoTimeSec,
  videoFrame,
  onCommit,
  onIdleClick,
  hud,
}: {
  media: ReactNode;
  natural: { w: number; h: number } | null;
  source: () => FrameSource | null;
  anns: AnnView[];
  videoTimeSec?: number | null;
  videoFrame?: VideoFrameRef | null;
  onCommit: (shape: Shape2d) => void;
  onIdleClick?: () => void;
  hud?: ReactNode;
}) {
  const tool = useStore((s) => s.tool);
  const selected = useStore((s) => s.selected);
  const select = useStore((s) => s.select);
  const stage = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ w: 0, h: 0 });
  const [drag, setDrag] = useState<Drag | null>(null);

  useLayoutEffect(() => {
    const node = stage.current;
    if (!node) return;
    const observer = new ResizeObserver(() => setBox({ w: node.clientWidth, h: node.clientHeight }));
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  const nat = natural ?? { w: box.w || 16, h: box.h || 9 };
  const s = box.w && box.h ? Math.min(box.w / nat.w, box.h / nat.h) : 0;
  const frame = { w: nat.w * s, h: nat.h * s, left: (box.w - nat.w * s) / 2, top: (box.h - nat.h * s) / 2 };

  const down = (e: ReactMouseEvent<SVGSVGElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const at = (cx: number, cy: number): [number, number] => [clamp((cx - r.left) / r.width), clamp((cy - r.top) / r.height)];
    const [nx, ny] = at(e.clientX, e.clientY);
    if (tool === "browse" || tool === "pin3d") {
      const hit = anns.find((a) => {
        if (a.anchor.kind !== "spatial2d") return false;
        return hitShape(a.anchor.shape, nx, ny);
      });
      if (hit) select(hit.key);
      else onIdleClick?.();
      return;
    }
    if (tool === "pin") {
      onCommit({ tool: "pin", x: r4(nx), y: r4(ny) });
      return;
    }
    if (tool === "eyedropper") {
      const src = source();
      if (!src) return;
      const { hex, luminance } = samplePixel(src, nx, ny);
      onCommit({ tool: "eyedropper", x: r4(nx), y: r4(ny), hex, luminance_pct: luminance });
      return;
    }
    let current: Drag = { tool, x: nx, y: ny, x2: nx, y2: ny, points: [[nx, ny]] };
    setDrag(current);
    const move = (ev: MouseEvent) => {
      const [x2, y2] = at(ev.clientX, ev.clientY);
      current = { ...current, x2, y2, points: tool === "pen" ? [...current.points, [x2, y2]] : current.points };
      setDrag(current);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      setDrag(null);
      onCommit(dragShape(current, nat));
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const visible = anns.filter((a) => {
    if (a.anchor.kind !== "spatial2d") return false;
    if (videoTimeSec === undefined) return true;
    if (videoTimeSec === null) return false;
    if (videoFrame?.frame != null && a.anchor.video_frame?.frame != null) {
      return Math.abs(a.anchor.video_frame.frame - videoFrame.frame) <= 4;
    }
    const anchorSec = a.anchor.video_frame?.time_sec ?? a.draft?.captureTimeSec;
    if (anchorSec !== undefined) {
      return Math.abs(anchorSec - videoTimeSec) <= 0.16;
    }
    return true;
  });
  const hasActivePenDraftOnCurrentFrame = visible.some((a) => {
    if (!a.draft || a.anchor.kind !== "spatial2d" || a.anchor.shape.tool !== "pen") return false;
    if (videoTimeSec === undefined) return true;
    const vf = a.anchor.video_frame;
    if (videoFrame?.frame != null && vf?.frame != null) {
      return vf.frame === videoFrame.frame;
    }
    return vf ? Math.abs(vf.time_sec - (videoTimeSec ?? 0)) < 0.02 : false;
  });
  const cursor = tool !== "browse" ? "crosshair" : "";

  return (
    <div className={`studio-stage ${cursor}`} ref={stage}>
      <div className="stage-frame" style={{ left: frame.left, top: frame.top, width: frame.w, height: frame.h }}>
        {media}
        <svg className="stage-overlay" width={frame.w} height={frame.h} onMouseDown={down}>
          {visible.map((a) =>
            a.anchor.kind === "spatial2d" ? (
              <ShapeSvg key={a.key} shape={a.anchor.shape} num={a.seq} selected={a.key === selected} w={frame.w} h={frame.h} />
            ) : null,
          )}
          {drag && (
            <ShapeSvg
              shape={dragShape(drag, nat)}
              num="·"
              selected
              showBadge={!(drag.tool === "pen" && hasActivePenDraftOnCurrentFrame)}
              w={frame.w}
              h={frame.h}
            />
          )}
        </svg>
      </div>
      {tool !== "browse" && TIPS[tool] ? <StageHud>{TIPS[tool]}</StageHud> : hud}
    </div>
  );
}

export function ImageStudio({ project, cp, item, anns }: StudioProps) {
  const img = useRef<HTMLImageElement>(null);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const addDraft = useStore((s) => s.addDraft);
  if (item.kind !== "image") return null;
  const own = anns.filter((a) => a.itemId === item.id);
  const src = projectFileUrl(project.manifest.project_id, item.path);
  return (
    <>
      <StudioHeader cp={cp} item={item} tools={<Toolbar2D items={own} />} />
      <Stage2D
        natural={natural}
        anns={own}
        media={
          <img
            ref={img}
            className="stage-media"
            src={src}
            alt={item.title}
            draggable={false}
            onLoad={(e) => setNatural({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          />
        }
        source={() =>
          img.current && natural ? { image: img.current, width: natural.w, height: natural.h } : null
        }
        onCommit={(shape) =>
          addDraft({ projectId: project.manifest.project_id, cpId: cp.id, itemId: item.id, anchor: { kind: "spatial2d", shape } })
        }
      />
      <ComposeBar project={project} cp={cp} item={item} anns={anns} />
    </>
  );
}

function findFrameIndex(pts: readonly number[], sec: number): number {
  let lo = 0;
  let hi = pts.length - 1;
  const target = sec + 1e-4;
  let ans = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const val = pts[mid] ?? 0;
    if (val <= target) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

function resolveFrameIndex(sec: number, framePts: readonly number[] | undefined, fps: number | null): number | null {
  if (framePts && framePts.length > 0) return findFrameIndex(framePts, sec);
  if (fps !== null) return Math.floor(sec * fps + 1e-3);
  return null;
}

export const MIN_VIDEO_RATE = 0.2;
export const MAX_VIDEO_RATE = 8;
const VIDEO_RATE_PRESETS = [0.2, 0.5, 0.75, 1, 1.25, 1.5, 2, 4, 8] as const;

export function clampVideoRate(v: number): number {
  const clamped = Math.max(MIN_VIDEO_RATE, Math.min(MAX_VIDEO_RATE, v));
  return Math.round(clamped * 100) / 100;
}

export function formatVideoRate(rate: number): string {
  return `${Number(rate.toFixed(2))}×`;
}

export function isTypingElement(el: EventTarget | Element | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el.isContentEditable || el.tagName === "TEXTAREA" || el.tagName === "SELECT") return true;
  if (el.tagName === "INPUT") {
    const type = (el as HTMLInputElement).type.toLowerCase();
    return type !== "range" && type !== "button" && type !== "checkbox" && type !== "radio";
  }
  return false;
}

/** 视频 0.2× ~ 8× 倍速调节器（支持常用预设一键选、无级滑块微调、步进与双击重置 1×）。 */
export function VideoSpeedControl({
  rate,
  onChange,
  align = "right",
}: {
  rate: number;
  onChange: (next: number) => void;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const stepRate = (dir: -1 | 1) => {
    const step = rate < 2 || (rate === 2 && dir < 0) ? 0.1 : 0.5;
    onChange(clampVideoRate(rate + dir * step));
  };

  return (
    <div className="tp-speed-wrap" onClick={(e) => e.stopPropagation()}>
      <button
        type="button"
        className={`tp-btn mono tp-speed-btn ${rate !== 1 ? "modified" : ""} ${open ? "open" : ""}`}
        title="调节播放倍速 (0.2× – 8×，双击重置为 1×，滚轮微调)"
        onClick={() => setOpen((v) => !v)}
        onDoubleClick={() => onChange(1)}
        onWheel={(e) => {
          e.preventDefault();
          stepRate(e.deltaY < 0 ? 1 : -1);
        }}
      >
        <Gauge className="lu-xs" />
        <span>{formatVideoRate(rate)}</span>
      </button>

      {open && (
        <div className={`tp-speed-pop align-${align}`} role="dialog" aria-label="视频倍速调节">
          <div className="tp-speed-head">
            <span>播放速度</span>
            <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
              <span className="mono" style={{ fontWeight: 600, color: rate !== 1 ? "var(--brand)" : "var(--ink)" }}>
                {formatVideoRate(rate)}
              </span>
              {rate !== 1 && (
                <button
                  type="button"
                  className="tp-speed-reset"
                  title="恢复 1× 常速"
                  onClick={() => onChange(1)}
                >
                  <RotateCcw className="lu-xs" />
                  <span>重置</span>
                </button>
              )}
            </div>
          </div>

          <div className="tp-speed-slider-row">
            <button
              type="button"
              className="scale-step-btn"
              disabled={rate <= MIN_VIDEO_RATE}
              title="减速"
              onClick={() => stepRate(-1)}
            >
              <Minus className="lu-xs" />
            </button>
            <input
              type="range"
              className="scale-slider"
              style={{ flex: 1, width: "auto" }}
              min={MIN_VIDEO_RATE}
              max={MAX_VIDEO_RATE}
              step={0.1}
              value={rate}
              onChange={(e) => onChange(clampVideoRate(Number(e.target.value)))}
            />
            <button
              type="button"
              className="scale-step-btn"
              disabled={rate >= MAX_VIDEO_RATE}
              title="加速"
              onClick={() => stepRate(1)}
            >
              <Plus className="lu-xs" />
            </button>
          </div>

          <div className="tp-speed-presets">
            {VIDEO_RATE_PRESETS.map((preset) => (
              <button
                key={preset}
                type="button"
                className={`tp-speed-chip mono ${Math.abs(rate - preset) < 0.005 ? "on" : ""}`}
                onClick={() => {
                  onChange(preset);
                  setOpen(false);
                }}
              >
                {preset}×
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

export function VideoStudio({ project, cp, item, anns }: StudioProps) {
  const video = useRef<HTMLVideoElement>(null);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [playing, setPlaying] = useState(false);
  const [rate, setRate] = useState<number>(() => {
    const saved = Number(localStorage.getItem("zornu-video-rate"));
    return Number.isFinite(saved) && saved >= MIN_VIDEO_RATE && saved <= MAX_VIDEO_RATE ? clampVideoRate(saved) : 1;
  });
  const [sec, setSec] = useState(0);
  const [duration, setDuration] = useState(item.kind === "video" ? (item.duration_sec ?? 0) : 0);
  const [measuredFps, setMeasuredFps] = useState<number | null>(null);
  const [rangeStart, setRangeStart] = useState<number | null>(null);
  const [highlight, setHighlight] = useState<[number, number] | null>(null);
  const lastMediaTime = useRef<number | null>(null);
  const seek = useStore((s) => s.seek);
  const { addDraft, setTool, toast } = useStore.getState();

  const manifestFps = item.kind === "video" && item.fps != null && item.fps > 0 ? item.fps : null;
  const probe = useMediaProbe(
    item.kind === "video" ? project.manifest.project_id : null,
    item.kind === "video" ? item.path : null,
  );
  const probedFps = probe.data?.fps != null && probe.data.fps > 0 ? probe.data.fps : null;
  const framePts = probe.data?.frame_pts;
  const hasPts = Boolean(framePts && framePts.length > 0);
  const fps = manifestFps ?? probedFps ?? measuredFps;
  const frame = resolveFrameIndex(sec, framePts, fps);
  const hasFrameTiming = hasPts || fps !== null;
  const own = anns.filter((a) => a.itemId === item.id);

  useEffect(() => {
    if (!duration && probe.data?.duration_sec != null && probe.data.duration_sec > 0) {
      setDuration(probe.data.duration_sec);
    }
  }, [duration, probe.data]);

  const goto = useCallback(
    (target: number) => {
      const node = video.current;
      if (!node) return;
      node.pause();
      const tailPad = hasPts ? 0.0005 : fps !== null ? 1 / fps : 0.001;
      const cap = Math.max(0, (node.duration || duration) - tailPad);
      node.currentTime = Math.max(0, Math.min(target, cap));
      setSec(node.currentTime);
    },
    [duration, fps, hasPts],
  );

  const step = useCallback(
    (delta: number) => {
      if (framePts && framePts.length > 0 && frame !== null) {
        const lastPts = framePts[framePts.length - 1] ?? 0;
        if (delta > 0 && frame >= framePts.length - 1 && sec > lastPts + 0.05) {
          goto(sec + (fps !== null ? 1 / fps : 0.04));
          return;
        }
        const nextIdx = Math.max(0, Math.min(framePts.length - 1, frame + delta));
        const nextPts = framePts[nextIdx] ?? 0;
        goto(nextPts + 1e-4);
      } else if (fps !== null && frame !== null) {
        goto((frame + delta + 0.25) / fps);
      } else {
        goto(sec + delta * 0.04);
      }
    },
    [framePts, fps, frame, goto, sec],
  );

  useEffect(() => {
    const node = video.current;
    if (!node || !playing) return;
    let handle = 0;
    const tick = (_now: DOMHighResTimeStamp, meta: VideoFrameCallbackMetadata) => {
      setSec(meta.mediaTime);
      if (lastMediaTime.current !== null) {
        const dt = meta.mediaTime - lastMediaTime.current;
        if (rate === 1 && dt > 0.004 && dt < 0.25 && fps === null) {
          setMeasuredFps(Math.round((1 / dt) * 100) / 100);
        }
      }
      lastMediaTime.current = meta.mediaTime;
      handle = node.requestVideoFrameCallback(tick);
    };
    handle = node.requestVideoFrameCallback(tick);
    return () => {
      lastMediaTime.current = null;
      node.cancelVideoFrameCallback(handle);
    };
  }, [playing, fps, rate]);

  useEffect(() => {
    if (!seek || seek.itemId !== item.id) return;
    goto(seek.sec);
    setHighlight(seek.end !== undefined ? [seek.sec, seek.end] : null);
  }, [seek, item.id, goto]);

  const updateRate = useCallback((next: number) => {
    const clean = clampVideoRate(next);
    setRate(clean);
    localStorage.setItem("zornu-video-rate", String(clean));
    if (video.current) {
      video.current.playbackRate = clean;
    }
  }, []);

  const toggle = useCallback(() => {
    const node = video.current;
    if (!node) return;
    node.playbackRate = rate;
    if (node.paused) void node.play();
    else node.pause();
  }, [rate]);

  useEffect(() => {
    if (video.current) {
      video.current.playbackRate = rate;
    }
  }, [rate, item.id]);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const s = useStore.getState();
      if (s.modal !== null || s.confirm !== null) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (isTypingElement(e.target) || isTypingElement(document.activeElement)) return;
      if (e.code === "Space" || e.key === " ") {
        e.preventDefault();
        toggle();
        return;
      }
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        step(-1);
      }
      if (e.key === "ArrowRight") {
        e.preventDefault();
        step(1);
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [step, toggle]);

  if (item.kind !== "video") return null;
  const src = projectFileUrl(project.manifest.project_id, item.path);
  const total = duration || 1;
  const scrub = (e: ReactMouseEvent<HTMLDivElement>) => {
    const bar = e.currentTarget;
    const apply = (cx: number) => {
      const r = bar.getBoundingClientRect();
      goto(clamp((cx - r.left) / r.width) * total);
    };
    apply(e.clientX);
    const move = (ev: MouseEvent) => apply(ev.clientX);
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };
  const markRange = () => {
    if (!hasFrameTiming) {
      toast(probe.isPending ? "正在探测媒体真实帧时间戳，请稍候" : "该视频缺少可靠帧率信息，暂无法生成帧区间锚点");
      return;
    }
    const liveNow = video.current ? video.current.currentTime : sec;
    if (rangeStart === null) {
      video.current?.pause();
      setRangeStart(liveNow);
      toast(`已设入点 ${tc(liveNow)}，移动到出点后再次点击「区间批注」`);
      return;
    }
    const start = Math.min(rangeStart, liveNow);
    const end = Math.max(rangeStart, liveNow);
    const startFrame = resolveFrameIndex(start, framePts, fps);
    const endFrame = resolveFrameIndex(end, framePts, fps);
    if (startFrame === null || endFrame === null) return;
    setRangeStart(null);
    setHighlight([start, end]);
    addDraft({
      projectId: project.manifest.project_id,
      cpId: cp.id,
      itemId: item.id,
      anchor: {
        kind: "video_range",
        start_sec: Math.round(start * 1000) / 1000,
        end_sec: Math.round(end * 1000) / 1000,
        start_frame: startFrame,
        end_frame: endFrame,
      },
    });
  };
  const videoFrame: VideoFrameRef = {
    ...(frame !== null ? { frame } : {}),
    time_sec: Math.round(sec * 1000) / 1000,
  };
  const markers = own.flatMap((a) => {
    if (a.anchor.kind === "spatial2d") {
      const at = a.anchor.video_frame?.time_sec ?? a.draft?.captureTimeSec;
      return at !== undefined ? [{ a, at }] : [];
    }
    return a.anchor.kind === "video_range" ? [{ a, at: a.anchor.start_sec }] : [];
  });
  const range = rangeStart !== null ? ([Math.min(rangeStart, sec), Math.max(rangeStart, sec)] as const) : highlight;

  return (
    <>
      <StudioHeader cp={cp} item={item} tools={<Toolbar2D items={own} />} />
      <Stage2D
        natural={natural}
        anns={own}
        videoTimeSec={playing ? null : sec}
        videoFrame={playing ? null : videoFrame}
        media={
          <video
            ref={video}
            className="stage-media"
            src={src}
            preload="auto"
            playsInline
            onLoadedMetadata={(e) => {
              e.currentTarget.playbackRate = rate;
              setNatural({ w: e.currentTarget.videoWidth, h: e.currentTarget.videoHeight });
              setDuration(e.currentTarget.duration);
            }}
            onPlay={() => {
              setPlaying(true);
              setTool("browse");
            }}
            onPause={(e) => {
              setPlaying(false);
              setSec(e.currentTarget.currentTime);
            }}
            onSeeked={(e) => setSec(e.currentTarget.currentTime)}
          />
        }
        source={() =>
          video.current && natural ? { image: video.current, width: natural.w, height: natural.h } : null
        }
        onIdleClick={toggle}
        onCommit={(shape) => {
          const node = video.current;
          node?.pause();
          if (!hasFrameTiming && probe.isPending) {
            toast("正在探测视频真实帧率，请稍候再标帧");
            return;
          }
          const liveSec = node ? node.currentTime : sec;
          const roundedSec = Math.round(liveSec * 1000) / 1000;
          const liveFrame = resolveFrameIndex(liveSec, framePts, fps);
          const vf: VideoFrameRef = {
            ...(liveFrame !== null ? { frame: liveFrame } : {}),
            time_sec: roundedSec,
          };
          const captureReady =
            node && natural && node.readyState >= 2
              ? captureImmediateFrame({ image: node, width: natural.w, height: natural.h })
              : undefined;
          addDraft({
            projectId: project.manifest.project_id,
            cpId: cp.id,
            itemId: item.id,
            anchor: {
              kind: "spatial2d",
              video_frame: vf,
              shape,
            },
            captureTimeSec: roundedSec,
            ...(captureReady ? { captureReady } : {}),
          });
        }}
      />
      <div className="studio-transport">
        <button type="button" className="tp-btn" onClick={toggle} title="播放 / 暂停 (Space)">
          {playing ? <Pause className="lu lu-sm" /> : <Play className="lu lu-sm" />}
        </button>
        <button type="button" className="tp-btn mono" onClick={() => step(-1)} title={hasFrameTiming ? "上一帧" : "后退 40ms"}>
          <StepBack className="lu lu-sm" />
          <span>{hasFrameTiming ? "-1F" : "-40ms"}</span>
        </button>
        <button type="button" className="tp-btn mono" onClick={() => step(1)} title={hasFrameTiming ? "下一帧" : "前进 40ms"}>
          <span>{hasFrameTiming ? "+1F" : "+40ms"}</span>
          <StepForward className="lu lu-sm" />
        </button>
        <span className="mono" style={{ fontSize: 11.5, color: "var(--ink)", minWidth: 158 }}>
          {frame !== null ? `${tc(sec)} · F#${frame}` : probe.isPending ? `${tc(sec)} · 读取帧率…` : tc(sec)}
        </span>
        <div className="tp-scrubber" onMouseDown={scrub}>
          <div className="tp-rail">
            {range && (
              <div
                className="tp-range-hl"
                style={{ left: `${(range[0] / total) * 100}%`, width: `${((range[1] - range[0]) / total) * 100}%` }}
              />
            )}
            <div className="tp-fill" style={{ width: `${Math.min(100, (sec / total) * 100).toFixed(1)}%` }} />
            {markers.map(({ a, at }) => (
              <span
                key={a.key}
                className="tp-marker"
                style={{ left: `${Math.min(100, (at / total) * 100).toFixed(1)}%` }}
                title={`#${a.seq} · ${anchorLabel(a.anchor)}`}
                onMouseDown={(e) => {
                  e.stopPropagation();
                  useStore.getState().select(a.key);
                  goto(at);
                }}
              />
            ))}
          </div>
        </div>
        <VideoSpeedControl rate={rate} onChange={updateRate} />
        <button
          type="button"
          className="tp-btn"
          disabled={!hasFrameTiming}
          onClick={markRange}
          title={hasFrameTiming ? "标记视频时间段区间批注" : "缺少帧率信息时无法创建帧区间锚点"}
        >
          <Brackets className="lu lu-sm" />
          <span>{rangeStart === null ? "区间批注" : `设出点 · 入 ${tc(rangeStart)}`}</span>
        </button>
      </div>
      <ComposeBar project={project} cp={cp} item={item} anns={anns} />
    </>
  );
}
