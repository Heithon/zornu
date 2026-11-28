import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: "127.0.0.1",
    port: 4261,
    // 保留浏览器的 Host，使后端回环校验看到与 Origin 一致的同源请求。
    proxy: { "/api": { target: "http://127.0.0.1:4260", changeOrigin: false } },
    fs: {
      allow: [".", fileURLToPath(new URL("../schemas/", import.meta.url))],
    },
  },
});
