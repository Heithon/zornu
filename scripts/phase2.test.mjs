import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const root = fileURLToPath(new URL("../", import.meta.url));
const binary = path.resolve(root, process.env.CARGO_TARGET_DIR ?? "target", "release",
  process.platform === "win32" ? "zornu.exe" : "zornu");
const exec = promisify(execFile);
const version = "2025-11-25";
const init = { protocolVersion: version, capabilities: {}, clientInfo: { name: "integration", version: "1" } };
const notify = { jsonrpc: "2.0", method: "notifications/initialized" };
const packet = (id, method, params) => ({ jsonrpc: "2.0", id, method, params });
const uid = "storyboard@1.0.0";
const tools = ["zornu_asset_search", "zornu_asset_inspect", "zornu_tags_list",
  "zornu_asset_register", "zornu_asset_checkout", "zornu_project_index", "zornu_project_push",
  "zornu_project_pull_feedback", "zornu_connector_call"].sort();

function unpack(reply) {
  assert.equal(reply.error, undefined, JSON.stringify(reply.error));
  assert.notEqual(reply.result.isError, true, JSON.stringify(reply.result.content));
  return reply.result.structuredContent.result;
}

async function fixture(directory) {
  const pkg = path.join(directory, "package");
  await mkdir(path.join(pkg, "files"), { recursive: true });
  await mkdir(path.join(pkg, "previews"));
  await writeFile(path.join(pkg, "files", "shot.txt"), "abc");
  await writeFile(path.join(pkg, "AGENT_GUIDE.md"), "Compose three shots.");
  await writeFile(path.join(pkg, "asset.json"), JSON.stringify({
    id: "storyboard", version: "1.0.0", name: "Storyboard", role: "template", form: "blueprint",
    modality: "doc", category: "制作与工具", tags: [], summary: "三镜头工作流",
    studio: { shots: 3 },
    files: [{ path: "files/shot.txt", blake3: "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85" }],
  }));
  return pkg;
}

function startStdio(options) {
  const child = spawn(binary, ["mcp"], { ...options, stdio: ["pipe", "pipe", "pipe"], timeout: 40_000 });
  const closed = once(child, "close");
  child.stderr.resume();
  const replies = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
  let id = 0;
  const send = message => child.stdin.write(JSON.stringify(message) + "\n");
  async function request(method, params) {
    const expected = ++id;
    send(packet(expected, method, params));
    const { value } = await replies.next();
    assert.ok(value, "stdio MCP exited before responding");
    const reply = JSON.parse(value);
    assert.equal(reply.id, expected);
    return reply;
  }
  return {
    request, send,
    call: async (name, args) => unpack(await request("tools/call", { name, arguments: args })),
    close: async () => { child.stdin.end(); await closed; },
  };
}

async function startServer(options) {
  const child = spawn(binary, ["serve", "--port", "0"], { ...options, stdio: ["ignore", "ignore", "pipe"], timeout: 40_000 });
  const closed = once(child, "close");
  const log = createInterface({ input: child.stderr });
  try {
    const { value } = await log[Symbol.asyncIterator]().next();
    assert.match(value, /^ZORNU http:\/\/127\.0\.0\.1:\d+$/);
    return { base: value.slice(6), close: async () => { child.kill(); await closed; log.close(); } };
  } catch (error) {
    child.kill();
    await closed;
    throw error;
  }
}

async function httpClient(base) {
  const endpoint = base + "/mcp";
  const headers = { "content-type": "application/json", accept: "application/json, text/event-stream" };
  const post = body => fetch(endpoint, { method: "POST", headers, body: JSON.stringify(body) });
  const response = await post(packet(1, "initialize", init));
  assert.equal(response.status, 200);
  assert.equal((await response.json()).result.protocolVersion, version);
  headers["mcp-session-id"] = response.headers.get("mcp-session-id");
  headers["mcp-protocol-version"] = version;
  assert.equal((await post(notify)).status, 202);
  let id = 1;
  return {
    request: async (method, params) => (await post(packet(++id, method, params))).json(),
    close: async () => assert.equal((await fetch(endpoint, { method: "DELETE", headers })).status, 204),
  };
}

async function waitForEvent(stream, name) {
  const reader = stream.pipeThrough(new TextDecoderStream()).getReader();
  let pending = "";
  try {
    while (true) {
      const { value, done } = await reader.read();
      assert.equal(done, false, "event stream ended");
      pending += value;
      let end;
      while ((end = pending.indexOf("\n\n")) !== -1) {
        const record = pending.slice(0, end);
        pending = pending.slice(end + 2);
        if (record.split("\n").some(line => line.trim() === "event: " + name)) {
          return JSON.parse(record.split("\n").find(line => line.startsWith("data:")).slice(5));
        }
      }
    }
  } finally {
    await reader.cancel();
  }
}

test("standalone CLI and both MCP transports share project files, feedback and live events", { timeout: 45_000 }, async () => {
  const directory = await mkdtemp(path.join(tmpdir(), "zornu-mcp-"));
  const home = path.join(directory, "home");
  const project = path.join(directory, "film");
  const options = { cwd: directory, env: { ...process.env, ZORNU_HOME: home }, windowsHide: true };
  const cleanup = [];
  try {
    await mkdir(home);
    await mkdir(project);
    await writeFile(path.join(home, "config.toml"), "check_updates = false\n");
    const pkg = await fixture(directory);
    const stdio = startStdio(options);
    cleanup.push(stdio.close);
    assert.equal((await stdio.request("initialize", init)).result.protocolVersion, version);
    stdio.send(notify);
    const definitions = (await stdio.request("tools/list", {})).result.tools;
    assert.deepEqual(definitions.map(t => t.name).sort(), tools);
    assert.ok(definitions.every(t => t.inputSchema.type === "object"));
    const extra = await stdio.request("tools/call", { name: "zornu_connector_call",
      arguments: { action: "cred_prompt", provider: "local", unexpected: "value" } });
    assert.equal(extra.error.code, -32602);
    assert.equal((await stdio.call("zornu_asset_register", { folder_path: pkg })).uid, uid);
    assert.equal((await stdio.call("zornu_asset_search", { role: "template", query: "Storyboard" }))[0].id, "storyboard");
    assert.deepEqual((await stdio.call("zornu_asset_inspect", { uid })).studio, { shots: 3 });
    assert.equal((await stdio.call("zornu_asset_inspect", { uid, level: "L2" })), "Compose three shots.");
    assert.ok((await stdio.call("zornu_tags_list", {})).length > 0);
    const { stdout } = await exec(binary, ["project", project, "--project-type", "video", "--name", "Film"], options);
    const id = JSON.parse(stdout).manifest.project_id;
    const connector = path.join(directory, "connector");
    await mkdir(path.join(connector, "files"), { recursive: true });
    await mkdir(path.join(connector, "previews"));
    await writeFile(path.join(connector, "AGENT_GUIDE.md"), "Generate a local fixture.");
    await writeFile(path.join(connector, "files", "entry.cjs"),
      "require('node:fs').writeFileSync(process.env.ZORNU_OUTPUT_PATH, 'demo');\n");
    await writeFile(path.join(connector, "asset.json"), JSON.stringify({
      id: "local-render", version: "1.0.0", name: "Local render", role: "generator",
      form: "connector", modality: "code", category: "制作与工具", tags: [], summary: "Local fixture",
      execution: { driver: "node_script", entry: "files/entry.cjs" },
      files: [{ path: "files/entry.cjs", blake3: "31e888e2e61ced6ad18d9054848d83bca5386be52865a6025aa41f66cce93de8" }],
    }));
    await stdio.call("zornu_asset_register", { folder_path: connector });
    const receipt = await stdio.call("zornu_connector_call", {
      action: "call", project_dir: project, asset_uid: "local-render@1.0.0", output: "renders/output.txt",
    });
    assert.equal(receipt.output, "renders/output.txt");
    assert.equal(await readFile(path.join(project, receipt.output), "utf8"), "demo");
    const first = await stdio.call("zornu_project_push", {
      project_dir: project, title: "Plan", summary: "offline checkpoint", items: [],
    });
    assert.ok(first.id);
    assert.equal((await stdio.call("zornu_asset_checkout", {
      project_dir: project, asset_uid: uid, dest_rel_path: "assets/storyboard",
    })).copied_to, "assets/storyboard");
    const file = "assets/storyboard/files/shot.txt";
    assert.equal(await readFile(path.join(project, file), "utf8"), "abc");

    const server = await startServer(options);
    cleanup.push(server.close);
    const http = await httpClient(server.base);
    cleanup.push(http.close);
    assert.deepEqual((await http.request("tools/list", {})).result.tools, definitions);

    await stdio.call("zornu_connector_call", { action: "cred_define",
      definition: { provider: "local-preview", display_name: "Local preview", fields: ["KEY"] } });
    const browser = await fetch(server.base + "/api/events?client=workbench", { signal: AbortSignal.timeout(10_000) });
    const prompted = startStdio(options);
    cleanup.push(prompted.close);
    await prompted.request("initialize", init);
    prompted.send(notify);
    const waiting = prompted.request("tools/call", { name: "zornu_connector_call",
      arguments: { action: "cred_prompt", provider: "local-preview" } });
    const formEvent = await waitForEvent(browser.body, "credential_prompt");
    const definitionUrl = new URL(formEvent.url + "/definition", server.base);
    assert.equal((await fetch(definitionUrl)).status, 200);
    await cleanup.pop()();
    assert.equal((await waiting).error.code, -32800);
    assert.equal((await fetch(definitionUrl)).status, 410);

    const url = server.base + "/api/projects/" + id;
    const stream = await fetch(server.base + "/api/events", { signal: AbortSignal.timeout(12_000) });
    const checkpoint = await stdio.call("zornu_project_push", {
      project_dir: project, title: "Preview", summary: "review first shot",
      items: [{ kind: "image", id: "shot", title: "frame", path: file }],
    });
    const event = await waitForEvent(stream.body, "checkpoint_pushed");
    assert.equal(event.project_id, id);
    assert.equal(event.checkpoint_id, checkpoint.id);
    const range = await fetch(url + "/files/" + file, { headers: { range: "bytes=1-2" } });
    assert.equal(range.status, 206);
    assert.equal(await range.text(), "bc");

    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X6iUAAAAASUVORK5CYII=", "base64");
    const form = new FormData();
    form.set("anchor_json", JSON.stringify({ kind: "spatial2d", shape: { tool: "pin", x: 0.4, y: 0.5 } }));
    form.set("item_id", "shot");
    form.set("note", "Move this prop.");
    for (const name of ["raw.png", "marked.png"]) form.set(name, new Blob([png], { type: "image/png" }), name);
    const added = await fetch(url + "/checkpoints/" + checkpoint.id + "/feedback", { method: "POST", body: form });
    assert.ok(added.ok, await added.text());
    const args = { project_dir: project, checkpoint_id: checkpoint.id, mark_resolved: true };
    const pulled = unpack(await http.request("tools/call", { name: "zornu_project_pull_feedback", arguments: args }));
    assert.equal(pulled.feedback[0].status, "resolved");
    assert.deepEqual(await readFile(pulled.feedback[0].marked_snapshot_path), png);
    const unknown = await http.request("tools/call", { name: "zornu_entry_launch", arguments: {} });
    assert.equal(unknown.error.code, -32602);
    assert.equal((await fetch(url + "/entries/demo/launch", { method: "POST" })).status, 403);
    await cleanup.pop()();
    await cleanup.pop()();
    // The same stdio process can continue after the workbench quits.
    assert.equal((await stdio.call("zornu_project_pull_feedback", { project_dir: project })).feedback[0].note, "Move this prop.");
    const revised = await stdio.call("zornu_project_push", {
      project_dir: project, title: "Revision", summary: "Applied the review offline", items: [],
    });
    const saved = JSON.parse(await readFile(path.join(project, "zornu.json"), "utf8"));
    assert.deepEqual(saved.checkpoints.map(c => c.id), [revised.id, checkpoint.id, first.id]);

    // A shell pipeline closes stdin before it reads the last accepted tool result.
    const batch = exec(binary, ["mcp"], { ...options, timeout: 10_000 });
    const messages = [packet(1, "initialize", init), notify, packet(2, "tools/call", {
      name: "zornu_project_pull_feedback", arguments: { project_dir: project },
    })];
    batch.child.stdin.end(messages.map(message => JSON.stringify(message)).join("\n") + "\n");
    const replies = (await batch).stdout.trim().split("\n").map(line => JSON.parse(line));
    assert.equal(unpack(replies.find(reply => reply.id === 2)).feedback[0].note, "Move this prop.");
  } finally {
    const errors = [];
    try {
      for (const close of cleanup.reverse()) {
        try { await close(); } catch (err) { errors.push(err); }
      }
      if (errors.length) throw new AggregateError(errors, "MCP fixture cleanup");
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  }
});
