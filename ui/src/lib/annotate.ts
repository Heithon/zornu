/* 原帧与带 #N 绛红标号合成图的双图光栅化（OffscreenCanvas），长边封顶 1920px。 */
import type { Shape2d } from "../types/generated";

export const MARK = "#C85256";
const MAX_EDGE = 1920;

export function drawShape(
  ctx: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D,
  w: number,
  h: number,
  shape: Shape2d,
  num: number,
  selected: boolean,
  unit = 1,
) {
  ctx.save();
  ctx.strokeStyle = MARK;
  ctx.fillStyle = MARK;
  ctx.lineWidth = (selected ? 2.2 : 1.75) * unit;
  let bx = 0;
  let by = 0;
  switch (shape.tool) {
    case "rect":
      bx = shape.x * w;
      by = shape.y * h;
      ctx.fillStyle = "rgba(200, 82, 86, 0.12)";
      ctx.fillRect(bx, by, shape.w * w, shape.h * h);
      ctx.strokeRect(bx, by, shape.w * w, shape.h * h);
      break;
    case "arrow":
    case "ruler": {
      bx = shape.x1 * w;
      by = shape.y1 * h;
      const x2 = shape.x2 * w;
      const y2 = shape.y2 * h;
      if (shape.tool === "ruler") ctx.setLineDash([4 * unit, 3 * unit]);
      ctx.beginPath();
      ctx.moveTo(bx, by);
      ctx.lineTo(x2, y2);
      ctx.stroke();
      ctx.setLineDash([]);
      if (shape.tool === "arrow") {
        const ang = Math.atan2(y2 - by, x2 - bx);
        const head = 10 * unit;
        ctx.beginPath();
        ctx.moveTo(x2, y2);
        ctx.lineTo(x2 - head * Math.cos(ang - 0.42), y2 - head * Math.sin(ang - 0.42));
        ctx.lineTo(x2 - head * Math.cos(ang + 0.42), y2 - head * Math.sin(ang + 0.42));
        ctx.closePath();
        ctx.fill();
      } else {
        ctx.beginPath();
        ctx.arc(bx, by, 3 * unit, 0, Math.PI * 2);
        ctx.arc(x2, y2, 3 * unit, 0, Math.PI * 2);
        ctx.fill();
      }
      break;
    }
    case "pen": {
      const strokes = [shape.points, ...(shape.strokes ?? [])];
      const [first] = shape.points;
      if (first) {
        bx = first[0] * w;
        by = first[1] * h;
      }
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      for (const pts of strokes) {
        const [head, ...rest] = pts;
        if (!head) continue;
        if (rest.length === 0) {
          ctx.beginPath();
          ctx.arc(head[0] * w, head[1] * h, ctx.lineWidth * 0.65, 0, Math.PI * 2);
          ctx.fill();
        } else {
          ctx.beginPath();
          ctx.moveTo(head[0] * w, head[1] * h);
          for (const p of rest) ctx.lineTo(p[0] * w, p[1] * h);
          ctx.stroke();
        }
      }
      break;
    }
    case "pin":
    case "eyedropper":
      bx = shape.x * w;
      by = shape.y * h;
      ctx.beginPath();
      ctx.arc(bx, by, 5.5 * unit, 0, Math.PI * 2);
      ctx.fill();
      ctx.strokeStyle = "#FAFAFC";
      ctx.lineWidth = 1.5 * unit;
      ctx.stroke();
      if (shape.tool === "eyedropper") {
        ctx.fillStyle = shape.hex;
        ctx.fillRect(bx + 10 * unit, by - 9 * unit, 14 * unit, 14 * unit);
        ctx.strokeRect(bx + 10 * unit, by - 9 * unit, 14 * unit, 14 * unit);
      }
      break;
  }
  const label = `#${num}`;
  ctx.font = `600 ${10.5 * unit}px "JetBrains Mono", monospace`;
  const tw = ctx.measureText(label).width + 9 * unit;
  const lx = Math.max(4 * unit, Math.min(w - tw - 4 * unit, bx));
  const ly = Math.max(4 * unit, by - 21 * unit);
  ctx.fillStyle = selected ? "#A83E42" : "#262830";
  ctx.beginPath();
  ctx.roundRect(lx, ly, tw, 17 * unit, 4 * unit);
  ctx.fill();
  ctx.fillStyle = "#FAFAFC";
  ctx.fillText(label, lx + 4.5 * unit, ly + 12 * unit);
  ctx.restore();
}

export function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`无法加载图像 ${src}`));
    img.src = src;
  });
}

/** 在独立的 video 元素中精确定位到指定时间并返回该帧。 */
export function grabVideoFrame(src: string, timeSec: number): Promise<HTMLVideoElement> {
  return new Promise((resolve, reject) => {
    const video = document.createElement("video");
    video.muted = true;
    video.preload = "auto";
    video.onerror = () => reject(new Error(`无法解码视频 ${src}`));
    video.onloadedmetadata = () => {
      video.currentTime = Math.min(timeSec, Math.max(0, video.duration - 0.001));
    };
    video.onseeked = () => resolve(video);
    video.src = src;
  });
}

export interface FrameSource {
  image: CanvasImageSource;
  width: number;
  height: number;
  close?: () => void;
}

export async function exportDualPng(source: FrameSource, shape: Shape2d, num: number) {
  const scale = Math.min(1, MAX_EDGE / Math.max(source.width, source.height));
  const w = Math.max(1, Math.round(source.width * scale));
  const h = Math.max(1, Math.round(source.height * scale));
  const canvas = new OffscreenCanvas(w, h);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("浏览器不支持 OffscreenCanvas 2D");
  ctx.drawImage(source.image, 0, 0, w, h);
  const raw = await canvas.convertToBlob({ type: "image/png" });
  drawShape(ctx, w, h, shape, num, true, Math.max(1, Math.max(w, h) / 960));
  const marked = await canvas.convertToBlob({ type: "image/png" });
  return { raw, marked };
}

/** 在用户落笔瞬间同步拷贝当前画面到独立 OffscreenCanvas 并编码为 PNG，防止后续跳帧或未知帧率回退 0s 截错图。 */
export function captureImmediateFrame(source: FrameSource): Promise<Blob> {
  const scale = Math.min(1, MAX_EDGE / Math.max(source.width, source.height));
  const w = Math.max(1, Math.round(source.width * scale));
  const h = Math.max(1, Math.round(source.height * scale));
  const canvas = new OffscreenCanvas(w, h);
  const ctx = canvas.getContext("2d");
  if (!ctx) return Promise.reject(new Error("浏览器不支持 OffscreenCanvas 2D"));
  ctx.drawImage(source.image, 0, 0, w, h);
  return canvas.convertToBlob({ type: "image/png" });
}

/** 读取源媒体上一点的颜色与相对明度。 */
export function samplePixel(source: FrameSource, nx: number, ny: number) {
  const canvas = new OffscreenCanvas(source.width, source.height);
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("浏览器不支持 OffscreenCanvas 2D");
  ctx.drawImage(source.image, 0, 0, source.width, source.height);
  const x = Math.min(source.width - 1, Math.round(nx * source.width));
  const y = Math.min(source.height - 1, Math.round(ny * source.height));
  const [r = 0, g = 0, b = 0] = ctx.getImageData(x, y, 1, 1).data;
  const hex = `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase()}` as const;
  const luminance = Math.round((0.2126 * r + 0.7152 * g + 0.0722 * b) / 2.55);
  return { hex, luminance: Math.max(0, Math.min(100, luminance)) };
}
