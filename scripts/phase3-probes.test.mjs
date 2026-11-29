import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { buildOffOriginGlb, buildStereoWav, resolveProbeRunner, root } from "./phase3-fixtures.mjs";

function pngDimensions(buf) {
  assert.deepEqual(buf.subarray(0, 8), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]));
  assert.equal(buf.subarray(12, 16).toString("ascii"), "IHDR");
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

test("creator SKILL.md manifests and PEP 723 probes satisfy contracts without leaking secrets", { timeout: 90_000 }, async () => {
  const onboarderDoc = await readFile(path.join(root, "skills", "zornu-onboarder", "SKILL.md"), "utf8");
  const producerDoc = await readFile(path.join(root, "skills", "zornu-producer", "SKILL.md"), "utf8");
  assert.match(onboarderDoc, /^---\r?\nname:\s*zornu-onboarder\r?\n/);
  assert.match(producerDoc, /^---\r?\nname:\s*zornu-producer\r?\n/);
  for (const required of [
    "probe_3d_blender.py",
    "probe_media.py",
    "inspect_code_ast.py",
    "zornu_tags_list",
    "zornu_asset_register",
    "zornu_connector_call",
    "parent_uid",
    "modified",
  ]) {
    assert.ok(onboarderDoc.includes(required), `zornu-onboarder/SKILL.md missing ${required}`);
  }
  for (const required of [
    "zornu_project_index",
    "zornu_asset_search",
    "zornu_asset_inspect",
    "zornu_asset_checkout",
    "zornu_project_push",
    "zornu_project_pull_feedback",
    "raw_snapshot_path",
    "marked_snapshot_path",
    "surface3d",
    "mark_resolved",
  ]) {
    assert.ok(producerDoc.includes(required), `zornu-producer/SKILL.md missing ${required}`);
  }

  const runProbe = await resolveProbeRunner();
  const scratch = await mkdtemp(path.join(tmpdir(), "zornu-probes-"));
  try {
    // 1. Exact BLAKE3 check ('abc')
    const abcFile = path.join(scratch, "abc.txt");
    await writeFile(abcFile, "abc");
    const abcRes = JSON.parse((await runProbe("inspect_code_ast.py", [abcFile])).stdout);
    assert.equal(
      abcRes.files[0].blake3,
      "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
    );

    // 2. 3D probe on off-origin rigged & animated GLB
    const glbPath = path.join(scratch, "raw_robot.glb");
    const axisPng = path.join(scratch, "previews", "axis_sheet.png");
    const glbBytes = buildOffOriginGlb();
    await writeFile(glbPath, glbBytes);
    const beforeStat = await stat(glbPath);

    const { stdout: out3d } = await runProbe("probe_3d_blender.py", [
      glbPath,
      "--no-blender",
      "--preview",
      axisPng,
    ]);
    const spec3d = JSON.parse(out3d);
    assert.equal(spec3d.modality, "3d");
    assert.equal(spec3d.vertex_count, 8);
    assert.equal(spec3d.triangle_count, 12);
    assert.equal(spec3d.bone_count, 3);
    assert.equal(spec3d.animation_duration_sec, 1.25);
    assert.equal(spec3d.spatial_profile.ground_offset, -0.35);
    assert.deepEqual(spec3d.spatial_profile.host_slots, {
      root: "Root",
      head: "Head",
      hand_r: "Hand.R",
    });
    assert.deepEqual(pngDimensions(await readFile(axisPng)), { width: 960, height: 960 });
    assert.deepEqual(await readFile(glbPath), glbBytes);
    assert.equal((await stat(glbPath)).size, beforeStat.size);

    // 3. Media probe on stereo 48kHz WAV + waveform PNG
    const wavPath = path.join(scratch, "loop.wav");
    const wavePng = path.join(scratch, "previews", "waveform.png");
    await writeFile(wavPath, buildStereoWav(1.0, 48_000));
    const { stdout: outMedia } = await runProbe("probe_media.py", [wavPath, "--preview", wavePng]);
    const specMedia = JSON.parse(outMedia);
    assert.equal(specMedia.modality, "audio");
    assert.equal(specMedia.sample_rate, 48_000);
    assert.equal(specMedia.channels, 2);
    assert.ok(Math.abs(specMedia.duration_sec - 1.0) < 0.05);
    assert.equal(typeof specMedia.loudness.integrated_lufs, "number");
    assert.deepEqual(pngDimensions(await readFile(wavePng)), { width: 960, height: 320 });

    // 4. Code AST & secret stripping probe (zero plaintext leakage!)
    const syntheticKey = "sk-" + "Zy9Xw8Vu7Ts6Rq5Po4Nm3Lk2Jj1Hh0Gg";
    const pyRaw = path.join(scratch, "suno_raw.py");
    const pyStripped = path.join(scratch, "staged", "files", "suno_gen.py");
    const rawCode = [
      "# /// script",
      '# requires-python = ">=3.11"',
      '# dependencies = ["httpx==0.27.2"]',
      "# ///",
      "import json, sys",
      `SUNO_API_KEY = "${syntheticKey}"`,
      'CACHE_HINT = "C:/Users/creator/Desktop/local_only.wav"',
      "def render_music(bpm: int = 128, mood: str = 'rain'):",
      "    payload = json.load(sys.stdin)",
      "    return payload",
      "",
    ].join("\n");
    await writeFile(pyRaw, rawCode, "utf8");

    const { stdout: outCode, stderr: errCode } = await runProbe("inspect_code_ast.py", [
      pyRaw,
      "--strip-to",
      pyStripped,
    ]);
    assert.equal(outCode.includes(syntheticKey), false, "Secret leaked to probe stdout");
    assert.equal(errCode.includes(syntheticKey), false, "Secret leaked to probe stderr");
    const codeReport = JSON.parse(outCode);
    assert.equal(codeReport.clean_of_secrets, false);
    assert.equal(codeReport.clean_of_path_hazards, false);
    assert.equal(codeReport.secret_findings[0].line, 6);
    assert.equal(codeReport.secret_findings[0].suggested_env, "ZORNU_CRED_SUNO_API_KEY");
    assert.deepEqual(codeReport.suggested_auth, {
      provider: "suno",
      fields: ["suno_api_key"],
      env_map: { suno_api_key: "ZORNU_CRED_SUNO_API_KEY" },
    });
    assert.deepEqual(codeReport.modules[0].pep723.dependencies, ["httpx==0.27.2"]);
    assert.equal(codeReport.modules[0].reads_stdin_json, true);
    assert.equal(await readFile(pyRaw, "utf8"), rawCode, "Original file must remain untouched");

    const strippedContent = await readFile(pyStripped, "utf8");
    assert.equal(strippedContent.includes(syntheticKey), false);
    assert.ok(strippedContent.includes('os.environ["ZORNU_CRED_SUNO_API_KEY"]'));

    const rescan = JSON.parse((await runProbe("inspect_code_ast.py", [pyStripped])).stdout);
    assert.equal(rescan.clean_of_secrets, true);
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
});
