/**
 * 外观落地：把设置写成 documentElement 上的 dataset / CSS 变量。
 *
 * 单独抽出来是为了「主窗口」和「临时预览窗口」共用一套观感——临时窗口只拿得到
 * 一份 Settings（后端读同一个设置文件），不该为此把整个 store 拉起来。
 */
import * as api from "./api";
import { fontKindOf, fontStack } from "./fonts";
import type { Settings } from "./types";

export function applyTheme(t: "light" | "dark") {
  document.documentElement.dataset.theme = t;
}

/** 把外观与编辑器设置写成 CSS 变量：字体、字号、强调色、正文排版 */
export function applyLook(s: Settings) {
  const root = document.documentElement;
  const style = root.style;

  root.dataset.accent = s.accent || "blue";
  // 内容块主题独立于应用主题：代码、公式、图表卡片统一走这一档
  root.dataset.blockTheme = s.blockTheme === "light" ? "light" : "dark";

  style.setProperty("--sans", fontStack(s.uiFont, "sans"));
  style.setProperty("--mono", fontStack(s.editorMono, "mono"));

  // 界面字号按比例缩放整个界面（13px 为 1 倍）
  const zoom = Math.min(1.25, Math.max(0.85, (s.uiSize || 13) / 13));
  style.zoom = String(zoom);

  style.setProperty("--editor-font", fontStack(s.editorFont, fontKindOf(s.editorFont)));
  style.setProperty("--editor-size", `${s.editorSize || 16}px`);
  style.setProperty("--editor-line", String(s.editorLineHeight || 1.85));
  style.setProperty("--editor-gap", `${s.editorParaGap ?? 14}px`);
  style.setProperty("--paper-w", s.editorWidth ? `${s.editorWidth}px` : "100%");
  root.dataset.indent = s.editorIndent ? "on" : "off";

  // 自定义背景：图片在窗口最底层，面板随之变半透明
  root.dataset.bg = s.bgImage ? "on" : "off";
  style.setProperty("--bg-img", s.bgImage ? `url("${api.fileUrl(s.bgImage)}")` : "none");
  style.setProperty("--bg-opacity", String(Math.min(1, Math.max(0, (s.bgOpacity ?? 70) / 100))));
  style.setProperty("--bg-blur", `${Math.max(0, s.bgBlur ?? 8)}px`);
  style.setProperty("--bg-dim", String(Math.min(1, Math.max(0, (s.bgDim ?? 35) / 100))));
  style.setProperty(
    "--bg-size",
    s.bgFit === "contain" ? "contain" : s.bgFit === "tile" ? "auto" : "cover"
  );
  style.setProperty("--bg-repeat", s.bgFit === "tile" ? "repeat" : "no-repeat");
}
