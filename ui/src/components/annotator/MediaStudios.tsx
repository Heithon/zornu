import { Camera, Crosshair, ExternalLink, MousePointer, Play, RotateCcw, RotateCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { projectFileUrl } from "../../api/client";
import { errorText } from "../../lib/format";
import { captureKey, useStore } from "../../store";
import { PreviewCanvas } from "../common";
import { entryKey, useEntryAction } from "../shell/StageHeader";
import { ModelView } from "./LazyModelView";
import { Stage2D, StageHud, Toolbar2D } from "./Stage2D";
import { ComposeBar, StudioHeader, type StudioProps } from "./StudioParts";

/** 3D 交付物：轨道检视与 BVH 表面射线打点，标号随模型旋转实时投影。 */
export function MeshStudio({ project, cp, item, anns }: StudioProps) {
  const tool = useStore((s) => s.tool);
  const selected = useStore((s) => s.selected);
  const { setTool, addDraft } = useStore.getState();
  if (item.kind !== "3d") return null;
  const own = anns.filter((a) => a.itemId === item.id);
  const pins = own.flatMap((a) =>
    a.anchor.kind === "surface3d"
      ? [{ key: a.key, num: a.seq, mesh: a.anchor.mesh_name, world: a.anchor.world_xyz, normal: a.anchor.normal, selected: a.key === selected }]
      : [],
  );
  const tools = (
    <div className="ann-toolbar">
      <button type="button" className={`ann-tool ${tool !== "pin3d" ? "on" : ""}`} onClick={() => setTool("browse")}>
        <MousePointer className="lu lu-sm" />
        <span>旋转查看</span>
      </button>
      <button type="button" className={`ann-tool ${tool === "pin3d" ? "on" : ""}`} onClick={() => setTool("pin3d")}>
        <Crosshair className="lu lu-sm" />
        <span>点击标记部件</span>
      </button>
    </div>
  );
  return (
    <>
      <StudioHeader cp={cp} item={item} tools={tools} />
      <div className={`studio-stage ${tool === "pin3d" ? "crosshair" : "grab"}`}>
        <ModelView
          url={projectFileUrl(project.manifest.project_id, item.path)}
          pick={tool === "pin3d"}
          pins={pins}
          fallback={<PreviewCanvas shape="blocks" options={{ mode: "axis" }} />}
          onPick={(p) =>
            addDraft({
              projectId: project.manifest.project_id,
              cpId: cp.id,
              itemId: item.id,
              anchor: {
                kind: "surface3d",
                mesh_name: p.mesh,
                local_xyz: p.local,
                world_xyz: p.world,
                normal: p.normal,
                camera_orbit: p.orbit,
              },
            })
          }
        />
        <StageHud>
          {tool === "pin3d" ? "点击模型表面任意部位自动拾取 Mesh 名称与三维局部坐标 (x, y, z)" : `${item.path} · 拖拽旋转检视`}
        </StageHud>
      </div>
      <ComposeBar project={project} cp={cp} item={item} anns={anns} />
    </>
  );
}

async function grabTab(target: HTMLElement | null) {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false, preferCurrentTab: true } as DisplayMediaStreamOptions);
  try {
    const video = document.createElement("video");
    video.srcObject = stream;
    video.muted = true;
    await video.play();
    await new Promise((r) => requestAnimationFrame(r));
    const vw = video.videoWidth;
    const vh = video.videoHeight;
    const rect = target?.getBoundingClientRect();
    const kx = vw / window.innerWidth;
    const ky = vh / window.innerHeight;
    const crop = rect
      ? { x: rect.left * kx, y: rect.top * ky, w: rect.width * kx, h: rect.height * ky }
      : { x: 0, y: 0, w: vw, h: vh };
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(crop.w));
    canvas.height = Math.max(1, Math.round(crop.h));
    canvas.getContext("2d")?.drawImage(video, crop.x, crop.y, crop.w, crop.h, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, "image/png"));
    if (!blob) throw new Error("抓拍失败");
    return { blob, url: URL.createObjectURL(blob), width: canvas.width, height: canvas.height };
  } finally {
    for (const track of stream.getTracks()) track.stop();
  }
}

/**
 * Web Demo：内嵌 iframe 常驻挂载（打开弹窗或进入抓拍态仅移出可视区，绝不卸载重置游戏进度），
 * 且每条抓拍草稿独立冻结创建时的画面 Blob，避免跨次抓拍串帧。
 */
export function LinkStudio({ project, cp, item, anns }: StudioProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  const shot = useRef<HTMLImageElement>(null);
  const [frameRev, setFrameRev] = useState(0);
  const overlay = useStore((s) => s.modal !== null || s.confirm !== null || s.credentialUrl !== null);
  const capture = useStore((s) => s.captures[captureKey(project.manifest.project_id, cp.id, item.id)]);
  const { setCapture, setTool, addDraft, toast } = useStore.getState();
  const { running, trigger } = useEntryAction();
  const entry = item.kind === "link" ? project.manifest.entries.find((e) => e.id === item.entry_id) : undefined;
  const entryRunning = entry ? running[entryKey(project.manifest.project_id, entry.id)] === true : false;
  const prevRunning = useRef(entryRunning);
  useEffect(() => {
    const started = !prevRunning.current && entryRunning;
    prevRunning.current = entryRunning;
    if (!started) return;
    const timer = window.setTimeout(() => setFrameRev((r) => r + 1), 350);
    return () => window.clearTimeout(timer);
  }, [entryRunning]);
  if (item.kind !== "link") return null;
  const key = captureKey(project.manifest.project_id, cp.id, item.id);
  const own = anns.filter((a) => a.itemId === item.id);
  const safeUrl = /^https?:\/\//i.test(item.url) ? item.url : null;
  const hideLiveFrame = Boolean(capture) || overlay;

  async function snap() {
    try {
      const snapped = await grabTab(frame.current);
      setCapture(key, snapped);
      setTool("rect");
      toast("已抓拍当前试玩画面并切换至框选标注模式");
    } catch (error) {
      toast(`抓拍未完成：${errorText(error)}`);
    }
  }

  const tools = capture ? (
    <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
      <Toolbar2D items={own} />
      <button type="button" className="btn btn-soft btn-sm" onClick={() => setCapture(key, null)}>
        <RotateCcw className="lu lu-sm" />
        <span>返回试玩</span>
      </button>
    </div>
  ) : (
    <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
      {entry?.kind === "command" && (
        <button type="button" className="btn btn-soft btn-sm" title={`运行命令：${entry.command}`} onClick={() => void trigger(project, entry)}>
          <Play className="lu lu-sm" />
          <span>{entryRunning ? "停止入口" : "启动入口"}</span>
        </button>
      )}
      <button type="button" className="btn btn-soft btn-sm" disabled={!safeUrl} title="重新加载内嵌预览" onClick={() => setFrameRev((r) => r + 1)}>
        <RotateCw className="lu lu-sm" />
      </button>
      <button type="button" className="btn btn-soft btn-sm" disabled={!safeUrl} onClick={() => safeUrl && window.open(safeUrl, "_blank", "noopener")}>
        <ExternalLink className="lu lu-sm" />
        <span>新窗口打开</span>
      </button>
      <button type="button" className="btn btn-primary btn-sm" onClick={() => void snap()}>
        <Camera className="lu lu-sm" />
        <span>截屏并标注</span>
      </button>
    </div>
  );

  return (
    <>
      <StudioHeader cp={cp} item={item} tools={tools} />
      <div style={{ position: "relative" }}>
        {safeUrl && (
          <div
            style={
              hideLiveFrame
                ? {
                    position: "fixed",
                    left: -10000,
                    top: -10000,
                    width: 1,
                    height: 1,
                    opacity: 0,
                    pointerEvents: "none",
                    overflow: "hidden",
                  }
                : { position: "absolute", inset: 0, zIndex: 1 }
            }
          >
            <iframe key={frameRev} ref={frame} className="stage-iframe" src={safeUrl} title={item.title} />
          </div>
        )}
        {capture ? (
          <Stage2D
            natural={{ w: capture.width, h: capture.height }}
            anns={own}
            media={<img ref={shot} className="stage-media" src={capture.url} alt="试玩实时抓拍" draggable={false} />}
            source={() => (shot.current ? { image: shot.current, width: capture.width, height: capture.height } : null)}
            hud={<StageHud>试玩实时抓拍 · 选择工具在画面上标注</StageHud>}
            onCommit={(shape) =>
              addDraft({
                projectId: project.manifest.project_id,
                cpId: cp.id,
                itemId: item.id,
                anchor: { kind: "spatial2d", shape },
                captureBlob: capture.blob,
              })
            }
          />
        ) : (
          <div className="studio-stage">
            {!safeUrl && <div className="stage-empty">该入口地址不是 http(s) 链接，无法内嵌预览</div>}
            <StageHud>内嵌交互预览 ({item.url}) · 发现问题可随时点右上「截屏并标注」</StageHud>
          </div>
        )}
      </div>
      <ComposeBar project={project} cp={cp} item={item} anns={anns} />
    </>
  );
}
