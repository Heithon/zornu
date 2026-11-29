import { useEffect } from "react";
import { useEventBus } from "../api/events";
import { AssetGrid } from "../components/assets/AssetGrid";
import { ProjectPickerPopover } from "../components/assets/AssetInspector";
import { FilterBar, FilterPopover } from "../components/assets/FilterBar";
import { ProjectBoard, ProjectRightRail } from "../components/board/ProjectBoard";
import { BrandDefs } from "../components/brand";
import { Toasts } from "../components/common";
import { Modals } from "../components/modals/Modals";
import { Sidebar } from "../components/shell/Sidebar";
import { StageHeader } from "../components/shell/StageHeader";
import { entriesFromDataTransfer } from "../lib/dropFiles";
import { useStore } from "../store";
import { CredentialPrompt } from "./CredentialPrompt";

/** 100vw × 100vh 全宽三栏工作台：左导航轨 + 自适应主舞台 + 常驻上下文栏。 */
export function Workbench() {
  const view = useStore((s) => s.view);
  const theme = useStore((s) => s.theme);
  useEventBus();

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    const click = () => {
      const s = useStore.getState();
      if (s.filterPop) s.setFilterPop(null);
      if (s.picker) s.setPicker(null);
    };
    const key = (e: KeyboardEvent) => {
      const s = useStore.getState();
      const typing = document.activeElement instanceof HTMLInputElement || document.activeElement instanceof HTMLTextAreaElement;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (s.modal === "spotlight") s.closeModal();
        else s.openModal("spotlight");
        return;
      }
      if (e.key === "Escape") {
        s.setFilterPop(null);
        s.setPicker(null);
        if (s.modal) {
          s.closeModal();
        } else if (s.studioFullscreen) {
          s.setStudioFullscreen(false);
        }
      }
      if (e.key === "/" && !typing) {
        e.preventDefault();
        s.openAssets();
        requestAnimationFrame(() => document.getElementById("searchInput")?.focus());
      }
    };
    const drag = (e: DragEvent) => e.preventDefault();
    const drop = (e: DragEvent) => {
      e.preventDefault();
      if (!(e.target instanceof Element) || !e.target.closest(".drop-area")) {
        void entriesFromDataTransfer(e.dataTransfer).then((files) => {
          useStore.getState().openImportWithFiles(files);
        });
      }
    };
    window.addEventListener("click", click);
    window.addEventListener("keydown", key);
    window.addEventListener("dragover", drag);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("click", click);
      window.removeEventListener("keydown", key);
      window.removeEventListener("dragover", drag);
      window.removeEventListener("drop", drop);
    };
  }, []);

  return (
    <>
      <BrandDefs />
      <div className={`workbench ${view === "assets" ? "no-inspector" : ""}`} id="workbench">
        <Sidebar />
        <main className="center-stage">
          <StageHeader />
          <div className="stage-scroll">
            <section className={`view-pane ${view === "assets" ? "on" : ""}`} id="pane-assets">
              <FilterBar />
              <AssetGrid />
            </section>
            <section className={`view-pane ${view === "project" ? "on" : ""}`} id="pane-project">
              {view === "project" && <ProjectBoard />}
            </section>
          </div>
        </main>
        {view === "project" && (
          <aside className="inspector" id="inspector">
            <ProjectRightRail />
          </aside>
        )}
      </div>
      <Modals />
      <ProjectPickerPopover />
      <FilterPopover />
      <Toasts />
      <CredentialPrompt />
    </>
  );
}
