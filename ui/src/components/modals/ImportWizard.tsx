import { useQueryClient } from "@tanstack/react-query";
import { Box, CircleCheck, Compass, RotateCcw, ShieldCheck, Upload, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../../api/client";
import { qk, useProviders, useTags } from "../../api/queries";
import { entriesFromDataTransfer, entriesFromFiles, type UploadEntry } from "../../lib/dropFiles";
import { errorText } from "../../lib/format";
import { CATEGORIES, FORM_META, FORMS, ROLE_META, ROLES, tagLabel } from "../../lib/meta";
import { useStore } from "../../store";
import type {
  AssetForm,
  AssetRole,
  Category,
  ControlledTag,
  OnboardProbeReport,
  PackageReceipt,
  SpatialProfile,
  TagFacet,
  TagMerge,
} from "../../types/generated";
import { Mascot } from "../brand";

const FACETS: readonly TagFacet[] = ["题材", "风格", "氛围", "特性"];
const FORWARD_Y: readonly string[] = ["+Z", "+X", "-Z", "-X"];
const FORWARD_Z: readonly string[] = ["-Y", "+X", "+Y", "-X"];

const fieldLabel = { fontSize: 11, color: "var(--ink-3)", marginBottom: 5 } as const;

type ConflictStrategy = "map" | "rename" | "overwrite";

interface SecretPair {
  field: string;
  env: string;
}

function collectSecretPairs(report: OnboardProbeReport | null): SecretPair[] {
  if (!report) return [];
  const pairs: SecretPair[] = [];
  for (const f of report.secret_findings) {
    if (!pairs.some((p) => p.field === f.field_name || p.env === f.suggested_env)) {
      pairs.push({ field: f.field_name, env: f.suggested_env });
    }
  }
  return pairs;
}

export function ImportWizard() {
  const droppedFiles = useStore((s) => s.droppedFiles);
  const { closeModal, consumeDroppedFiles, pickAsset, openAssets, setCredentialUrl, toast } = useStore.getState();
  const client = useQueryClient();
  const knownTags = useTags().data ?? [];
  const providers = useProviders().data ?? [];
  const fileInput = useRef<HTMLInputElement>(null);
  const activeSessionRef = useRef<string | null>(null);
  const committedRef = useRef(false);

  const [step, setStep] = useState<0 | 1 | 2>(0);
  const [report, setReport] = useState<OnboardProbeReport | null>(null);
  const [committedReceipt, setCommittedReceipt] = useState<PackageReceipt | null>(null);
  const [spatial, setSpatial] = useState<SpatialProfile | null>(null);
  const [yawQuarters, setYawQuarters] = useState(0);
  const [previewRev, setPreviewRev] = useState(0);

  const [provider, setProvider] = useState("");
  const [providerDisplay, setProviderDisplay] = useState("");
  const [conflictStrategy, setConflictStrategy] = useState<ConflictStrategy>("map");
  const [secretInputs, setSecretInputs] = useState<Record<string, string>>({});

  const [id, setId] = useState("");
  const [version, setVersion] = useState("1.0.0");
  const [name, setName] = useState("");
  const [role, setRole] = useState<AssetRole>("material");
  const [form, setForm] = useState<AssetForm>("solid");
  const [category, setCategory] = useState<Category>("角色与物体");
  const [summary, setSummary] = useState("");
  const [tags, setTags] = useState<ControlledTag[]>([]);
  const [merges, setMerges] = useState<TagMerge[]>([]);
  const [tagFacet, setTagFacet] = useState<TagFacet>("题材");
  const [tagDraft, setTagDraft] = useState("");

  const [folder, setFolder] = useState("");
  const [archive, setArchive] = useState("");
  const [busy, setBusy] = useState(false);
  const [bundleReport, setBundleReport] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const abortActiveSession = useCallback(() => {
    const sid = activeSessionRef.current;
    if (!sid) return;
    activeSessionRef.current = null;
    void api.onboardAbort(sid).catch(() => undefined);
  }, []);

  useEffect(() => {
    return () => {
      if (!committedRef.current) abortActiveSession();
    };
  }, [abortActiveSession]);

  const dismissWizard = useCallback(() => {
    if (!committedRef.current) abortActiveSession();
    if (committedReceipt) openAssets();
    closeModal();
  }, [abortActiveSession, closeModal, committedReceipt, openAssets]);

  const refreshLibrary = useCallback(() => {
    void client.invalidateQueries({ queryKey: ["stats"] });
    void client.invalidateQueries({ queryKey: ["search"] });
    void client.invalidateQueries({ queryKey: qk.tags });
    void client.invalidateQueries({ queryKey: qk.providers });
  }, [client]);

  const handleRawFiles = useCallback(
    async (entries: readonly UploadEntry[]) => {
      if (entries.length === 0) return;
      setBusy(true);
      setError(null);
      setBundleReport(null);
      try {
        const first = entries[0];
        if (entries.length === 1 && first && first.file.name.toLowerCase().endsWith(".zornu.zip")) {
          const r = await api.importArchiveUpload(first.file);
          refreshLibrary();
          pickAsset(r.bundle.root);
          setBundleReport([
            `已导入 ${r.bundle.packages.length} 个版本，主资产 ${r.bundle.root}`,
            ...(r.missing_assets.length ? [`缺少依赖资产：${r.missing_assets.join("、")}`] : []),
            ...(r.missing_runtimes.length ? [`未满足的运行时：${r.missing_runtimes.join("、")}`] : []),
            ...(r.missing_providers.length ? [`待配置凭据服务：${r.missing_providers.join("、")}`] : []),
          ]);
          return;
        }
        abortActiveSession();
        committedRef.current = false;
        setCommittedReceipt(null);
        const probed = await api.onboardProbe(entries);
        activeSessionRef.current = probed.session_id;
        setReport(probed);
        setSpatial(probed.spatial_profile ?? null);
        setYawQuarters(0);
        setPreviewRev((n) => n + 1);
        setId(probed.suggested_id);
        setVersion("1.0.0");
        setName(probed.suggested_name);
        setRole(probed.role);
        setForm(probed.form);
        setCategory(probed.category);
        setSummary(probed.summary);
        setTags(probed.tags);
        setMerges(probed.merged_tags);
        const defaultProvider = probed.suggested_auth?.provider ?? "";
        setProvider(defaultProvider);
        setProviderDisplay(defaultProvider ? `${defaultProvider} 服务密钥` : "");
        setConflictStrategy("map");
        setSecretInputs({});
        setStep(probed.kind === "3d" || probed.secret_findings.length > 0 ? 1 : 2);
      } catch (e) {
        setError(errorText(e));
      } finally {
        setBusy(false);
      }
    },
    [abortActiveSession, pickAsset, refreshLibrary],
  );

  useEffect(() => {
    if (droppedFiles.length === 0) return;
    const batch = [...droppedFiles];
    consumeDroppedFiles();
    void handleRawFiles(batch);
  }, [droppedFiles, consumeDroppedFiles, handleRawFiles]);

  function resetWizard() {
    abortActiveSession();
    committedRef.current = false;
    setCommittedReceipt(null);
    setStep(0);
    setReport(null);
    setError(null);
    setBundleReport(null);
  }

  async function rotate3d(nextUp: string, nextQuarters: number) {
    if (!report) return;
    const ring = nextUp.endsWith("Z") ? FORWARD_Z : FORWARD_Y;
    const nextForward = ring[nextQuarters % 4] ?? "+Z";
    setBusy(true);
    setError(null);
    try {
      const updated = await api.onboardReorient(report.session_id, {
        up_axis: nextUp,
        forward_axis: nextForward,
        yaw_quarters: nextQuarters % 4,
      });
      setSpatial(updated);
      setYawQuarters(nextQuarters % 4);
      setPreviewRev((n) => n + 1);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const cleanProvider = provider.trim().toLowerCase() || "external-api";
  const secretPairs = collectSecretPairs(report);
  const matchedProvider = providers.find(([def]) => def.provider === cleanProvider);
  const existingDef = matchedProvider?.[0];
  const existingStatus = matchedProvider?.[1];
  const isProviderSubset = existingDef
    ? secretPairs.every((p) => existingDef.fields.includes(p.field))
    : false;
  const canMapSingleField = Boolean(
    existingDef && !isProviderSubset && existingDef.fields.length === 1 && secretPairs.length === 1,
  );
  const hasProviderConflict = Boolean(existingDef && !isProviderSubset);
  const effectiveStrategy: ConflictStrategy =
    conflictStrategy === "map" && !canMapSingleField ? "rename" : conflictStrategy;

  const activeFields: string[] = (() => {
    if (!existingDef) return secretPairs.map((p) => p.field);
    if (isProviderSubset) return existingDef.fields;
    if (effectiveStrategy === "map") return existingDef.fields;
    if (effectiveStrategy === "overwrite") {
      const merged = [...existingDef.fields];
      for (const p of secretPairs) {
        if (!merged.includes(p.field)) merged.push(p.field);
      }
      return merged;
    }
    return secretPairs.map((p) => p.field);
  })();

  function confirmSecretsStep() {
    if (!report) return;
    setError(null);
    if (hasProviderConflict && effectiveStrategy === "rename") {
      setError(`凭据服务「${cleanProvider}」已存在且字段不一致，请将上方服务 ID 改为新名称（如 ${cleanProvider}-v2）或选择下方其他处理方式`);
      return;
    }
    setProvider(cleanProvider);
    setStep(2);
  }

  function addTagCandidate(rawText: string) {
    const trimmed = rawText.trim();
    if (!trimmed) return;
    const full = (trimmed.includes(":") ? trimmed : `${tagFacet}:${trimmed}`) as ControlledTag;
    const aliasTarget = report?.tag_aliases[full];
    const resolved = aliasTarget ?? full;
    if (aliasTarget && !merges.some((m) => m.alias === full)) {
      setMerges((prev) => [...prev, { alias: full, canonical: aliasTarget }]);
    }
    if (!tags.includes(resolved)) {
      setTags((prev) => [...prev, resolved]);
    }
    setTagDraft("");
  }

  async function commitOnboarding() {
    if (!report) return;
    setBusy(true);
    setError(null);
    try {
      let receipt = committedReceipt;
      if (!receipt) {
        const firstExistingField = existingDef?.fields[0];
        const firstPair = secretPairs[0];
        const envFieldMap =
          form === "connector" &&
          hasProviderConflict &&
          effectiveStrategy === "map" &&
          firstExistingField &&
          firstPair
            ? { [firstExistingField]: firstPair.env }
            : undefined;
        const overwriteProvider =
          form === "connector" && hasProviderConflict && effectiveStrategy === "overwrite";

        receipt = await api.onboardCommit(report.session_id, {
          id: id.trim(),
          version: version.trim(),
          name: name.trim(),
          role,
          form,
          modality: report.modality,
          category,
          tags,
          summary: summary.trim() || `${name.trim()} 自包含资产包`,
          ...(spatial ? { spatial_profile: spatial } : {}),
          ...(provider.trim() ? { provider: cleanProvider } : {}),
          ...(providerDisplay.trim() ? { provider_display_name: providerDisplay.trim() } : {}),
          ...(envFieldMap ? { env_field_map: envFieldMap } : {}),
          ...(overwriteProvider ? { overwrite_provider: true } : {}),
          strip_secrets: report.secret_findings.length > 0,
        });

        committedRef.current = true;
        activeSessionRef.current = null;
        setCommittedReceipt(receipt);
        refreshLibrary();
        pickAsset(receipt.uid);
      }

      const shouldSaveSecrets =
        form === "connector" &&
        secretPairs.length > 0 &&
        activeFields.length > 0 &&
        activeFields.every((f) => (secretInputs[f] ?? "").trim().length > 0);

      if (shouldSaveSecrets) {
        const payload: Record<string, string> = {};
        for (const f of activeFields) payload[f] = (secretInputs[f] ?? "").trim();
        const promptEvt = await api.promptCredential(cleanProvider);
        setCredentialUrl(null);
        await api.submitCredentialPrompt(promptEvt.url, payload);
        void client.invalidateQueries({ queryKey: qk.providers });
        toast(`已封装入库并将「${cleanProvider}」密钥写入本机系统密钥库`);
      } else {
        toast(`已封装入库「${name.trim()}」(${receipt.uid})`);
      }

      openAssets();
      closeModal();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function registerFolder() {
    setBusy(true);
    setError(null);
    try {
      const receipt = await api.register(folder.trim());
      refreshLibrary();
      pickAsset(receipt.uid);
      openAssets();
      closeModal();
      toast(`已入库「${receipt.uid}」`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  async function importArchivePath() {
    setBusy(true);
    setError(null);
    try {
      const r = await api.importArchive(archive.trim());
      refreshLibrary();
      pickAsset(r.bundle.root);
      setBundleReport([
        `已导入 ${r.bundle.packages.length} 个版本，主资产 ${r.bundle.root}`,
        ...(r.missing_assets.length ? [`缺少依赖资产：${r.missing_assets.join("、")}`] : []),
        ...(r.missing_runtimes.length ? [`未满足的运行时：${r.missing_runtimes.join("、")}`] : []),
        ...(r.missing_providers.length ? [`待配置凭据服务：${r.missing_providers.join("、")}`] : []),
      ]);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  if (step === 1 && report?.kind === "3d") {
    const up = spatial?.up_axis ?? "+Y";
    const fwd = spatial?.forward_axis ?? "+Z";
    const ground = spatial?.ground_offset ?? 0;
    return (
      <>
        <div className="dlg-top">
          <span className="dlg-title">
            <Box className="lu" />
            <span>{report.file_name}</span>
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <span className="pill neutral mono">
              {up} 向上 · {fwd} 正面 · 贴地 {ground >= 0 ? `+${ground}` : ground}m
            </span>
            <button type="button" className="icon-btn" onClick={dismissWizard}>
              <X className="lu" />
            </button>
          </div>
        </div>
        <div className="mono" style={{ fontSize: 11, color: "var(--ink-3)", marginBottom: 8 }}>
          提取规格：{report.triangle_count ?? 0} 三角面 · {report.vertex_count ?? 0} 顶点
          {report.bone_count ? ` · ${report.bone_count} 根骨骼` : ""}
          {report.companion_files.length > 0 ? ` · 配套文件：${report.companion_files.join(", ")}` : ""}
        </div>
        <div
          style={{
            borderRadius: 8,
            overflow: "hidden",
            background: "#14151a",
            boxShadow: "inset 0 0 0 1px var(--hairline)",
            aspectRatio: "1 / 1",
            maxHeight: "48vh",
            margin: "0 auto 14px",
            display: "grid",
            placeItems: "center",
          }}
        >
          {report.preview_url && (
            <img
              src={`${report.preview_url}?rev=${previewRev}`}
              alt="四视图轴向标尺预览"
              style={{ width: "100%", height: "100%", objectFit: "contain", display: "block" }}
            />
          )}
        </div>
        {error && (
          <div className="code-block mono" style={{ color: "var(--danger)", marginBottom: 10 }}>
            {error}
          </div>
        )}
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          <div style={{ display: "flex", gap: 6 }}>
            <button
              type="button"
              className="btn btn-soft btn-sm"
              disabled={busy}
              onClick={() => void rotate3d(up, yawQuarters + 1)}
            >
              <RotateCcw className="lu lu-sm" />
              <span>旋转 90°</span>
            </button>
            <button
              type="button"
              className="btn btn-soft btn-sm"
              disabled={busy}
              onClick={() => void rotate3d(up === "+Y" ? "+Z" : "+Y", yawQuarters)}
            >
              <Compass className="lu lu-sm" />
              <span>切换上轴 ({up === "+Y" ? "+Z" : "+Y"})</span>
            </button>
          </div>
          <div style={{ display: "flex", gap: 6 }}>
            <button type="button" className="btn btn-soft btn-sm" disabled={busy} onClick={resetWizard}>
              重选
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={busy}
              onClick={() => setStep(2)}
            >
              确认朝向
            </button>
          </div>
        </div>
      </>
    );
  }

  if (step === 1 && report && report.secret_findings.length > 0) {
    const firstLine = report.secret_findings[0]?.line ?? 1;
    const allFilled = activeFields.length > 0 && activeFields.every((f) => (secretInputs[f] ?? "").trim().length > 0);
    return (
      <>
        <div className="dlg-top">
          <span className="dlg-title">
            <ShieldCheck className="lu" />
            <span>检测到脚本内含 API 密钥</span>
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <span className="pill warn mono">Line {firstLine}</span>
            <button type="button" className="icon-btn" onClick={dismissWizard}>
              <X className="lu" />
            </button>
          </div>
        </div>
        <div style={{ fontSize: 11.5, color: "var(--ink-2)", marginBottom: 8, lineHeight: 1.5 }}>
          已直接在内存中完成脱敏剥离（未向磁盘写入明文副本），完成导入后才会登记服务或更新密钥：
        </div>
        <div className="code-block mono" style={{ marginBottom: 12, maxHeight: 130, overflowY: "auto" }}>
          {report.secret_findings
            .map((f) => `- ${f.file}:${f.line}  ${f.variable} = "${f.redacted_preview}"\n+ ${f.file}:${f.line}  ${f.variable} = ${f.replacement}`)
            .join("\n\n")}
        </div>
        <div style={{ display: "flex", flexDirection: "column", gap: 9, marginBottom: 14 }}>
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1.4fr", gap: 8 }}>
            <div>
              <div style={fieldLabel}>凭据服务 ID (provider)</div>
              <input
                className="text-field mono"
                value={provider}
                onChange={(e) => {
                  setProvider(e.target.value);
                  setError(null);
                }}
                placeholder="suno"
              />
            </div>
            <div>
              <div style={fieldLabel}>显示名称</div>
              <input
                className="text-field"
                value={existingDef && !hasProviderConflict ? existingDef.display_name : providerDisplay}
                disabled={Boolean(existingDef && !hasProviderConflict)}
                onChange={(e) => setProviderDisplay(e.target.value)}
                placeholder="Suno 配乐服务"
              />
            </div>
          </div>

          {existingDef && isProviderSubset && (
            <div className="code-block" style={{ fontSize: 11.5, color: "var(--ok)", lineHeight: 1.5 }}>
              已匹配现有凭据服务「{existingDef.display_name}」（状态：{existingStatus}），默认直接复用原字段与验证规则；下方留空则保持原有密钥不变。
            </div>
          )}

          {existingDef && hasProviderConflict && (
            <div className="code-block" style={{ fontSize: 11.5, lineHeight: 1.55 }}>
              <div style={{ color: "var(--warn)", fontWeight: 600, marginBottom: 6 }}>
                现有服务「{cleanProvider}」字段（{existingDef.fields.join(", ")}）与当前脚本字段（
                {secretPairs.map((p) => p.field).join(", ")}）不一致：
              </div>
              <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                {canMapSingleField && (
                  <button
                    type="button"
                    className={`pap-role-chip ${effectiveStrategy === "map" ? "on" : ""}`}
                    onClick={() => {
                      setConflictStrategy("map");
                      setError(null);
                    }}
                  >
                    复用现有字段 ({existingDef.fields[0]} → {secretPairs[0]?.env})
                  </button>
                )}
                <button
                  type="button"
                  className={`pap-role-chip ${effectiveStrategy === "rename" ? "on" : ""}`}
                  onClick={() => {
                    setConflictStrategy("rename");
                    setError(null);
                  }}
                >
                  改用新服务 ID
                </button>
                <button
                  type="button"
                  className={`pap-role-chip ${effectiveStrategy === "overwrite" ? "on" : ""}`}
                  onClick={() => {
                    setConflictStrategy("overwrite");
                    setError(null);
                  }}
                >
                  合并覆盖原服务配置
                </button>
              </div>
            </div>
          )}

          {(!hasProviderConflict || effectiveStrategy !== "rename") &&
            activeFields.map((fld) => (
              <div key={fld}>
                <div style={fieldLabel}>
                  输入 <span className="mono">{fld}</span> 保存至系统密钥库（留空则仅脱敏入库、不改现有密钥）
                </div>
                <input
                  className="text-field mono"
                  type="password"
                  autoComplete="off"
                  placeholder={`可选：完成导入时写入 ${cleanProvider} 密钥…`}
                  value={secretInputs[fld] ?? ""}
                  onChange={(e) => setSecretInputs((prev) => ({ ...prev, [fld]: e.target.value }))}
                />
              </div>
            ))}
        </div>
        {error && (
          <div className="code-block mono" style={{ color: "var(--danger)", marginBottom: 10 }}>
            {error}
          </div>
        )}
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
          <button type="button" className="btn btn-soft btn-sm" disabled={busy} onClick={resetWizard}>
            重选
          </button>
          <button type="button" className="btn btn-primary btn-sm" disabled={busy} onClick={confirmSecretsStep}>
            {allFilled ? "暂存密钥并继续" : "剥离密钥并继续"}
          </button>
        </div>
      </>
    );
  }

  if (step === 2 && report) {
    const facetTags = knownTags.filter((t) => t.startsWith(`${tagFacet}:`) && !tags.includes(t));
    const isCommitted = committedReceipt !== null;
    return (
      <>
        <div className="dlg-top">
          <span className="dlg-title">
            <CircleCheck className="lu" />
            <span>{isCommitted ? "资产已入库 · 重试凭据保存" : "确认资产信息"}</span>
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            <span className="pill neutral">
              {ROLE_META[role].label} · {FORM_META[form].label}
            </span>
            <button type="button" className="icon-btn" onClick={dismissWizard}>
              <X className="lu" />
            </button>
          </div>
        </div>

        {committedReceipt && (
          <div className="code-block" style={{ fontSize: 11.5, color: "var(--ok)", marginBottom: 10, lineHeight: 1.5 }}>
            资产「{committedReceipt.uid}」已成功入库；下方可直接重试将「{cleanProvider}」凭据写入系统密钥库，或关闭后稍后在左侧栏「API 密钥」配置。
          </div>
        )}

        {report.companion_files.length > 0 && !isCommitted && (
          <div className="mono" style={{ fontSize: 11, color: "var(--ink-3)", marginBottom: 8 }}>
            主文件：{report.file_name} · 附带 {report.companion_files.length} 个关联文件：{report.companion_files.join(", ")}
          </div>
        )}

        {isCommitted ? (
          <div style={{ display: "flex", flexDirection: "column", gap: 9, marginBottom: 14 }}>
            {activeFields.map((fld) => (
              <div key={fld}>
                <div style={fieldLabel}>
                  凭据服务 <span className="mono">{cleanProvider}</span> · 字段 <span className="mono">{fld}</span>
                </div>
                <input
                  className="text-field mono"
                  type="password"
                  autoComplete="off"
                  placeholder={`重新输入 ${fld} 以写入系统密钥库…`}
                  value={secretInputs[fld] ?? ""}
                  onChange={(e) => setSecretInputs((prev) => ({ ...prev, [fld]: e.target.value }))}
                />
              </div>
            ))}
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 10, marginBottom: 14 }}>
            <div style={{ display: "grid", gridTemplateColumns: "1.4fr 1fr 0.7fr", gap: 8 }}>
              <div>
                <div style={fieldLabel}>资产名称</div>
                <input className="text-field" value={name} onChange={(e) => setName(e.target.value)} />
              </div>
              <div>
                <div style={fieldLabel}>资产标识 (ID)</div>
                <input className="text-field mono" value={id} onChange={(e) => setId(e.target.value)} />
              </div>
              <div>
                <div style={fieldLabel}>版本</div>
                <input className="text-field mono" value={version} onChange={(e) => setVersion(e.target.value)} />
              </div>
            </div>

            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr 1fr", gap: 8 }}>
              <div>
                <div style={fieldLabel}>功能角色</div>
                <select
                  className="text-field"
                  value={role}
                  onChange={(e) => setRole(e.target.value as AssetRole)}
                >
                  {ROLES.map((r) => (
                    <option key={r} value={r}>
                      {ROLE_META[r].label} ({r})
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <div style={fieldLabel}>包形态</div>
                <select
                  className="text-field"
                  value={form}
                  onChange={(e) => setForm(e.target.value as AssetForm)}
                >
                  {FORMS.filter((f) => f !== "connector" || report.kind === "code").map((f) => (
                    <option key={f} value={f}>
                      {FORM_META[f].label} ({f})
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <div style={fieldLabel}>所属分类</div>
                <select
                  className="text-field"
                  value={category}
                  onChange={(e) => setCategory(e.target.value as Category)}
                >
                  {CATEGORIES.map((c) => (
                    <option key={c} value={c}>
                      {c}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <div>
              <div style={fieldLabel}>一句话摘要</div>
              <input className="text-field" value={summary} onChange={(e) => setSummary(e.target.value)} />
            </div>

            <div>
              <div style={fieldLabel}>四维受控标签（自动映射同义词）</div>
              <div style={{ display: "flex", gap: 5, flexWrap: "wrap", marginBottom: 7 }}>
                {tags.map((t) => (
                  <button
                    key={t}
                    type="button"
                    className="pill neutral"
                    title="点击移除标签"
                    onClick={() => setTags((prev) => prev.filter((x) => x !== t))}
                  >
                    <span># {t}</span>
                    <X className="lu lu-sm" />
                  </button>
                ))}
                {merges.map((m) => (
                  <span key={m.alias} className="pill info" title="已按受控词表归并同义词">
                    <s>{tagLabel(m.alias)}</s> → {tagLabel(m.canonical)}
                  </span>
                ))}
              </div>
              <div style={{ display: "flex", gap: 5, marginBottom: 6 }}>
                {FACETS.map((f) => (
                  <button
                    key={f}
                    type="button"
                    className={`pap-role-chip ${tagFacet === f ? "on" : ""}`}
                    onClick={() => setTagFacet(f)}
                  >
                    {f}
                  </button>
                ))}
                <input
                  className="text-field"
                  style={{ height: 24, fontSize: 11.5, flex: 1 }}
                  placeholder={`输入${tagFacet}标签回车添加（如：日常跑车）…`}
                  value={tagDraft}
                  onChange={(e) => setTagDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      addTagCandidate(tagDraft);
                    }
                  }}
                />
              </div>
              <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                {facetTags.slice(0, 8).map((t) => (
                  <button key={t} type="button" className="micro-tag" style={{ cursor: "pointer" }} onClick={() => addTagCandidate(t)}>
                    + {tagLabel(t)}
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}

        {error && (
          <div className="code-block mono" style={{ color: "var(--danger)", marginBottom: 10 }}>
            {error}
          </div>
        )}
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 6 }}>
          {isCommitted ? (
            <span />
          ) : (
            <button
              type="button"
              className="btn btn-soft btn-sm"
              disabled={busy}
              onClick={() => (report.kind === "3d" || report.secret_findings.length > 0 ? setStep(1) : resetWizard())}
            >
              上一步
            </button>
          )}
          <div style={{ display: "flex", gap: 6 }}>
            <button type="button" className="btn btn-soft btn-sm" disabled={busy} onClick={dismissWizard}>
              {isCommitted ? "稍后配置并关闭" : "取消"}
            </button>
            <button
              type="button"
              className="btn btn-primary btn-sm"
              disabled={
                busy ||
                (isCommitted
                  ? activeFields.some((f) => (secretInputs[f] ?? "").trim().length === 0)
                  : !id.trim() || !name.trim() || !version.trim())
              }
              onClick={() => void commitOnboarding()}
            >
              {busy ? "处理中…" : isCommitted ? "重试保存密钥" : "完成导入"}
            </button>
          </div>
        </div>
      </>
    );
  }

  return (
    <>
      <div className="dlg-top">
        <div className="dlg-title">
          <Upload className="lu" />
          <span>导入资产</span>
        </div>
        <button type="button" className="icon-btn" onClick={dismissWizard}>
          <X className="lu" />
        </button>
      </div>
      <input
        ref={fileInput}
        type="file"
        multiple
        hidden
        accept=".glb,.gltf,.bin,.mtl,.obj,.fbx,.blend,.mp4,.mov,.webm,.mkv,.wav,.mp3,.flac,.ogg,.png,.jpg,.jpeg,.webp,.py,.js,.mjs,.cjs,.ts,.tsx,.md,.txt,.zip"
        onChange={(e) => {
          const picked = e.currentTarget.files ? entriesFromFiles(Array.from(e.currentTarget.files)) : [];
          e.currentTarget.value = "";
          if (picked.length > 0) void handleRawFiles(picked);
        }}
      />
      <div
        className="drop-area"
        onClick={() => !busy && fileInput.current?.click()}
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          void entriesFromDataTransfer(e.dataTransfer).then((dropped) => {
            if (dropped.length > 0) void handleRawFiles(dropped);
          });
        }}
      >
        <div style={{ display: "flex", justifyContent: "center", marginBottom: 8 }}>
          <Mascot size={72} />
        </div>
        <div style={{ fontSize: 13, fontWeight: 580 }}>
          {busy ? "正在运行探针提取资产规格…" : "拖入文件或整个模型目录（保留 textures/ 等子目录）自动封装"}
        </div>
        <div className="mono" style={{ fontSize: 11, color: "var(--ink-3)", marginTop: 3 }}>
          .glb .gltf+textures/ .obj+.mtl .fbx .blend · .wav .mp4 .webm .png · .py .js .ts · .md · .zornu.zip
        </div>
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 10, margin: "12px 0 4px" }}>
        <div>
          <div style={fieldLabel}>已打包资产目录（本机绝对路径，校验结构、BLAKE3 与密钥后入库）</div>
          <div style={{ display: "flex", gap: 6 }}>
            <input
              className="text-field mono"
              placeholder="D:/staging/biped-courier-rig"
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && folder.trim() && void registerFolder()}
            />
            <button
              type="button"
              className="btn btn-primary btn-sm"
              style={{ height: 34 }}
              disabled={busy || !folder.trim()}
              onClick={() => void registerFolder()}
            >
              登记入库
            </button>
          </div>
        </div>
        <div>
          <div style={fieldLabel}>分享包路径（.zornu.zip，含传递依赖）</div>
          <div style={{ display: "flex", gap: 6 }}>
            <input
              className="text-field mono"
              placeholder="D:/Downloads/rain-chase-workflow@1.0.0.zornu.zip"
              value={archive}
              onChange={(e) => setArchive(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && archive.trim() && void importArchivePath()}
            />
            <button
              type="button"
              className="btn btn-soft btn-sm"
              style={{ height: 34 }}
              disabled={busy || !archive.trim()}
              onClick={() => void importArchivePath()}
            >
              导入
            </button>
          </div>
        </div>
      </div>
      {error && (
        <div className="code-block mono" style={{ color: "var(--danger)", marginTop: 8 }}>
          {error}
        </div>
      )}
      {bundleReport && (
        <div className="code-block mono" style={{ marginTop: 8 }}>
          {bundleReport.join("\n")}
        </div>
      )}
    </>
  );
}
