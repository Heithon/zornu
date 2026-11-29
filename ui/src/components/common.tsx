import { CircleCheck } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from "react";
import { assetPreviewUrl } from "../api/client";
import { drawPreview, type PreviewOptions } from "../lib/draw";
import type { Shape } from "../lib/meta";
import { useStore, type ModalName } from "../store";

/** 原型中的分段切换器，滑块随选中项测量位置。 */
export function Seg<T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: ReadonlyArray<readonly [T, string]>;
  onChange: (value: T) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const thumb = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const sync = () => {
      const active = ref.current?.querySelector<HTMLButtonElement>(".seg-btn.on");
      if (active && thumb.current) {
        thumb.current.style.width = `${active.offsetWidth}px`;
        thumb.current.style.transform = `translateX(${active.offsetLeft - 2}px)`;
      }
    };
    sync();
    window.addEventListener("resize", sync);
    return () => window.removeEventListener("resize", sync);
  });
  return (
    <div
      className="seg"
      ref={ref}
      style={{ width: "100%", display: "grid", gridTemplateColumns: `repeat(${options.length}, 1fr)` }}
    >
      <div className="seg-thumb" ref={thumb} />
      {options.map(([key, label]) => (
        <button
          key={key}
          type="button"
          className={`seg-btn ${value === key ? "on" : ""}`}
          style={{ justifyContent: "center" }}
          onClick={() => onChange(key)}
        >
          {label}
        </button>
      ))}
    </div>
  );
}

export function Modal({
  name,
  width,
  className = "",
  children,
}: {
  name: ModalName;
  width?: number;
  className?: string;
  children: ReactNode;
}) {
  const open = useStore((s) => s.modal === name);
  const close = useStore((s) => s.closeModal);
  return (
    <div className={`modal ${className} ${open ? "on" : ""}`}>
      <div className="modal-scrim" onClick={close} />
      <div className="dialog" style={width ? { width } : undefined}>
        {open && children}
      </div>
    </div>
  );
}

/** 程序化无影棚预览；悬停水平刮擦切换角度，主题切换时重绘。 */
export function PreviewCanvas({
  shape,
  p = 0.35,
  options,
  scrub = false,
}: {
  shape: Shape;
  p?: number;
  options?: PreviewOptions;
  scrub?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const bar = useRef<HTMLElement>(null);
  const theme = useStore((s) => s.theme);
  useEffect(() => {
    const node = canvas.current;
    if (!node) return;
    const draw = () => drawPreview(node, shape, p, options);
    draw();
    const observer = new ResizeObserver(draw);
    observer.observe(node);
    return () => observer.disconnect();
  }, [shape, p, options, theme]);
  if (!scrub) return <canvas ref={canvas} />;
  const move = (e: ReactMouseEvent<HTMLCanvasElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    if (bar.current) bar.current.style.width = `${(ratio * 100).toFixed(1)}%`;
    drawPreview(e.currentTarget, shape, ratio, options);
  };
  const leave = (e: ReactMouseEvent<HTMLCanvasElement>) => {
    if (bar.current) bar.current.style.width = "35%";
    drawPreview(e.currentTarget, shape, p, options);
  };
  return (
    <>
      <canvas ref={canvas} onMouseMove={move} onMouseLeave={leave} />
      <div className="scrub-track">
        <i ref={bar} />
      </div>
    </>
  );
}

/** 优先加载资产包内 previews/ 真实缩略图，缺失时回退为程序化线框。 */
export function AssetThumb({
  uid,
  shape,
  p = 0.35,
  scrub = false,
}: {
  uid: string;
  shape: Shape;
  p?: number;
  scrub?: boolean;
}) {
  const coverRev = useStore((s) => s.coverRev);
  const key = `${uid}@${coverRev}`;
  const [failedKey, setFailedKey] = useState<string | null>(null);
  if (failedKey === key) {
    return <PreviewCanvas shape={shape} p={p} scrub={scrub} />;
  }
  return (
    <img
      className="asset-cover-img"
      src={assetPreviewUrl(uid, coverRev)}
      alt=""
      loading="lazy"
      draggable={false}
      onError={() => setFailedKey(key)}
    />
  );
}

export function Toasts() {
  const toasts = useStore((s) => s.toasts);
  const dismiss = useStore((s) => s.dismissToast);
  return (
    <div className="toast-stack">
      {toasts.map((t) => (
        <div key={t.id} className="toast">
          <CircleCheck className="lu lu-sm" />
          <span>{t.msg}</span>
          {t.action && (
            <button
              type="button"
              onClick={() => {
                t.action?.run();
                dismiss(t.id);
              }}
            >
              {t.action.label}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}

export async function copyText(text: string, done: string) {
  await navigator.clipboard.writeText(text);
  useStore.getState().toast(done);
}
