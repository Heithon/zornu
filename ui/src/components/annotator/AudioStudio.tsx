import { Pause, Plus, Volume2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import WaveSurfer from "wavesurfer.js";
import RegionsPlugin, { type Region } from "wavesurfer.js/dist/plugins/regions.esm.js";
import { projectFileUrl } from "../../api/client";
import { palette } from "../../lib/draw";
import { errorText } from "../../lib/format";
import { useStore } from "../../store";
import { StageHud } from "./Stage2D";
import { ComposeBar, StudioHeader, type StudioProps } from "./StudioParts";

/** 音频波形区间批注：拖拽框选起止秒数，区间循环试听。 */
export default function AudioStudio({ project, cp, item, anns }: StudioProps) {
  const box = useRef<HTMLDivElement>(null);
  const regions = useRef<ReturnType<typeof RegionsPlugin.create> | null>(null);
  const selection = useRef<Region | null>(null);
  const surfer = useRef<WaveSurfer | null>(null);
  const [slice, setSlice] = useState<[number, number] | null>(null);
  const [playing, setPlaying] = useState(false);
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const theme = useStore((s) => s.theme);
  const studioFullscreen = useStore((s) => s.studioFullscreen);
  const seek = useStore((s) => s.seek);
  const addDraft = useStore((s) => s.addDraft);
  const url = item.kind === "audio" ? projectFileUrl(project.manifest.project_id, item.path) : "";
  const own = anns.filter((a) => a.itemId === item.id);
  const ownRef = useRef(own);
  ownRef.current = own;
  const annSig = own.map((a) => `${a.key}:${a.seq}`).join("|");

  useEffect(() => {
    const container = box.current;
    if (!container || !url) return;
    const pal = palette();
    const plugin = RegionsPlugin.create();
    const ws = WaveSurfer.create({
      container,
      url,
      height: Math.max(80, container.clientHeight - 56),
      waveColor: pal.waveIdle.replace(/[\d.]+\)$/, "0.32)"),
      progressColor: "#A83E42",
      cursorColor: "#A83E42",
      barWidth: 2,
      barGap: 1.5,
      barRadius: 1.5,
      normalize: true,
      plugins: [plugin],
    });
    regions.current = plugin;
    surfer.current = ws;
    setReady(false);
    setFailed(null);
    plugin.enableDragSelection({ color: "rgba(168, 62, 66, 0.14)" });
    plugin.on("region-created", (region) => {
      if (region.id.startsWith("ann-")) return;
      if (selection.current && selection.current !== region) selection.current.remove();
      selection.current = region;
      setSlice([region.start, region.end]);
    });
    plugin.on("region-updated", (region) => {
      if (region === selection.current) setSlice([region.start, region.end]);
    });
    ws.on("ready", () => setReady(true));
    ws.on("error", (error) => setFailed(errorText(error)));
    ws.on("play", () => setPlaying(true));
    ws.on("pause", () => setPlaying(false));
    return () => {
      selection.current = null;
      regions.current = null;
      surfer.current = null;
      ws.destroy();
    };
  }, [url, theme, studioFullscreen]);

  useEffect(() => {
    const plugin = regions.current;
    if (!plugin || !ready) return;
    for (const region of plugin.getRegions()) if (region.id.startsWith("ann-")) region.remove();
    for (const a of ownRef.current) {
      if (a.anchor.kind !== "audio_range") continue;
      plugin.addRegion({
        id: `ann-${a.key}`,
        start: a.anchor.start_sec,
        end: a.anchor.end_sec,
        color: "rgba(38, 40, 48, 0.10)",
        drag: false,
        resize: false,
        content: `#${a.seq}`,
      });
    }
  }, [annSig, ready]);

  useEffect(() => {
    const plugin = regions.current;
    if (!plugin || !ready || !seek || seek.itemId !== item.id) return;
    selection.current?.remove();
    selection.current = plugin.addRegion({ start: seek.sec, end: seek.end ?? seek.sec + 0.5, color: "rgba(168, 62, 66, 0.14)" });
    setSlice([seek.sec, seek.end ?? seek.sec + 0.5]);
    surfer.current?.setTime(seek.sec);
  }, [seek, ready, item.id]);

  const tools = (
    <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
      <span className="mono" style={{ fontSize: 11, color: "var(--ink-2)" }}>
        {slice ? `选区 ${slice[0].toFixed(2)}s – ${slice[1].toFixed(2)}s` : "在波形上拖拽框选区间"}
      </span>
      <button
        type="button"
        className="btn btn-soft btn-sm"
        disabled={!ready}
        onClick={() => {
          if (playing) surfer.current?.pause();
          else if (selection.current) selection.current.play(true);
          else void surfer.current?.play();
        }}
      >
        {playing ? <Pause className="lu lu-sm" /> : <Volume2 className="lu lu-sm" />}
        <span>{playing ? "停止试听" : slice ? "试听区间" : "试听"}</span>
      </button>
      <button
        type="button"
        className="btn btn-primary btn-sm"
        disabled={!slice}
        onClick={() =>
          slice &&
          addDraft({
            projectId: project.manifest.project_id,
            cpId: cp.id,
            itemId: item.id,
            anchor: {
              kind: "audio_range",
              start_sec: Math.round(slice[0] * 1000) / 1000,
              end_sec: Math.round(slice[1] * 1000) / 1000,
            },
          })
        }
      >
        <Plus className="lu lu-sm" />
        <span>添加区间批注</span>
      </button>
    </div>
  );

  return (
    <>
      <StudioHeader cp={cp} item={item} tools={tools} />
      <div className="studio-stage crosshair" style={{ background: "var(--vp-bg)" }}>
        <div ref={box} className="wave-box" />
        <StageHud>
          {failed ? `音频解码失败：${failed}` : `在波形上水平拖拽框选需要调整的声音片段${item.kind === "audio" && item.duration_sec ? ` (${item.duration_sec}s)` : ""}`}
        </StageHud>
      </div>
      <ComposeBar project={project} cp={cp} item={item} anns={anns} />
    </>
  );
}
