import { execFile } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

export const root = fileURLToPath(new URL("../", import.meta.url));
export const probesDir = path.join(root, "skills", "zornu-onboarder", "probes");
const exec = promisify(execFile);

export async function resolveProbeRunner() {
  try {
    await exec("uv", ["--version"], { windowsHide: true });
    return (scriptName, args) =>
      exec("uv", ["run", "--no-project", "--script", path.join(probesDir, scriptName), ...args], {
        cwd: root,
        windowsHide: true,
        timeout: 30_000,
      });
  } catch {
    const candidates =
      process.platform === "win32"
        ? [
            ["python", []],
            ["python3", []],
            ["py", ["-3"]],
          ]
        : [
            ["python3", []],
            ["python", []],
          ];
    for (const [bin, prefixArgs] of candidates) {
      try {
        await exec(bin, [...prefixArgs, "-c", "import sys; assert sys.version_info >= (3, 11)"], {
          windowsHide: true,
        });
        return (scriptName, args) =>
          exec(bin, [...prefixArgs, path.join(probesDir, scriptName), ...args], {
            cwd: root,
            windowsHide: true,
            timeout: 30_000,
          });
      } catch {
        // try next interpreter
      }
    }
    throw new Error("Neither uv nor Python >= 3.11 is available on PATH");
  }
}

export function buildOffOriginGlb() {
  const verts = [
    [-0.4, 0.35, -0.2], [0.6, 0.35, -0.2], [0.6, 2.15, -0.2], [-0.4, 2.15, -0.2],
    [-0.4, 0.35, 0.4], [0.6, 0.35, 0.4], [0.6, 2.15, 0.4], [-0.4, 2.15, 0.4],
  ];
  const indices = [
    0, 1, 2, 0, 2, 3,
    4, 6, 5, 4, 7, 6,
    0, 4, 5, 0, 5, 1,
    2, 6, 7, 2, 7, 3,
    0, 3, 7, 0, 7, 4,
    1, 5, 6, 1, 6, 2,
  ];
  const vBuf = Buffer.alloc(verts.length * 12);
  verts.forEach((v, i) => {
    vBuf.writeFloatLE(v[0], i * 12);
    vBuf.writeFloatLE(v[1], i * 12 + 4);
    vBuf.writeFloatLE(v[2], i * 12 + 8);
  });
  let iBuf = Buffer.alloc(indices.length * 2);
  indices.forEach((idx, i) => iBuf.writeUInt16LE(idx, i * 2));
  if (iBuf.length % 4 !== 0) {
    iBuf = Buffer.concat([iBuf, Buffer.alloc(4 - (iBuf.length % 4))]);
  }
  const tBuf = Buffer.alloc(12);
  [0.0, 0.6, 1.25].forEach((t, i) => tBuf.writeFloatLE(t, i * 4));
  const rBuf = Buffer.alloc(48);
  [0, 0, 0, 1, 0, 0.2, 0, 0.98, 0, 0, 0, 1].forEach((r, i) => rBuf.writeFloatLE(r, i * 4));
  let bin = Buffer.concat([vBuf, iBuf, tBuf, rBuf]);
  if (bin.length % 4 !== 0) {
    bin = Buffer.concat([bin, Buffer.alloc(4 - (bin.length % 4))]);
  }

  const gltf = {
    asset: { version: "2.0" },
    scene: 0,
    scenes: [{ nodes: [0, 1] }],
    nodes: [
      { name: "RobotMeshNode", mesh: 0, skin: 0 },
      { name: "Root", children: [2, 3] },
      { name: "Head" },
      { name: "Hand.R" },
    ],
    meshes: [
      {
        name: "ChassisBody",
        primitives: [{ attributes: { POSITION: 0 }, indices: 1 }],
      },
    ],
    skins: [{ joints: [1, 2, 3] }],
    animations: [{ name: "WalkCycle", samplers: [{ input: 2, output: 3 }], channels: [] }],
    materials: [{ name: "CyberArmor" }],
    buffers: [{ byteLength: bin.length }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: vBuf.length },
      { buffer: 0, byteOffset: vBuf.length, byteLength: indices.length * 2 },
      { buffer: 0, byteOffset: vBuf.length + iBuf.length, byteLength: tBuf.length },
      { buffer: 0, byteOffset: vBuf.length + iBuf.length + tBuf.length, byteLength: rBuf.length },
    ],
    accessors: [
      { bufferView: 0, componentType: 5126, count: verts.length, type: "VEC3" },
      { bufferView: 1, componentType: 5123, count: indices.length, type: "SCALAR" },
      { bufferView: 2, componentType: 5126, count: 3, type: "SCALAR", min: [0.0], max: [1.25] },
      { bufferView: 3, componentType: 5126, count: 3, type: "VEC4" },
    ],
  };

  let jsonChunk = Buffer.from(JSON.stringify(gltf), "utf8");
  if (jsonChunk.length % 4 !== 0) {
    jsonChunk = Buffer.concat([jsonChunk, Buffer.alloc(4 - (jsonChunk.length % 4), 0x20)]);
  }
  const totalLen = 12 + 8 + jsonChunk.length + 8 + bin.length;
  const header = Buffer.alloc(12);
  header.writeUInt32LE(0x46546c67, 0);
  header.writeUInt32LE(2, 4);
  header.writeUInt32LE(totalLen, 8);
  const jsonHdr = Buffer.alloc(8);
  jsonHdr.writeUInt32LE(jsonChunk.length, 0);
  jsonHdr.writeUInt32LE(0x4e4f534a, 4);
  const binHdr = Buffer.alloc(8);
  binHdr.writeUInt32LE(bin.length, 0);
  binHdr.writeUInt32LE(0x004e4942, 4);
  return Buffer.concat([header, jsonHdr, jsonChunk, binHdr, bin]);
}

export function buildStereoWav(durationSec = 1.0, sampleRate = 48_000) {
  const numFrames = Math.floor(durationSec * sampleRate);
  const channels = 2;
  const bytesPerSample = 2;
  const dataSize = numFrames * channels * bytesPerSample;
  const buf = Buffer.alloc(44 + dataSize);
  buf.write("RIFF", 0);
  buf.writeUInt32LE(36 + dataSize, 4);
  buf.write("WAVE", 8);
  buf.write("fmt ", 12);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20);
  buf.writeUInt16LE(channels, 22);
  buf.writeUInt32LE(sampleRate, 24);
  buf.writeUInt32LE(sampleRate * channels * bytesPerSample, 28);
  buf.writeUInt16LE(channels * bytesPerSample, 32);
  buf.writeUInt16LE(bytesPerSample * 8, 34);
  buf.write("data", 36);
  buf.writeUInt32LE(dataSize, 40);
  for (let i = 0; i < numFrames; i++) {
    const sample = Math.round(11_000 * Math.sin((2 * Math.PI * 220 * i) / sampleRate));
    const offset = 44 + i * 4;
    buf.writeInt16LE(sample, offset);
    buf.writeInt16LE(-sample, offset + 2);
  }
  return buf;
}
