import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { copyFile, mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { fileURLToPath } from "node:url";

test("the standalone binary serves the workbench and both published schemas", async () => {
  const name = process.platform === "win32" ? "zornu.exe" : "zornu";
  const directory = await mkdtemp(path.join(tmpdir(), "zornu-standalone-"));
  const binary = path.join(directory, name);
  const root = fileURLToPath(new URL("../", import.meta.url));
  const target = path.resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
  await copyFile(path.join(target, "release", name), binary);
  const home = path.join(directory, "home");
  await mkdir(home);
  await writeFile(path.join(home, "config.toml"), "check_updates = false\n");
  const child = spawn(binary, ["serve", "--port", "0"], {
    cwd: directory, windowsHide: true, stdio: ["ignore", "ignore", "pipe"], timeout: 20000,
    env: { ...process.env, ZORNU_HOME: home },
  });
  const closed = once(child, "close");
  const log = createInterface({ input: child.stderr });
  try {
    const { size } = await stat(binary);
    assert.ok(size < 15_000_000, `standalone binary is ${size} bytes`);
    const { value: ready } = await log[Symbol.asyncIterator]().next();
    assert.match(ready, /^ZORNU http:\/\/127\.0\.0\.1:\d+$/);
    const base = ready.slice("ZORNU ".length);
    const health = await fetch(base + "/api/health");
    assert.equal(health.status, 200);
    assert.equal((await health.json()).status, "ok");

    for (const filename of ["asset.schema.json", "zornu.schema.json"]) {
      const response = await fetch(base + "/schemas/" + filename);
      assert.equal(response.status, 200);
      assert.match(response.headers.get("content-type"), /application\/schema\+json/);
      const source = new URL("../schemas/" + filename, import.meta.url);
      assert.deepEqual(await response.json(), JSON.parse(await readFile(source, "utf8")));
    }
    const page = await fetch(base);
    assert.equal(page.status, 200);
    const html = await page.text();
    assert.match(html, /<div id="root"><\/div>/);
    for (const [attribute, suffix, mime] of [["src", "js", /javascript/], ["href", "css", /css/]]) {
      const asset = html.match(new RegExp(attribute + '="([^"]+\\.' + suffix + ')"'));
      assert.ok(asset, "missing embedded " + suffix);
      const response = await fetch(new URL(asset[1], base));
      assert.equal(response.status, 200);
      assert.match(response.headers.get("content-type"), mime);
    }
    assert.equal((await fetch(base + "/missing-file")).status, 404);
  } finally {
    log.close();
    child.kill();
    await closed;
    await rm(directory, { recursive: true, force: true });
  }
});
