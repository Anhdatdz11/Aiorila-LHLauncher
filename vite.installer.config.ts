import fs from "node:fs";
import path from "path";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

function renameInstallerHtml(): Plugin {
  return {
    name: "rename-installer-html",
    closeBundle() {
      const outDir = path.resolve(__dirname, "dist-installer");
      const src = path.join(outDir, "installer.html");
      const dst = path.join(outDir, "index.html");
      if (fs.existsSync(src)) {
        fs.renameSync(src, dst);
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), renameInstallerHtml()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  clearScreen: false,
  build: {
    outDir: "dist-installer",
    emptyOutDir: true,
    rollupOptions: {
      input: path.resolve(__dirname, "installer.html"),
    },
  },
});
