import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const protectedDirs = ["schemas", "ui/src/types/generated"].map((dir) => path.join(root, dir));
const event = JSON.parse(readFileSync(0, "utf8"));
const input = event.tool_input;
let paths = [];

switch (event.tool_name) {
  case "Write":
  case "Edit":
  case "MultiEdit":
  case "NotebookEdit":
    paths = [input.file_path ?? input.notebook_path];
    break;
  case "apply_patch":
  case "functions.apply_patch": {
    const patch = typeof input === "string" ? input : (input.patch ?? input.input);
    const headers = patch.matchAll(/^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/gm);
    paths = Array.from(headers, (match) => match[1].trimEnd());
    break;
  }
}

for (const file of paths) {
  const target = path.resolve(event.cwd ?? root, file.replaceAll("\\", "/"));
  const blocked = protectedDirs.some((dir) => {
    const relative = path.relative(dir, target);
    return relative !== ".." && !relative.startsWith(".." + path.sep) && !path.isAbsolute(relative);
  });
  if (blocked) {
    console.log(JSON.stringify({
      hookSpecificOutput: {
        hookEventName: "PreToolUse",
        permissionDecision: "deny",
        permissionDecisionReason: "该路径由 zornu-types 生成。请修改 Rust 类型并运行 just gen-types。",
      },
    }));
    break;
  }
}
