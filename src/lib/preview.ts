/** 按设置解析附件预览方式；固定渲染器优先于用户配置。 */
import { app } from "./store";
import {
  AMBIGUOUS_PREVIEW_EXT,
  DEFAULT_PREVIEW_EXT,
  extOf,
  isCodeFileName,
  type PreviewExtKey,
  type PreviewGroup,
  type PreviewMode,
} from "./preview-defaults";

export * from "./preview-defaults";

const RENDER_EXT: Record<string, PreviewMode> = {
  pdf: "pdf",
  docx: "docx",
  docm: "docx",
  dotx: "docx",
  xlsx: "xlsx",
  xls: "xlsx",
  xlsm: "xlsx",
  xlsb: "xlsx",
  ods: "xlsx",
  pptx: "pptx",
  pptm: "pptx",
  ppsx: "pptx",
  potx: "pptx",
  psd: "psd",
  psb: "psd",
  ai: "ai",
  html: "html",
  htm: "html",
  xhtml: "html",
};

const GROUP_OF_KEY: Record<PreviewExtKey, PreviewGroup> = {
  previewAudioExt: "audio",
  previewVideoExt: "video",
  previewTextExt: "text",
  previewCodeExt: "code",
};

function settingExts(key: PreviewExtKey): readonly string[] {
  const value = app.settings[key];
  return Array.isArray(value) ? value : DEFAULT_PREVIEW_EXT[GROUP_OF_KEY[key]];
}

function hasExt(key: PreviewExtKey, ext: string) {
  return settingExts(key).some((x) => String(x).toLowerCase() === ext);
}

/**
 * 附件卡片的预览方式。
 *
 * 优先级：歧义扩展名自动识别 > 固定渲染器 > 用户配置的音频/视频/代码/纯文本 > 其它。
 * .ts / .m2ts / .mts 先返回 video，真正预览时再读文件头判断是不是 TypeScript 源码。
 */
export function previewMode(name: string): PreviewMode {
  if (isCodeFileName(name)) return "code";
  const ext = extOf(name);
  if (!ext) return "none";

  if ((AMBIGUOUS_PREVIEW_EXT as readonly string[]).includes(ext)) return "video";
  const render = RENDER_EXT[ext];
  if (render) return render;

  if (hasExt("previewAudioExt", ext)) return "audio";
  if (hasExt("previewVideoExt", ext)) return "video";
  if (hasExt("previewCodeExt", ext)) return "code";
  if (hasExt("previewTextExt", ext)) return "text";
  return "none";
}

export function isCodePreview(name: string) {
  return previewMode(name) === "code";
}
