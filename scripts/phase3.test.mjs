import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { access, copyFile, mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { buildOffOriginGlb, buildStereoWav, resolveProbeRunner, root } from "./phase3-fixtures.mjs";

const binary = path.resolve(
  root,
  process.env.CARGO_TARGET_DIR ?? "target",
  "release",
  process.platform === "win32" ? "zornu.exe" : "zornu",
);
const protocolVersion = "2025-11-25";
const initParams = {
  protocolVersion,
  capabilities: {},
  clientInfo: { name: "phase3-e2e", version: "1.0.0" },
};
const initializedNote = { jsonrpc: "2.0", method: "notifications/initialized" };
const rpc = (id, method, params) => ({ jsonrpc: "2.0", id, method, params });

async function exists(target) {
  try {
    await access(target);
    return true;
  } catch {
    return false;
  }
}

function unpack(reply) {
  assert.equal(reply.error, undefined, JSON.stringify(reply.error));
  assert.notEqual(reply.result.isError, true, JSON.stringify(reply.result.content));
  return reply.result.structuredContent.result;
}

function startStdio(options) {
  const child = spawn(binary, ["mcp"], {
    ...options,
    stdio: ["pipe", "pipe", "pipe"],
    timeout: 45_000,
  });
  const closed = once(child, "close");
  child.stderr.resume();
  const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  let seq = 0;
  const send = msg => child.stdin.write(JSON.stringify(msg) + "\n");
  async function request(method, params) {
    const expected = ++seq;
    send(rpc(expected, method, params));
    const { value } = await lines.next();
    assert.ok(value, "stdio MCP exited unexpectedly");
    const parsed = JSON.parse(value);
    assert.equal(parsed.id, expected);
    return parsed;
  }
  return {
    request,
    send,
    call: async (name, args) => unpack(await request("tools/call", { name, arguments: args })),
    callRaw: async (name, args) => request("tools/call", { name, arguments: args }),
    close: async () => {
      child.stdin.end();
      await closed;
    },
  };
}

async function startServer(options) {
  const child = spawn(binary, ["serve", "--port", "0"], {
    ...options,
    stdio: ["ignore", "ignore", "pipe"],
    timeout: 45_000,
  });
  const closed = once(child, "close");
  const log = createInterface({ input: child.stderr });
  try {
    const { value } = await log[Symbol.asyncIterator]().next();
    assert.match(value, /^ZORNU http:\/\/127\.0\.0\.1:\d+$/);
    return {
      base: value.slice(6),
      close: async () => {
        child.kill();
        await closed;
        log.close();
      },
    };
  } catch (err) {
    child.kill();
    await closed;
    throw err;
  }
}

async function waitForEvent(stream, eventName, predicate = () => true) {
  const reader = stream.pipeThrough(new TextDecoderStream()).getReader();
  let buf = "";
  try {
    while (true) {
      const { value, done } = await reader.read();
      assert.equal(done, false, `SSE stream ended before ${eventName}`);
      buf += value;
      let cut;
      while ((cut = buf.indexOf("\n\n")) !== -1) {
        const block = buf.slice(0, cut);
        buf = buf.slice(cut + 2);
        if (block.split("\n").some(line => line.trim() === `event: ${eventName}`)) {
          const payload = JSON.parse(
            block
              .split("\n")
              .find(line => line.startsWith("data:"))
              .slice(5),
          );
          if (predicate(payload)) {
            return payload;
          }
        }
      }
    }
  } finally {
    await reader.cancel();
  }
}

test(
  "Phase 3 end-to-end: zornu-onboarder (R2, R9) and zornu-producer dual-project workflow (R6, R8, R10)",
  { timeout: 60_000 },
  async () => {
    const defaultHome = path.join(homedir(), ".zornu");
    const defaultExistedBefore = await exists(defaultHome);
    const defaultMtimeBefore = defaultExistedBefore ? (await stat(defaultHome)).mtimeMs : 0;

    const runProbe = await resolveProbeRunner();
    const sandbox = await mkdtemp(path.join(tmpdir(), "zornu-phase3-"));
    const home = path.join(sandbox, "zornu_home");
    const homeVerify = path.join(sandbox, "zornu_home_verify");
    const rawInputs = path.join(sandbox, "raw_inputs");
    const staging = path.join(sandbox, "staging");
    const filmDir = path.join(sandbox, "rain-robot-film");
    const gameDir = path.join(sandbox, "neon-dodge-web");
    const options = {
      cwd: sandbox,
      env: { ...process.env, ZORNU_HOME: home },
      windowsHide: true,
    };
    const cleanup = [];

    try {
      await Promise.all([
        mkdir(home, { recursive: true }),
        mkdir(homeVerify, { recursive: true }),
        mkdir(rawInputs, { recursive: true }),
        mkdir(staging, { recursive: true }),
        mkdir(filmDir, { recursive: true }),
        mkdir(gameDir, { recursive: true }),
      ]);
      await writeFile(path.join(home, "config.toml"), "check_updates = false\n");
      await writeFile(path.join(homeVerify, "config.toml"), "check_updates = false\n");

      const stdio = startStdio(options);
      cleanup.push(stdio.close);
      await stdio.request("initialize", initParams);
      stdio.send(initializedNote);

      const server = await startServer(options);
      cleanup.push(server.close);

      // =========================================================================
      // PART 1 (P3-1 / R2): Standardize non-standard 3D GLB, secret script,
      // controller, skill, and multi-asset workflow template via zornu-onboarder
      // =========================================================================

      // 1A. Query controlled tags to avoid synonym bloat
      const tagTable = await stdio.call("zornu_tags_list", {});
      const knownTags = new Set(tagTable);
      assert.ok(knownTags.has("题材:工业机械"));
      assert.ok(knownTags.has("题材:交通载具"));
      assert.ok(knownTags.has("风格:赛博朋克"));
      assert.ok(knownTags.has("特性:已绑骨骼"));

      // 1B. Onboard off-origin rigged .glb via probe_3d_blender.py
      const rawRobotGlb = path.join(rawInputs, "courier_unaligned.glb");
      await writeFile(rawRobotGlb, buildOffOriginGlb());
      const robotStage = path.join(staging, "biped-courier-rig");
      await mkdir(path.join(robotStage, "files"), { recursive: true });
      await mkdir(path.join(robotStage, "previews"), { recursive: true });
      await copyFile(rawRobotGlb, path.join(robotStage, "files", "robot.glb"));

      const robotProbe = JSON.parse(
        (
          await runProbe("probe_3d_blender.py", [
            path.join(robotStage, "files", "robot.glb"),
            "--no-blender",
            "--preview",
            path.join(robotStage, "previews", "axis_sheet.png"),
          ])
        ).stdout,
      );
      assert.equal(robotProbe.spatial_profile.ground_offset, -0.35);
      await writeFile(
        path.join(robotStage, "AGENT_GUIDE.md"),
        "# 雨夜双足机器人\n\n落地需沿 +Y 轴补偿 `ground_offset = -0.35m`；主骨骼槽位为 `Root` / `Head` / `Hand.R`。\n",
      );
      await writeFile(
        path.join(robotStage, "asset.json"),
        JSON.stringify(
          {
            id: "biped-courier-rig",
            version: "1.0.0",
            name: "雨夜双足机器人",
            role: "material",
            form: "solid",
            modality: "3d",
            category: "角色与物体",
            tags: ["题材:工业机械", "风格:赛博朋克", "特性:已绑骨骼"],
            summary: "带 3 骨骼与 1.25 秒步行动画的双足机器人模型",
            spatial_profile: robotProbe.spatial_profile,
            files: [{ path: "files/robot.glb", blake3: robotProbe.blake3 }],
          },
          null,
          2,
        ),
      );
      const robotReceipt = await stdio.call("zornu_asset_register", { folder_path: robotStage });
      assert.equal(robotReceipt.uid, "biped-courier-rig@1.0.0");

      // 1C. Onboard script with hardcoded API key: verify store rejects unstripped,
      // then strip via inspect_code_ast.py and register as connector + cred_define
      const fakeSecret = "sk-" + "9mPq8nLk7jHg6fDs5aZx4cVb3nMm2Qw1Er";
      const rawScript = path.join(rawInputs, "suno_dirty.py");
      await writeFile(
        rawScript,
        [
          "# /// script",
          '# requires-python = ">=3.11"',
          '# dependencies = []',
          "# ///",
          "import json, pathlib, sys",
          `SUNO_API_KEY = "${fakeSecret}"`,
          "cfg = json.load(sys.stdin)",
          'pathlib.Path(os.environ["ZORNU_OUTPUT_PATH"]).write_bytes(b"SYNTH_TRACK")',
          "",
        ].join("\n"),
      );

      // Verify unstripped package is blocked by ZORNU store scanner
      const dirtyStage = path.join(staging, "dirty-pkg");
      await mkdir(path.join(dirtyStage, "files"), { recursive: true });
      await mkdir(path.join(dirtyStage, "previews"), { recursive: true });
      await copyFile(rawScript, path.join(dirtyStage, "files", "suno_dirty.py"));
      const dirtyScan = JSON.parse((await runProbe("inspect_code_ast.py", [rawScript])).stdout);
      assert.equal(dirtyScan.clean_of_secrets, false);
      await writeFile(path.join(dirtyStage, "AGENT_GUIDE.md"), "Dirty test.");
      await writeFile(
        path.join(dirtyStage, "asset.json"),
        JSON.stringify({
          id: "suno-synth",
          version: "1.0.0",
          name: "Suno Synth",
          role: "generator",
          form: "connector",
          modality: "code",
          category: "声音与文字",
          tags: ["氛围:雨夜"],
          summary: "Dirty connector",
          files: [{ path: "files/suno_dirty.py", blake3: dirtyScan.files[0].blake3 }],
        }),
      );
      const rejected = await stdio.callRaw("zornu_asset_register", { folder_path: dirtyStage });
      assert.equal(rejected.result.isError, true, "Unstripped secret must be blocked at registration");

      // Now strip via inspect_code_ast.py --strip-to and register cleanly
      const cleanStage = path.join(staging, "suno-synth");
      await mkdir(path.join(cleanStage, "previews"), { recursive: true });
      const strippedFile = path.join(cleanStage, "files", "suno_gen.py");
      const { stdout: stripStdout } = await runProbe("inspect_code_ast.py", [
        rawScript,
        "--strip-to",
        strippedFile,
        "--provider",
        "suno",
      ]);
      assert.equal(stripStdout.includes(fakeSecret), false);
      const stripReport = JSON.parse(stripStdout);
      assert.deepEqual(stripReport.suggested_auth, {
        provider: "suno",
        fields: ["suno_api_key"],
        env_map: { suno_api_key: "ZORNU_CRED_SUNO_API_KEY" },
      });

      const credReceipt = await stdio.call("zornu_connector_call", {
        action: "cred_define",
        definition: {
          provider: "suno",
          display_name: "Suno 配乐服务",
          fields: ["suno_api_key"],
        },
      });
      assert.equal(credReceipt.status, "unconfigured");

      await writeFile(
        path.join(cleanStage, "AGENT_GUIDE.md"),
        "# Suno 电子配乐连接器\n\n通过 `zornu_connector_call` 隔离注入 `ZORNU_CRED_SUNO_API_KEY` 生成配乐。\n",
      );
      await writeFile(
        path.join(cleanStage, "asset.json"),
        JSON.stringify(
          {
            id: "suno-synth",
            version: "1.0.0",
            name: "Suno 雨夜电子配乐连接器",
            role: "generator",
            form: "connector",
            modality: "code",
            category: "声音与文字",
            tags: ["风格:赛博朋克", "氛围:雨夜"],
            summary: "隔离注入系统密钥生成电子合成器配乐轨",
            auth: stripReport.suggested_auth,
            params: {
              bpm: { type: "int", default: 128, min: 60, max: 200, unit: "bpm" },
            },
            execution: {
              driver: "uv_script",
              entry: "files/suno_gen.py",
              timeout_sec: 60,
            },
            files: [
              {
                path: "files/suno_gen.py",
                blake3: stripReport.stripped_files[0].blake3,
              },
            ],
          },
          null,
          2,
        ),
      );
      assert.equal(
        (await stdio.call("zornu_asset_register", { folder_path: cleanStage })).uid,
        "suno-synth@1.0.0",
      );

      // 1D. Register vehicle controller (1.0.0), lighting skill, and workflow template (with dependencies.lock)
      const ctrlStage = path.join(staging, "vehicle-drift-ctrl");
      await mkdir(path.join(ctrlStage, "files"), { recursive: true });
      await mkdir(path.join(ctrlStage, "previews"), { recursive: true });
      const ctrlFile = path.join(ctrlStage, "files", "drift_controller.js");
      await writeFile(
        ctrlFile,
        "export function computeSlipAngle(speed, steer) {\n  return speed * steer * 0.42;\n}\n",
      );
      const ctrlScan = JSON.parse((await runProbe("inspect_code_ast.py", [ctrlFile])).stdout);
      await writeFile(
        path.join(ctrlStage, "AGENT_GUIDE.md"),
        "# 漂移车辆控制器\n\n导出 `computeSlipAngle(speed, steer)` 供短片与 Web 游戏共用。\n",
      );
      await writeFile(
        path.join(ctrlStage, "asset.json"),
        JSON.stringify({
          id: "vehicle-drift-ctrl",
          version: "1.0.0",
          name: "漂移车辆侧滑控制器",
          role: "controller",
          form: "kit",
          modality: "code",
          category: "动作与表演",
          tags: ["题材:交通载具", "特性:模块化"],
          summary: "湿滑柏油路面车辆入弯侧滑角控制器",
          files: [{ path: "files/drift_controller.js", blake3: ctrlScan.files[0].blake3 }],
        }),
      );
      assert.equal(
        (await stdio.call("zornu_asset_register", { folder_path: ctrlStage })).uid,
        "vehicle-drift-ctrl@1.0.0",
      );

      const skillStage = path.join(staging, "cyber-rain-lighting");
      await mkdir(path.join(skillStage, "previews"), { recursive: true });
      await writeFile(
        path.join(skillStage, "AGENT_GUIDE.md"),
        "# 雨夜赛博灯光规范\n\n暗部底色明度保持在 8%–14% 之间保留路面水膜高光，霓虹主光避免裁切过曝。\n",
      );
      await writeFile(
        path.join(skillStage, "asset.json"),
        JSON.stringify({
          id: "cyber-rain-lighting",
          version: "1.0.0",
          name: "雨夜湿滑路面布光技能",
          role: "skill",
          form: "blueprint",
          modality: "doc",
          category: "镜头与视觉",
          tags: ["风格:赛博朋克", "氛围:雨夜"],
          summary: "控制霓虹高光过曝与柏油积水暗部反光的布光规范",
          files: [],
        }),
      );
      assert.equal(
        (await stdio.call("zornu_asset_register", { folder_path: skillStage })).uid,
        "cyber-rain-lighting@1.0.0",
      );

      const tmplStage = path.join(staging, "rain-chase-workflow");
      await mkdir(path.join(tmplStage, "previews"), { recursive: true });
      await writeFile(
        path.join(tmplStage, "AGENT_GUIDE.md"),
        [
          "# 雨夜追逐三镜工作流方案",
          "",
          "1. 角色模型检出到 `assets/robot`，车辆控制器检出到 `scripts/vehicle`，灯光技能检出到 `skills/lighting`。",
          "2. 阶段节点同时提交关键帧截图、配乐波形与场景 `.glb`。",
          "",
        ].join("\n"),
      );
      await writeFile(
        path.join(tmplStage, "dependencies.lock"),
        JSON.stringify({
          assets: ["biped-courier-rig@1.0.0", "vehicle-drift-ctrl@1.0.0"],
          runtimes: [],
        }),
      );
      await writeFile(
        path.join(tmplStage, "asset.json"),
        JSON.stringify({
          id: "rain-chase-workflow",
          version: "1.0.0",
          name: "雨夜机器人与漂移三镜工作流",
          role: "template",
          form: "blueprint",
          modality: "doc",
          category: "制作与工具",
          tags: ["风格:赛博朋克", "氛围:雨夜", "特性:模块化"],
          summary: "串联双足机器人、漂移车辆与雨夜灯光的标准三镜短片模板",
          files: [],
        }),
      );
      assert.equal(
        (await stdio.call("zornu_asset_register", { folder_path: tmplStage })).uid,
        "rain-chase-workflow@1.0.0",
      );

      // Verify .zornu.zip transitive archive export & clean-room import into second ZORNU_HOME
      const archiveResp = await fetch(
        `${server.base}/api/assets/${encodeURIComponent("rain-chase-workflow@1.0.0")}/archive`,
      );
      assert.equal(archiveResp.status, 200);
      const zipPath = path.join(sandbox, "rain-chase-workflow.zornu.zip");
      await writeFile(zipPath, Buffer.from(await archiveResp.arrayBuffer()));
      const verifyServer = await startServer({
        cwd: sandbox,
        env: { ...process.env, ZORNU_HOME: homeVerify },
        windowsHide: true,
      });
      cleanup.push(verifyServer.close);
      const importResp = await fetch(`${verifyServer.base}/api/assets/import`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ archive_path: zipPath }),
      });
      assert.equal(importResp.status, 200);
      const importReport = await importResp.json();
      assert.equal(importReport.bundle.root, "rain-chase-workflow@1.0.0");
      assert.equal(importReport.bundle.packages.length, 3);
      assert.deepEqual(importReport.missing_assets, []);
      await cleanup.pop()();

      // =========================================================================
      // PART 2 (P3-2 / R6, R8): Video project progressive context, checkout,
      // proactive stage push, and multimodal coordinate feedback rework
      // =========================================================================

      // 2A. Initialize video project & simulate user pre-selecting pending asset in workbench
      const filmInit = await stdio.call("zornu_project_index", {
        project_dir: filmDir,
        name: "雨夜机器人与漂移短片",
        project_type: "video",
      });
      const filmId = filmInit.manifest.project_id;

      const stageResp = await fetch(`${server.base}/api/projects/${filmId}/assets`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ uid: "biped-courier-rig@1.0.0", note: "主角机器人" }),
      });
      assert.equal(stageResp.status, 204);

      const filmIndexed = await stdio.call("zornu_project_index", { project_dir: filmDir });
      assert.equal(filmIndexed.manifest.assets[0].state, "pending");
      assert.equal(filmIndexed.manifest.assets[0].uid, "biped-courier-rig@1.0.0");

      // 2B. Progressive context loading: L0 search -> L1 inspect -> L2 AGENT_GUIDE.md
      const l0Templates = await stdio.call("zornu_asset_search", {
        query: "雨夜",
        role: "template",
      });
      assert.equal(l0Templates[0].id, "rain-chase-workflow");
      const l1Robot = await stdio.call("zornu_asset_inspect", {
        uid: "biped-courier-rig@1.0.0",
        level: "L1",
      });
      assert.equal(l1Robot.spatial_profile.ground_offset, -0.35);
      const l2Guide = await stdio.call("zornu_asset_inspect", {
        uid: "rain-chase-workflow@1.0.0",
        level: "L2",
      });
      assert.ok(l2Guide.includes("assets/robot"));

      // 2C. Checkout template, skill, pending robot (upgrades pending -> copied), and controller
      for (const [asset_uid, dest_rel_path] of [
        ["rain-chase-workflow@1.0.0", "docs/workflow"],
        ["cyber-rain-lighting@1.0.0", "skills/lighting"],
        ["biped-courier-rig@1.0.0", "assets/robot"],
        ["vehicle-drift-ctrl@1.0.0", "scripts/vehicle"],
      ]) {
        const ck = await stdio.call("zornu_asset_checkout", {
          project_dir: filmDir,
          asset_uid,
          dest_rel_path,
        });
        assert.equal(ck.copied_to, dest_rel_path);
      }

      const afterCheckout = await stdio.call("zornu_project_index", { project_dir: filmDir });
      assert.ok(afterCheckout.manifest.assets.every(item => item.state === "copied"));
      assert.ok(afterCheckout.asset_statuses.every(st => st.drift_status === "clean"));

      // 2D. Export multimodal deliverables (audio + waveform PNG via probe_media.py + 3D GLB) & push cp #1
      await mkdir(path.join(filmDir, "renders", "cp01"), { recursive: true });
      await mkdir(path.join(filmDir, "audio"), { recursive: true });
      await mkdir(path.join(filmDir, "exports"), { recursive: true });
      const bgmWav = path.join(filmDir, "audio", "bgm_shot02.wav");
      const kfPng = path.join(filmDir, "renders", "cp01", "kf_drift_splash.png");
      const playblastMp4 = path.join(filmDir, "renders", "cp01", "shot02_playblast.mp4");
      const stageGlb = path.join(filmDir, "exports", "shot02_stage.glb");
      await writeFile(bgmWav, buildStereoWav(1.5, 48_000));
      await writeFile(playblastMp4, "MOCK_MP4_STREAM");
      await copyFile(rawRobotGlb, stageGlb);
      const mediaInfo = JSON.parse(
        (await runProbe("probe_media.py", [bgmWav, "--preview", kfPng])).stdout,
      );

      const sseStream1 = await fetch(`${server.base}/api/events`, {
        signal: AbortSignal.timeout(12_000),
      });
      const cp1 = await stdio.call("zornu_project_push", {
        project_dir: filmDir,
        title: "第 2 镜 · 漂移入弯与灯光初稿",
        summary: "提交直出视频、关键帧截图、48kHz 配乐小样与街口站位 GLB",
        items: [
          {
            kind: "video",
            id: "shot02-playblast",
            title: "第 2 镜直出预览",
            path: "renders/cp01/shot02_playblast.mp4",
            fps: 24.0,
            duration_sec: 8.0,
          },
          {
            kind: "image",
            id: "kf-drift",
            title: "关键帧 02 · 侧滑水花",
            path: "renders/cp01/kf_drift_splash.png",
            width: 960,
            height: 320,
          },
          {
            kind: "audio",
            id: "bgm-mix",
            title: "电子合成配乐小样",
            path: "audio/bgm_shot02.wav",
            duration_sec: mediaInfo.duration_sec,
          },
          {
            kind: "3d",
            id: "stage-glb",
            title: "街口站位白模",
            path: "exports/shot02_stage.glb",
          },
        ],
      });
      const pushedEvt1 = await waitForEvent(
        sseStream1.body,
        "checkpoint_pushed",
        ev => ev.project_id === filmId && ev.checkpoint_id === cp1.id,
      );
      assert.equal(pushedEvt1.checkpoint_id, cp1.id);

      // 2E. Creator submits 4 multimodal annotations (image eyedropper, video frame arrow, audio_range, surface3d)
      const kfBytes = await readFile(kfPng);
      const postFeedback = async (itemId, anchor, note, withSnapshots) => {
        const form = new FormData();
        form.set("item_id", itemId);
        form.set("anchor_json", JSON.stringify(anchor));
        form.set("note", note);
        if (withSnapshots) {
          form.set("raw.png", new Blob([kfBytes], { type: "image/png" }), "raw.png");
          form.set("marked.png", new Blob([kfBytes], { type: "image/png" }), "marked.png");
        }
        const resp = await fetch(
          `${server.base}/api/projects/${filmId}/checkpoints/${cp1.id}/feedback`,
          { method: "POST", body: form },
        );
        assert.ok(resp.ok, await resp.text());
      };

      await postFeedback(
        "kf-drift",
        {
          kind: "spatial2d",
          shape: { tool: "eyedropper", x: 0.72, y: 0.18, hex: "#07080B", luminance_pct: 3 },
        },
        "暗部 #07080B 死黑，提亮保留湿润反光",
        true,
      );
      await postFeedback(
        "shot02-playblast",
        {
          kind: "spatial2d",
          video_frame: { frame: 192, time_sec: 8.0 },
          shape: { tool: "arrow", x1: 0.62, y1: 0.74, x2: 0.71, y2: 0.81 },
        },
        "第 192 帧右前轮穿入路肩，收紧侧滑角上限",
        true,
      );
      await postFeedback(
        "bgm-mix",
        { kind: "audio_range", start_sec: 0.4, end_sec: 1.1 },
        "轮胎侧滑期间把合成器主旋律压低 4 dB",
        false,
      );
      await postFeedback(
        "stage-glb",
        {
          kind: "surface3d",
          mesh_name: "ChassisBody",
          local_xyz: [0.1, 0.8, 0.2],
          world_xyz: [0.1, 0.45, 0.2],
          normal: [0.0, 1.0, 0.0],
          camera_orbit: [35.0, 62.0],
        },
        "装甲胸口接缝左移 5cm 避免遮挡镜头高光",
        false,
      );

      // 2F. Agent pulls open feedback (mark_resolved: false), inspects dual PNGs & anchors, reworks controller
      const openFb = await stdio.call("zornu_project_pull_feedback", {
        project_dir: filmDir,
        checkpoint_id: cp1.id,
        mark_resolved: false,
      });
      assert.equal(openFb.feedback.length, 4);
      assert.ok(openFb.feedback.every(n => n.status === "open"));
      assert.deepEqual(
        openFb.feedback.map(n => n.seq_num),
        [1, 2, 3, 4],
      );
      assert.ok(await exists(openFb.feedback[0].raw_snapshot_path));
      assert.ok(await exists(openFb.feedback[0].marked_snapshot_path));
      assert.equal(openFb.feedback[1].anchor.video_frame.frame, 192);
      assert.equal(openFb.feedback[3].anchor.mesh_name, "ChassisBody");

      // Modify checked-out controller in film project to clamp kerb collision & tune slip angle
      const filmCtrlJs = path.join(
        filmDir,
        "scripts",
        "vehicle",
        "files",
        "drift_controller.js",
      );
      await writeFile(
        filmCtrlJs,
        [
          "export function computeSlipAngle(speed, steer, kerbMargin = 0.12) {",
          "  const raw = speed * steer * 0.38;",
          "  return Math.max(-0.65 + kerbMargin, Math.min(0.65 - kerbMargin, raw));",
          "}",
          "",
        ].join("\n"),
      );

      const afterRework = await stdio.call("zornu_project_index", { project_dir: filmDir });
      const ctrlStatus = afterRework.asset_statuses.find(
        st => st.uid === "vehicle-drift-ctrl@1.0.0",
      );
      assert.equal(ctrlStatus.drift_status, "modified");

      // Push cp #2 and resolve cp #1 feedback
      const cp2 = await stdio.call("zornu_project_push", {
        project_dir: filmDir,
        title: "第 2 镜 · 按 #1–#3 批注完成灯光与侧滑防穿模修正",
        summary: "已提亮路面暗部至 11% 明度、在 0.4–1.1s 压低主旋律 4 dB 并收紧右前轮路肩边界。",
        items: [
          {
            kind: "image",
            id: "kf-drift",
            title: "关键帧 02（修订）",
            path: "renders/cp01/kf_drift_splash.png",
            width: 960,
            height: 320,
          },
        ],
      });
      assert.notEqual(cp2.id, cp1.id);

      const resolvedFb = await stdio.call("zornu_project_pull_feedback", {
        project_dir: filmDir,
        checkpoint_id: cp1.id,
        mark_resolved: true,
      });
      assert.ok(resolvedFb.feedback.every(n => n.status === "resolved"));

      // =========================================================================
      // PART 3 (P3-1 / R9, R10): Package modified controller back as 1.1.0,
      // then reuse robot + 1.1.0 controller in second Web 3D game project
      // =========================================================================

      const ctrlV11Stage = path.join(staging, "vehicle-drift-ctrl-1.1.0");
      await mkdir(path.join(ctrlV11Stage, "files"), { recursive: true });
      await mkdir(path.join(ctrlV11Stage, "previews"), { recursive: true });
      await copyFile(filmCtrlJs, path.join(ctrlV11Stage, "files", "drift_controller.js"));
      const v11Scan = JSON.parse(
        (await runProbe("inspect_code_ast.py", [path.join(ctrlV11Stage, "files")])).stdout,
      );
      assert.equal(v11Scan.clean_of_secrets, true);
      await writeFile(
        path.join(ctrlV11Stage, "AGENT_GUIDE.md"),
        "# 漂移车辆控制器 1.1.0\n\n新增 `kerbMargin` 路肩防穿模夹紧，经短片第 2 镜实战验证沉淀回库。\n",
      );
      await writeFile(
        path.join(ctrlV11Stage, "asset.json"),
        JSON.stringify({
          id: "vehicle-drift-ctrl",
          version: "1.1.0",
          name: "漂移车辆侧滑控制器",
          role: "controller",
          form: "kit",
          modality: "code",
          category: "动作与表演",
          tags: ["题材:交通载具", "特性:模块化"],
          summary: "新增路肩防穿模保护的车辆入弯侧滑角控制器",
          parent_uid: "vehicle-drift-ctrl@1.0.0",
          files: [{ path: "files/drift_controller.js", blake3: v11Scan.files[0].blake3 }],
        }),
      );
      assert.equal(
        (await stdio.call("zornu_asset_register", { folder_path: ctrlV11Stage })).uid,
        "vehicle-drift-ctrl@1.1.0",
      );

      // Initialize second project (Web game) simultaneously & reuse assets
      const sentinelPath = path.join(gameDir, "NEVER_AUTO_RUN.txt");
      const gameInit = await stdio.call("zornu_project_index", {
        project_dir: gameDir,
        name: "雨夜街头躲避 Demo",
        project_type: "game",
      });
      const gameId = gameInit.manifest.project_id;

      await stdio.call("zornu_asset_checkout", {
        project_dir: gameDir,
        asset_uid: "biped-courier-rig@1.0.0",
        dest_rel_path: "public/models/robot",
      });
      await stdio.call("zornu_asset_checkout", {
        project_dir: gameDir,
        asset_uid: "vehicle-drift-ctrl@1.1.0",
        dest_rel_path: "src/physics/vehicle",
      });
      assert.ok(
        (
          await readFile(
            path.join(gameDir, "src", "physics", "vehicle", "files", "drift_controller.js"),
            "utf8",
          )
        ).includes("kerbMargin"),
      );

      await mkdir(path.join(gameDir, "captures"), { recursive: true });
      await copyFile(kfPng, path.join(gameDir, "captures", "hud_capture.png"));

      const sseStream2 = await fetch(`${server.base}/api/events`, {
        signal: AbortSignal.timeout(12_000),
      });
      const gameCp1 = await stdio.call("zornu_project_push", {
        project_dir: gameDir,
        title: "可玩原型 v0.1 · 双足闪避与 1.1.0 侧滑车辆接入",
        summary: "复用短片机器人与回流 1.1.0 车辆控制器，挂载本地试玩入口",
        entries: [
          {
            kind: "command",
            id: "dev-server",
            label: "启动 Web 试玩服",
            command: `node -e "require('node:fs').writeFileSync(${JSON.stringify(sentinelPath)}, 'ran')"`,
            url: "http://127.0.0.1:5173",
          },
        ],
        items: [
          {
            kind: "link",
            id: "playable-demo",
            title: "街头躲避试玩入口",
            url: "http://127.0.0.1:5173",
            entry_id: "dev-server",
          },
          {
            kind: "image",
            id: "hud-shot",
            title: "试玩实机画面抓拍",
            path: "captures/hud_capture.png",
            width: 960,
            height: 320,
          },
        ],
      });
      await waitForEvent(
        sseStream2.body,
        "checkpoint_pushed",
        ev => ev.project_id === gameId && ev.checkpoint_id === gameCp1.id,
      );

      // Verify both projects are online simultaneously and command entry was NEVER auto-executed (R4, R9)
      const allProjects = await (await fetch(`${server.base}/api/projects`)).json();
      assert.equal(allProjects.length, 2);
      assert.equal(await exists(sentinelPath), false, "entries command must NEVER auto-run");

      // Submit HUD rect capture annotation on game project & resolve via MCP
      const gameForm = new FormData();
      gameForm.set("item_id", "hud-shot");
      gameForm.set(
        "anchor_json",
        JSON.stringify({
          kind: "spatial2d",
          shape: { tool: "rect", x: 0.04, y: 0.05, w: 0.22, h: 0.14 },
        }),
      );
      gameForm.set("note", "左上角计分板遮挡入弯视线，向右收窄 20%");
      gameForm.set("raw.png", new Blob([kfBytes], { type: "image/png" }), "raw.png");
      gameForm.set("marked.png", new Blob([kfBytes], { type: "image/png" }), "marked.png");
      const gameFbResp = await fetch(
        `${server.base}/api/projects/${gameId}/checkpoints/${gameCp1.id}/feedback`,
        { method: "POST", body: gameForm },
      );
      assert.ok(gameFbResp.ok, await gameFbResp.text());

      const gamePulled = await stdio.call("zornu_project_pull_feedback", {
        project_dir: gameDir,
        checkpoint_id: gameCp1.id,
        mark_resolved: true,
      });
      assert.equal(gamePulled.feedback.length, 1);
      assert.equal(gamePulled.feedback[0].anchor.shape.tool, "rect");
      assert.equal(gamePulled.feedback[0].status, "resolved");

      // Verify default ~/.zornu was never created or modified
      assert.equal(await exists(defaultHome), defaultExistedBefore, "~/.zornu isolation breached");
      if (defaultExistedBefore) {
        assert.equal((await stat(defaultHome)).mtimeMs, defaultMtimeBefore);
      }
    } finally {
      for (const fn of cleanup.reverse()) {
        try {
          await fn();
        } catch {
          // ignore cleanup errors
        }
      }
      await rm(sandbox, { recursive: true, force: true });
    }
  },
);
