import { readFileSync } from "node:fs";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// La versión sale de Cargo.toml, así no hay que cambiarla en dos lugares.
const version = /^version = "(.+)"/m.exec(readFileSync("../Cargo.toml", "utf8"))![1];

// Nombres fijos: main.rs embebe estos tres archivos con include_str!.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  define: { __APP_VERSION__: JSON.stringify(version) },
  build: {
    outDir: "../assets/ui",
    emptyOutDir: true,
    target: "chrome120",
    modulePreload: false,
    rollupOptions: { output: { entryFileNames: "app.js", assetFileNames: "app[extname]", codeSplitting: false } },
  },
});
