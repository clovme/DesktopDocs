/**
 * 附件预览的固定规则与默认扩展名。
 *
 * 这里不依赖 store，设置页、store 初始值和 attachment 解析器都能引用；
 * 用户可配置的只有音频 / 视频 / 纯文本 / 代码文本四组，
 * 渲染型和 .ts 这类歧义扩展名始终写死。
 */

export type PreviewMode =
  | "pdf"
  | "docx"
  | "html"
  | "video"
  | "audio"
  | "text"
  | "code"
  | "none";

export type PreviewGroup = "audio" | "video" | "text" | "code";

export type PreviewExtKey =
  | "previewAudioExt"
  | "previewVideoExt"
  | "previewTextExt"
  | "previewCodeExt";

export const PREVIEW_SETTING_KEY: Record<PreviewGroup, PreviewExtKey> = {
  audio: "previewAudioExt",
  video: "previewVideoExt",
  text: "previewTextExt",
  code: "previewCodeExt",
};

/** 用户可在设置里调整的默认扩展名，全部小写、不带点 */
export const DEFAULT_PREVIEW_EXT: Record<PreviewGroup, readonly string[]> = {
  audio: ["mp3", "wav", "m4a", "flac", "ogg", "aac", "opus", "aiff", "aif", "wma"],
  video: ["mp4", "mov", "webm", "mkv", "avi", "wmv", "flv", "m4v", "mpg", "mpeg", "3gp", "ogv"],
  text: ["txt", "md", "markdown", "log", "csv", "tsv", "srt", "vtt", "nfo", "text"],
  code: [
    "css", "scss", "sass", "less", "styl", "stylus",
    "js", "jsx", "mjs", "cjs", "tsx", "cts",
    "vue", "svelte", "astro",
    "json", "json5", "jsonc", "jsonl",
    "yaml", "yml", "toml", "ini", "conf", "cfg", "env", "properties",
    "xml", "xsl", "xslt", "plist",
    "sql", "graphql", "gql", "prisma", "proto",
    "sh", "bash", "zsh", "fish", "ksh", "ps1", "psm1", "bat", "cmd",
    "py", "pyw", "rb", "go", "rs", "java", "kt", "kts",
    "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "cs", "php", "swift", "dart",
    "lua", "r", "rmd", "scala", "groovy", "gradle", "pl", "pm",
    "ex", "exs", "erl", "hrl", "hs", "lhs", "clj", "cljs", "cljc", "edn",
    "fs", "fsi", "fsx", "vb", "zig", "nim", "cr", "v", "sol", "move",
    "asm", "s", "mk", "cmake", "tf", "hcl",
    "nginx",
  ],
};

/** TypeScript 源码和 MPEG-TS 视频共用扩展名：始终先按视频走，打开前读头部自动识别 */
export const AMBIGUOUS_PREVIEW_EXT = ["ts", "m2ts", "mts"] as const;

/** 固定渲染型：有渲染器才显示，没接入的标“待支持”，不参与用户配置 */
export const RENDER_FORMATS = [
  { label: "PDF", exts: ["pdf"], ready: true },
  { label: "Word", exts: ["docx"], ready: true },
  { label: "Word 旧版", exts: ["doc"], ready: false },
  { label: "HTML", exts: ["html", "htm"], ready: true },
  { label: "Excel", exts: ["xlsx", "xls"], ready: false },
  { label: "PowerPoint", exts: ["pptx", "ppt"], ready: false },
  { label: "Photoshop", exts: ["psd"], ready: false },
  { label: "Illustrator", exts: ["ai"], ready: false },
] as const;

export type RenderFormat = (typeof RENDER_FORMATS)[number];

/** 不能放进可配置组：固定渲染型，或需要自动嗅探的歧义扩展名 */
export const RESERVED_PREVIEW_EXT = new Set<string>([
  ...RENDER_FORMATS.flatMap((f) => f.exts),
  ...AMBIGUOUS_PREVIEW_EXT,
]);

/** 无扩展名但按代码预览的常见文件名 */
export const CODE_FILE_NAMES = new Set([
  "dockerfile", "makefile", "cmakelists.txt", "jenkinsfile", "rakefile",
  "gemfile", "procfile", ".gitignore", ".dockerignore", ".editorconfig", ".env",
]);

export function extOf(name: string) {
  const base = (name.split(/[\\/]/).pop() || "").toLowerCase();
  const i = base.lastIndexOf(".");
  return i >= 0 ? base.slice(i + 1) : "";
}

export function isCodeFileName(name: string) {
  const base = (name.split(/[\\/]/).pop() || "").toLowerCase();
  return CODE_FILE_NAMES.has(base);
}

export function isReservedPreviewExt(ext: string) {
  return RESERVED_PREVIEW_EXT.has(ext.toLowerCase());
}
