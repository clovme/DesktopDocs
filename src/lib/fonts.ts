/**
 * 字体库：安装包把字体放在 exe 同级的 fonts/，这里通过 appfont 协议加载，
 * 用 @font-face 注册成 dd-<id>，界面与正文再按设置里的 id 取用。
 */
import { invoke } from "@tauri-apps/api/core";
import { shallowRef } from "vue";
import type { FontEntry, FontKind } from "./types";

export const fontLibrary = shallowRef<FontEntry[]>([]);

export function fontFileUrl(file: string): string {
  // Windows / Linux / Android 的 WebView 里，自定义协议走 http://<scheme>.localhost/
  return `http://appfont.localhost/${encodeURIComponent(file)}`;
}

function cssFamily(id: string) {
  return `dd-${id}`;
}

const FALLBACK: Record<FontKind, string> = {
  sans: `-apple-system, "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", Roboto, sans-serif`,
  serif: `"Songti SC", "SimSun", Georgia, serif`,
  kai: `"KaiTi", "STKaiti", "Kaiti SC", serif`,
  mono: `"Cascadia Code", Consolas, "SF Mono", monospace`,
  display: `"Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", sans-serif`,
};

function injectFontCss(list: FontEntry[]) {
  let el = document.getElementById("dd-font-css") as HTMLStyleElement | null;
  if (!el) {
    el = document.createElement("style");
    el.id = "dd-font-css";
    document.head.appendChild(el);
  }
  el.textContent = list
    .flatMap((f) =>
      f.files.map(
        (face) =>
          `@font-face{font-family:"${cssFamily(f.id)}";font-style:normal;font-weight:${face.weight};` +
          `font-display:swap;src:url("${fontFileUrl(face.file)}") format("${face.format || "woff2"}");}`
      )
    )
    .join("\n");
}

/** 读字体库清单并注册 @font-face；没有字体库（自编译版本）时返回空 */
export async function loadFonts(): Promise<FontEntry[]> {
  const list = await invoke<FontEntry[]>("list_fonts").catch(() => []);
  fontLibrary.value = list;
  injectFontCss(list);
  return list;
}

/** 按 id 组装 font-family；找不到或者选了 system 就回落到系统字体 */
export function fontStack(id: string | undefined | null, kind: FontKind): string {
  if (!id || id === "system") return FALLBACK[kind];
  const hit = fontLibrary.value.find((f) => f.id === id);
  if (!hit) return FALLBACK[kind];
  // 没有字体文件、只声明了系统字体族：直接用本机已装的那一款
  if (!hit.files.length && hit.local) return `"${hit.local}", ${FALLBACK[hit.kind]}`;
  if (!hit.files.length) return FALLBACK[kind];
  return `"${cssFamily(hit.id)}", ${FALLBACK[hit.kind]}`;
}

export function fontKindOf(id: string | undefined | null): FontKind {
  const hit = fontLibrary.value.find((f) => f.id === id);
  return hit?.kind ?? "serif";
}

export function fontsOfKind(...kinds: FontKind[]): FontEntry[] {
  return fontLibrary.value.filter((f) => kinds.includes(f.kind));
}
