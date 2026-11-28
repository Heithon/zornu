/* 无影棚程序化预览画布，移植自交互原型，随浅/深色切换石白影棚与碳黑影棚。 */
import type { Shape } from "./meta";

export interface Palette {
  bg: string;
  glow: string;
  grid: string;
  quadLine: string;
  quadLbl: string;
  wire: string;
  wireMid: string;
  wireFaint: string;
  joint: string;
  jade: string;
  steel: string;
  iris: string;
  ochre: string;
  axX: string;
  axY: string;
  axZ: string;
  waveIdle: string;
  cellIdle: string;
  rippleRgb: string;
  irisRgb: string;
}

export function palette(): Palette {
  const dark = document.documentElement.dataset.theme === "dark";
  return dark
    ? {
        bg: "#131419",
        glow: "rgba(255, 255, 255, 0.045)",
        grid: "rgba(255, 255, 255, 0.055)",
        quadLine: "rgba(255, 255, 255, 0.075)",
        quadLbl: "rgba(255, 255, 255, 0.42)",
        wire: "rgba(232, 234, 240, 0.84)",
        wireMid: "rgba(232, 234, 240, 0.45)",
        wireFaint: "rgba(232, 234, 240, 0.24)",
        joint: "#E8EAEE",
        jade: "#65A88E",
        steel: "#749EC7",
        iris: "#948FC7",
        ochre: "#C99D63",
        axX: "#C46868",
        axY: "#5DA386",
        axZ: "#6A96C4",
        waveIdle: "rgba(255, 255, 255, 0.16)",
        cellIdle: "rgba(255, 255, 255, 0.10)",
        rippleRgb: "232, 234, 240",
        irisRgb: "148, 143, 199",
      }
    : {
        bg: "#E8EAEF",
        glow: "rgba(255, 255, 255, 0.72)",
        grid: "rgba(28, 30, 38, 0.065)",
        quadLine: "rgba(28, 30, 38, 0.08)",
        quadLbl: "rgba(28, 30, 38, 0.46)",
        wire: "rgba(29, 31, 38, 0.80)",
        wireMid: "rgba(29, 31, 38, 0.44)",
        wireFaint: "rgba(29, 31, 38, 0.22)",
        joint: "#1D1E22",
        jade: "#2E6F57",
        steel: "#3A6289",
        iris: "#57538A",
        ochre: "#946328",
        axX: "#B04A4A",
        axY: "#35785B",
        axZ: "#3D6A96",
        waveIdle: "rgba(28, 30, 38, 0.14)",
        cellIdle: "rgba(28, 30, 38, 0.085)",
        rippleRgb: "29, 31, 38",
        irisRgb: "87, 83, 138",
      };
}

export function fitCanvas(c: HTMLCanvasElement) {
  const dpr = window.devicePixelRatio || 1;
  const w = c.clientWidth || 240;
  const h = c.clientHeight || 150;
  if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
  }
  const ctx = c.getContext("2d");
  if (!ctx) throw new Error("浏览器不支持 Canvas 2D");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, w, h };
}

type V3 = [number, number, number];

export function proj3(x: number, y: number, z: number, yaw: number, pitch: number, cx: number, cy: number, s: number) {
  const x1 = x * Math.cos(yaw) - y * Math.sin(yaw);
  const y1 = x * Math.sin(yaw) + y * Math.cos(yaw);
  const z2 = z * Math.cos(pitch) - y1 * Math.sin(pitch);
  const y2 = z * Math.sin(pitch) + y1 * Math.cos(pitch);
  const f = 5.2 / (5.2 + y2 * 0.24);
  return [cx + x1 * s * f, cy - z2 * s * f] as const;
}

export type PreviewMode = "axis" | "3d" | "rig" | "quad";

export interface PreviewOptions {
  yaw?: number;
  pitch?: number;
  mode?: PreviewMode;
  rot?: number;
}

export function drawPreview(canvas: HTMLCanvasElement, shape: Shape, p = 0.35, opts: PreviewOptions = {}) {
  const { ctx, w, h } = fitCanvas(canvas);
  const pal = palette();
  ctx.fillStyle = pal.bg;
  ctx.fillRect(0, 0, w, h);
  const grad = ctx.createRadialGradient(w * 0.5, h * 0.42, 6, w * 0.5, h * 0.5, w * 0.68);
  grad.addColorStop(0, pal.glow);
  grad.addColorStop(1, "rgba(128,128,128,0)");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, w, h);

  const cx = w / 2;
  const cy = h * 0.58;
  const yaw = opts.yaw ?? (p - 0.5) * 2.4;
  const pitch = opts.pitch ?? 0.32;

  if (opts.mode === "quad") {
    const views = ["FRONT (−Y)", "RIGHT (+X)", "TOP (+Z)", "PERSP"];
    for (let i = 0; i < 4; i++) {
      const qx = (i % 2) * (w / 2);
      const qy = Math.floor(i / 2) * (h / 2);
      ctx.strokeStyle = pal.quadLine;
      ctx.strokeRect(qx, qy, w / 2, h / 2);
      ctx.fillStyle = pal.quadLbl;
      ctx.font = '9.5px "JetBrains Mono", monospace';
      ctx.fillText(views[i] ?? "", qx + 8, qy + 14);
      drawWireModel(ctx, qx + w / 4, qy + (h / 2) * 0.65, shape, i * 1.2 + (opts.rot ?? 0), 0.25, 0.48, false, p, pal);
    }
    return;
  }

  const is3d = !["audio", "wave", "grid", "skilldoc"].includes(shape);
  const sc = h * 0.17;
  if (h >= 40 && is3d) {
    ctx.strokeStyle = pal.grid;
    ctx.lineWidth = 1;
    for (let i = -2; i <= 2; i++) {
      const a = proj3(i, -2, 0, yaw, pitch, cx, cy, sc);
      const b = proj3(i, 2, 0, yaw, pitch, cx, cy, sc);
      ctx.beginPath();
      ctx.moveTo(a[0], a[1]);
      ctx.lineTo(b[0], b[1]);
      ctx.stroke();
      const c1 = proj3(-2, i, 0, yaw, pitch, cx, cy, sc);
      const d1 = proj3(2, i, 0, yaw, pitch, cx, cy, sc);
      ctx.beginPath();
      ctx.moveTo(c1[0], c1[1]);
      ctx.lineTo(d1[0], d1[1]);
      ctx.stroke();
    }
  }

  if (opts.mode === "axis" && is3d) {
    const o = proj3(0, 0, 0, yaw, pitch, cx, cy, sc);
    const axes: Array<[string, V3, string]> = [
      ["+X", [2.1, 0, 0], pal.axX],
      ["+Y", [0, 2.1, 0], pal.axY],
      ["+Z", [0, 0, 1.9], pal.axZ],
    ];
    for (const [lbl, [x, y, z], col] of axes) {
      const e = proj3(x, y, z, yaw, pitch, cx, cy, sc);
      ctx.strokeStyle = col;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(o[0], o[1]);
      ctx.lineTo(e[0], e[1]);
      ctx.stroke();
      ctx.fillStyle = col;
      ctx.font = '600 9.5px "JetBrains Mono", monospace';
      ctx.fillText(lbl, e[0] + 4, e[1] + 3);
    }
  }

  drawWireModel(ctx, cx, cy, shape, yaw, pitch, h / 164, opts.mode === "rig", p, pal);
}

function drawWireModel(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  shape: Shape,
  yaw: number,
  pitch: number,
  scale: number,
  showRig: boolean,
  p: number,
  pal: Palette,
) {
  const s = 30 * scale;
  const P = (v: V3) => proj3(v[0], v[1], v[2], yaw, pitch, cx, cy, s);
  const L = (a: V3, b: V3, col = pal.wire, lw = 1.35) => {
    const p1 = P(a);
    const p2 = P(b);
    ctx.strokeStyle = col;
    ctx.lineWidth = lw;
    ctx.beginPath();
    ctx.moveTo(p1[0], p1[1]);
    ctx.lineTo(p2[0], p2[1]);
    ctx.stroke();
  };
  const at = <T,>(arr: readonly T[], i: number): T => {
    const v = arr[i];
    if (v === undefined) throw new Error("线框索引越界");
    return v;
  };

  switch (shape) {
    case "car": {
      const box: V3[] = [
        [-0.85, -1.55, 0.3], [0.85, -1.55, 0.3], [0.85, 1.55, 0.3], [-0.85, 1.55, 0.3],
        [-0.7, -0.85, 0.92], [0.7, -0.85, 0.92], [0.7, 0.75, 0.92], [-0.7, 0.75, 0.92],
      ];
      const edges = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]] as const;
      for (const [i, j] of edges) L(at(box, i), at(box, j));
      for (const [wx, wy] of [[-0.88, 1.02], [0.88, 1.02], [-0.88, -1.02], [0.88, -1.02]] as const) {
        L([wx, wy, 0.44], [wx, wy, 0], pal.jade, 1.9);
      }
      return;
    }
    case "robot": {
      const j: V3[] = [
        [0, 0, 0.9], [0, 0, 1.45], [0, 0, 1.82],
        [-0.28, 0.12, 0], [-0.28, 0.18, 0.48], [0.28, -0.12, 0], [0.28, -0.06, 0.48],
        [-0.45, -0.1, 1.0], [-0.36, 0, 1.4], [0.45, -0.15, 1.04], [0.36, 0, 1.4],
      ];
      const ring: V3[] = [[-0.32, -0.2, 0.9], [0.32, -0.2, 0.9], [0.32, 0.2, 0.9], [-0.32, 0.2, 0.9]];
      ring.forEach((pt, i) => {
        const nx = at(ring, (i + 1) % 4);
        L(pt, nx, pal.wireFaint, 1.1);
        L([pt[0], pt[1], 1.48], [nx[0], nx[1], 1.48], pal.wireMid, 1.15);
        L(pt, [pt[0], pt[1], 1.48], pal.wireFaint, 1.0);
      });
      const bone = showRig ? pal.jade : pal.wire;
      const bones = [[0, 1], [1, 2], [0, 4], [4, 3], [0, 6], [6, 5], [1, 8], [8, 7], [1, 10], [10, 9]] as const;
      for (const [a, b] of bones) L(at(j, a), at(j, b), bone, 1.6);
      for (const pt of j) {
        const [jx, jy] = P(pt);
        ctx.fillStyle = showRig ? pal.ochre : pal.joint;
        ctx.beginPath();
        ctx.arc(jx, jy, showRig ? 2.8 : 1.7, 0, Math.PI * 2);
        ctx.fill();
      }
      return;
    }
    case "city":
    case "blocks": {
      const towers = [[-1.1, -0.8, 1.5], [0.1, -1.0, 2.0], [1.1, -0.5, 1.2], [-0.7, 0.7, 1.1], [0.7, 0.8, 1.6]] as const;
      towers.forEach(([tx, ty, th], idx) => {
        const r = 0.42;
        const base: V3[] = [[tx - r, ty - r, 0], [tx + r, ty - r, 0], [tx + r, ty + r, 0], [tx - r, ty + r, 0]];
        base.forEach((pt, i) => {
          const nx = at(base, (i + 1) % 4);
          L(pt, nx, pal.wireFaint, 1);
          L([pt[0], pt[1], th], [nx[0], nx[1], th], idx === 1 ? pal.iris : pal.wire, 1.3);
          L(pt, [pt[0], pt[1], th], pal.wireMid, 1.05);
        });
      });
      return;
    }
    case "audio":
      for (let i = 0; i < 28; i++) {
        const ratio = i / 28;
        const amp = (Math.sin(i * 0.75 + p * 8) * 0.4 + Math.cos(i * 1.6) * 0.3 + 0.5) * 42 * scale;
        ctx.fillStyle = ratio <= p ? pal.jade : pal.waveIdle;
        ctx.beginPath();
        ctx.roundRect(cx - 84 * scale + i * 6.2 * scale, cy - 10 - amp / 2, Math.max(1.8, 2.8 * scale), Math.max(3, amp), 1.5);
        ctx.fill();
      }
      return;
    case "skilldoc": {
      const docW = 108 * scale;
      const docH = 74 * scale;
      const dx = cx - docW / 2;
      const dy = cy - 8 - docH / 2;
      ctx.fillStyle = pal.glow;
      ctx.strokeStyle = pal.wireMid;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.roundRect(dx, dy, docW, docH, 5);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = pal.iris;
      ctx.beginPath();
      ctx.roundRect(dx + 10 * scale, dy + 10 * scale, 34 * scale, 5 * scale, 2);
      ctx.fill();
      [0.78, 0.64, 0.72, 0.48].forEach((wr, idx) => {
        ctx.fillStyle = idx === 1 ? pal.jade : pal.wireMid;
        ctx.beginPath();
        ctx.roundRect(dx + 10 * scale, dy + (23 + idx * 11) * scale, (docW - 20 * scale) * wr, 3.6 * scale, 1.8);
        ctx.fill();
      });
      return;
    }
    case "wave":
      for (let r = 1; r <= 5; r++) {
        const rad = ((p * 36 + r * 15) % 75) + 8;
        const alpha = Math.max(0.12, 0.72 - rad / 105).toFixed(2);
        ctx.strokeStyle = r === 2 ? `rgba(${pal.irisRgb},${alpha})` : `rgba(${pal.rippleRgb},${alpha})`;
        ctx.lineWidth = 1.25;
        ctx.beginPath();
        ctx.ellipse(cx, cy - 8, rad * 1.35 * scale, rad * 0.5 * scale, 0, 0, Math.PI * 2);
        ctx.stroke();
      }
      return;
    case "cam":
      L([0, 0, 0.9], [-1.2, 1.8, 1.5], pal.wireMid, 1.15);
      L([0, 0, 0.9], [1.2, 1.8, 1.5], pal.wireMid, 1.15);
      L([0, 0, 0.9], [-1.2, 1.8, 0.3], pal.wireMid, 1.15);
      L([0, 0, 0.9], [1.2, 1.8, 0.3], pal.wireMid, 1.15);
      L([-1.2, 1.8, 1.5], [1.2, 1.8, 1.5], pal.jade, 1.5);
      L([1.2, 1.8, 1.5], [1.2, 1.8, 0.3], pal.jade, 1.5);
      L([1.2, 1.8, 0.3], [-1.2, 1.8, 0.3], pal.jade, 1.5);
      L([-1.2, 1.8, 0.3], [-1.2, 1.8, 1.5], pal.jade, 1.5);
      return;
    case "grid":
      for (let r = 0; r < 3; r++) {
        for (let c = 0; c < 3; c++) {
          const hi = Math.floor(p * 8.99) === r * 3 + c;
          ctx.fillStyle = hi ? pal.steel : pal.cellIdle;
          ctx.beginPath();
          ctx.roundRect(cx - 56 * scale + c * 39 * scale, cy - 40 * scale + r * 25 * scale, 33 * scale, 19 * scale, 3);
          ctx.fill();
        }
      }
      return;
  }
}

/** Demo 入口看板小卡：深色影棚上标出试玩地址。 */
export function drawLinkTile(canvas: HTMLCanvasElement, url: string) {
  const { ctx, w, h } = fitCanvas(canvas);
  ctx.fillStyle = "#121318";
  ctx.fillRect(0, 0, w, h);
  ctx.strokeStyle = "rgba(232,234,240,0.12)";
  for (let l = -2; l <= 2; l++) {
    ctx.beginPath();
    ctx.moveTo(w / 2 + l * 18, h * 0.35);
    ctx.lineTo(w / 2 + l * (w * 0.24), h);
    ctx.stroke();
  }
  ctx.fillStyle = "#749EC7";
  ctx.fillRect(w * 0.12, h * 0.3, w * 0.04, 3);
  ctx.fillStyle = "#C86B6E";
  ctx.fillRect(w * 0.78, h * 0.26, w * 0.05, 3);
  ctx.fillStyle = "rgba(234,236,239,0.86)";
  ctx.font = '600 10.5px "JetBrains Mono", monospace';
  const text = url.replace(/^https?:\/\//, "");
  ctx.fillText(text.length > 28 ? `${text.slice(0, 27)}…` : text, 10, h - 12);
}
