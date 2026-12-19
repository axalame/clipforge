import path from "node:path";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  plugins: [vue()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
  },
  build: {
    target: "esnext",
    outDir: "dist",
    assetsDir: "assets",
    emptyOutDir: true,
    chunkSizeWarningLimit: 800,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: "naive-ui",
              test: /node_modules[\\/](naive-ui|vooks|seemly|treemate|vdirs|vueuc)[\\/]/,
            },
            {
              name: "vue-i18n",
              test: /node_modules[\\/]vue-i18n[\\/]/,
            },
            {
              name: "pinia",
              test: /node_modules[\\/]pinia[\\/]/,
            },
            {
              name: "vue",
              test: /node_modules[\\/](@vue|vue)[\\/]/,
            },
          ],
        },
      },
    },
  },
});
