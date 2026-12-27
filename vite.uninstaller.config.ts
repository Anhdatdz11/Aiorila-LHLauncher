import fs from "node:fs";
import path from "path";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

function renameUninstallerHtml(): Plugin {
  return {
    name: "rename-uninstaller-html",
    closeBundle() {
      const outDir = path.resolve(__dirname, "dist-uninstaller");
      const src = path.join(outDir, "uninstaller.html");
      const dst = path.join(outDir, "index.html");
      if (fs.existsSync(src)) {
        fs.renameSync(src, dst);
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), renameUninstallerHtml()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  clearScreen: false,
  build: {
    outDir: "dist-uninstaller",
    emptyOutDir: true,
    rollupOptions: {
      input: path.resolve(__dirname, "uninstaller.html"),
    },
  },
});
