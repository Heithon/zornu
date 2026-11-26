import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: "127.0.0.1",
    port: 4261,
    proxy: { "/api": "http://127.0.0.1:4260" },
    fs: {
      allow: [".", fileURLToPath(new URL("../schemas/", import.meta.url))],
    },
  },
});
