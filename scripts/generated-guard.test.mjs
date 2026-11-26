import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const config = JSON.parse(readFileSync(new URL("../.agents/hooks.json", import.meta.url), "utf8"));
const [hook] = config.hooks.PreToolUse;
const [command, script] = hook.hooks[0].command.split(" ");
assert.equal(command, "node");

function decision(toolName, toolInput, cwd = root) {
  if (!new RegExp(hook.matcher).test(toolName)) return undefined;
  const run = spawnSync(process.execPath, [script], {
    cwd: root,
    encoding: "utf8",
    input: JSON.stringify({ tool_name: toolName, tool_input: toolInput, cwd }),
  });
  assert.equal(run.status, 0, run.stderr);
  if (run.stdout.trim()) return JSON.parse(run.stdout).hookSpecificOutput.permissionDecision;
}

test("blocks direct writes to either generated directory from nested working directories", () => {
  assert.equal(decision("Write", { file_path: "../schemas/asset.schema.json" }, path.join(root, "ui")), "deny");
  assert.equal(decision("MultiEdit", { file_path: "ui\\src\\types\\generated\\index.ts" }), "deny");
});

test("checks every modified path, including a patch rename destination", () => {
  const patch = "*** Begin Patch\n*** Update File: ui/src/foo.ts\n*** Move to: ui/src/types/generated/foo.ts\n*** End Patch";
  assert.equal(decision("apply_patch", { patch }), "deny");
  assert.equal(decision("functions.apply_patch", "*** Delete File: schemas/zornu.schema.json"), "deny");
});

test("allows edits to sources, adjacent directories, reading and the generator command", () => {
  assert.equal(decision("Edit", { file_path: "crates/zornu-types/src/asset.rs" }), undefined);
  assert.equal(decision("Write", { file_path: "ui/src/types/generated-notes.md" }), undefined);
  assert.equal(decision("Read", { file_path: "schemas/asset.schema.json" }), undefined);
  assert.equal(decision("Bash", { command: "just gen-types" }), undefined);
});
