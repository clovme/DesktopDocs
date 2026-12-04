// 把 Vite 打出来的覆盖层压成一个单文件 HTML，供插件 include_str! 内嵌。
//
//   node scripts/build-shot-overlay.mjs
//
// 输入：crates/tauri-plugin-shot/ui-dist/（vite build --config vite.shot.config.ts）
// 输出：crates/tauri-plugin-shot/assets/overlay.html
//
// 为什么单文件：Tauri 插件没法往宿主 dist/ 里塞页面，覆盖层只能自己随插件走。
// 代价是改 UI 要重新构建这份资产（失去了 HMR），所以 dev 下插件仍然直接指向
// Vite dev server 上的 shot.html。

import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const distDir = join(root, "crates/tauri-plugin-shot/ui-dist");
const outFile = join(root, "crates/tauri-plugin-shot/assets/overlay.html");

if (!existsSync(distDir)) {
  console.error(`[shot-overlay] 找不到 ${distDir}，先跑 vite build --config vite.shot.config.ts`);
  process.exit(1);
}

let html = readFileSync(join(distDir, "shot.html"), "utf8");

const inlineFile = (name) => {
  const p = join(distDir, name.replace(/^\.?\//, ""));
  if (!existsSync(p)) throw new Error(`[shot-overlay] 资源不存在：${p}`);
  return readFileSync(p, "utf8");
};

// <script type="module" crossorigin src="./overlay.js"></script> -> 内联
html = html.replace(
  /<script\b[^>]*\bsrc="([^"]+)"[^>]*><\/script>/g,
  (_m, src) => {
    const js = inlineFile(src).replace(/<\/script>/gi, "<\\/script>");
    return `<script type="module">\n${js}\n</script>`;
  },
);

// <link rel="stylesheet" ... href="./overlay.css"> -> <style>
html = html.replace(
  /<link\b[^>]*\brel="stylesheet"[^>]*\bhref="([^"]+)"[^>]*>/g,
  (_m, href) => `<style>\n${inlineFile(href)}\n</style>`,
);

// 剩下还指向本地文件的引用就是漏网的资源，直接报错别默默发一个半成品
const leftovers = [...html.matchAll(/(?:src|href)="(\.?\/?(?:assets\/)?[^":]+\.(?:js|css|png|jpg|svg|woff2?))"/g)]
  .map((m) => m[1])
  .filter((p) => !p.startsWith("data:"));
if (leftovers.length) {
  throw new Error(`[shot-overlay] 还有外链资源没内联：${[...new Set(leftovers)].join(", ")}`);
}

mkdirSync(dirname(outFile), { recursive: true });
writeFileSync(outFile, html, "utf8");

// ui-dist 里剩下的散件没必要留在仓库里
const kb = (n) => `${(n / 1024).toFixed(0)} KB`;
console.log(`[shot-overlay] -> ${outFile}（${kb(Buffer.byteLength(html))}）`);
for (const f of readdirSync(distDir)) {
  if (f !== "shot.html") console.log(`[shot-overlay] 中间产物：ui-dist/${f} 可删`);
}