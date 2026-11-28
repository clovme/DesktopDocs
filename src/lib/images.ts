// 文档里的图片引用与 WebView 地址之间的转换
//
// 库内规范形式：docimg://@<附件id>
// WebView 实际地址：http://docimg.localhost/att/<附件id>（Windows / Android / Linux）
//                  docimg://localhost/att/<附件id>（macOS / iOS）
// 两种地址都由 Rust 的同一个自定义协议处理器响应，数据直接来自数据库。

import { attachmentUrl } from "./api";

const CANON = /docimg:\/\/@?([A-Za-z0-9_-]+)/g;
const HOSTED = /https?:\/\/docimg\.localhost\/att\/([A-Za-z0-9_-]+)/g;

/** 库 → 编辑器：换成 WebView 能加载的地址 */
export function toEditorMd(md: string): string {
  if (!md || !md.includes("docimg://")) return md;
  return md.replace(CANON, (_m, id: string) => attachmentUrl(id) || _m);
}

/** 编辑器 → 库：还原成可读、可导出的规范形式 */
export function toStoreMd(md: string): string {
  if (!md) return md;
  return md.replace(HOSTED, (_m, id: string) => `docimg://@${id}`);
}
