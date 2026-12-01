/**
 * 文件类型图标：按扩展名取对应的 SVG。
 *
 * 图标来自 design/icomoon (3)/SVG，构建时已复制到 src/assets/file-icons，
 * 并把 viewBox 收紧到 0 8 32 16，附件卡里可以直接当横向徽标用。
 * 缺图标的扩展名不回落成同一个“文件”图标，而是现场生成一个同样尺寸的
 * 扩展名徽标；这样以后遇到新类型也不会又退化成一排通用图标。
 */

const SVG_MODULES = import.meta.glob("../assets/file-icons/*.svg", {
  eager: true,
  query: "?raw",
  import: "default",
}) as Record<string, string>;

const ICONS: Record<string, string> = Object.fromEntries(
  Object.entries(SVG_MODULES).map(([path, svg]) => [
    path.split("/").pop()!.replace(/\.svg$/i, "").replace(/^file-/, ""),
    svg.trim(),
  ]),
);

/** 常见同义扩展名并到已有图标 */
const ALIAS: Record<string, string> = {
  jpeg: "jpg",
  jpe: "jpg",
  jfif: "jpg",
  tif: "tiff",
  htm: "html",
  xhtml: "html",
  yaml: "yml",
  markdown: "md",
  mdx: "md",
  midi: "mid",
  mpeg: "mpg",
  qt: "quicktime",
  gzip: "gz",
  heif: "heic",
  svgz: "svg",
  "3gpp": "3gp",
  "3g2": "3gp",
  aif: "aiff",
  mpga: "mp3",
  m4b: "m4a",
  docm: "docx",
  xlsm: "xlsx",
  xlsb: "xlsx",
  pptx: "ppt",
  pptm: "ppt",
  ppsx: "ppt",
  potx: "ppt",
  vsd: "dwg",
  vsdx: "dwg",
  psb: "psd",
  cxx: "cpp",
  hxx: "hpp",
  jsonc: "json",
  bash: "sh",
  zsh: "sh",
  fish: "sh",
  cmd: "bat",
  m2ts: "video",
  mts: "video",
  azw: "mobi",
  azw3: "mobi",
  djvu: "pdf",
};

/** 没有扩展名、但一眼就是源码/配置的文件名 */
const CODE_NAMES = new Set([
  "dockerfile",
  "makefile",
  "cmakelists.txt",
  "gemfile",
  "procfile",
  "rakefile",
  "readme",
  "license",
  ".gitignore",
  ".dockerignore",
  ".editorconfig",
  ".env",
]);

const BADGE_FRAME =
  "M4.994 10h23.011c1.654 0 2.994 1.343 2.994 2.999v7.002c0 1.657-1.341 2.999-2.994 2.999H4.994C3.34 22 2 20.657 2 19.001v-7.002C2 10.343 3.34 10 4.994 10zm0.013 1c-1.109 0-2.007 0.9-2.007 1.992v7.016c0 1.1 0.898 1.992 2.007 1.992h22.985c1.109 0 2.007-0.9 2.007-1.992v-7.016c0-1.1-0.898-1.992-2.007-1.992H5.007z";

function escapeXml(text: string) {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

/** 现场生成一个和图标包同款的文件类型徽标 */
function makeBadge(label: string) {
  const safe = escapeXml(label.slice(0, 5).toUpperCase());
  const size = safe.length <= 2 ? 6.8 : safe.length === 3 ? 6 : safe.length === 4 ? 5.2 : 4.4;
  return `<svg fill="currentColor" version="1.1" xmlns="http://www.w3.org/2000/svg" viewBox="0 8 32 16" aria-hidden="true"><path d="${BADGE_FRAME}"></path><text x="16" y="17.35" text-anchor="middle" font-family="Segoe UI, Arial, sans-serif" font-size="${size}" font-weight="700" letter-spacing="0.15" fill="currentColor">${safe}</text></svg>`;
}

function baseName(name: string) {
  return (name.split(/[\\/]/).pop() || "").trim().toLowerCase();
}

/** 扩展名；没有点时返回空串 */
export function fileExt(name: string) {
  const base = baseName(name);
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot + 1) : "";
}

/** 文件名对应的图标 key（不含 file- 前缀），用于调试与测试 */
export function fileIconKey(name: string) {
  const base = baseName(name);
  const ext = fileExt(name);
  if (!ext) return CODE_NAMES.has(base) || base.startsWith(".") ? "code" : "file";
  const key = ALIAS[ext] ?? ext;
  if (ICONS[key]) return key;
  return ext;
}

/** 取文件类型图标的完整 SVG；未知扩展名现场生成 */
export function fileIconSvg(name: string) {
  const ext = fileExt(name);
  if (!ext) return ICONS[CODE_NAMES.has(baseName(name)) ? "code" : "file"];
  const key = ALIAS[ext] ?? ext;
  return ICONS[key] ?? makeBadge(ext);
}
