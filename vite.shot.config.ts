import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

// 只给「插件内嵌的截图覆盖层」打一份：单入口、单 chunk、所有资源内联。
// 产物是 crates/tauri-plugin-shot/ui-dist/，再由 scripts/build-shot-overlay.mjs
// 压成一个 overlay.html 供 Rust 侧 include_str! 内嵌。
//
// 为什么另开一份配置：主 vite.config.ts 是双入口给宿主用的（dev server + dist），
// 插件要的是一份「和宿主构建解耦、只有覆盖层」的静态文件。
export default defineConfig({
  base: "./",
  plugins: [vue()],
  build: {
    outDir: "crates/tauri-plugin-shot/ui-dist",
    emptyOutDir: true,
    // 不生成 assets 目录：图片、字体一律 dataURL
    assetsInlineLimit: 100_000_000,
    cssCodeSplit: false,
    modulePreload: false,
    // 覆盖层自带的，压一下就行（这台机器跑的是 rolldown-vite，没有 esbuild）
    minify: true,
    rollupOptions: {
      input: "shot.html",
      output: {
        inlineDynamicImports: true,
        entryFileNames: "overlay.js",
        assetFileNames: "overlay.[ext]",
      },
    },
  },
});