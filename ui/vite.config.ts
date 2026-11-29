import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const devApiTarget = process.env.ZORNU_DEV_API ?? "http://127.0.0.1:4270";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: "127.0.0.1",
    port: 4261,
    // 默认连接开发态后端 4270，与本机正式安装的 4260 实例完全隔离；保留 Host 供同源回环校验。
    proxy: { "/api": { target: devApiTarget, changeOrigin: false } },
    fs: {
      allow: [".", fileURLToPath(new URL("../schemas/", import.meta.url))],
    },
  },
});
