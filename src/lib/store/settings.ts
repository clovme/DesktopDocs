import * as api from "../api";
import { fontKindOf, fontStack, loadFonts } from "../fonts";
import type { Settings, TreeSort } from "../types";
import { app } from "./base";
import { enterVault } from "./security";

/* ---------------- 目录排序：设置文件之外再留一份本机副本 ----------------
 * 设置文件会在重新引导 / 重装时被重置，排序却只是「看起来」的偏好，不该跟着丢。
 * 这里把 sort 值同步到 localStorage：启动时优先恢复它。 */
const TREE_PREF_KEY = "dd.treePref.v2";
const LEGACY_TREE_PREF_KEY = "dd.treePref.v1";
let treeSaveTimer: ReturnType<typeof setTimeout> | null = null;

/** 只收 path → 有限数字，别把坏数据写进设置 */
export function readIndexMap(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!v || typeof v !== "object" || Array.isArray(v)) return out;
  for (const [k, n] of Object.entries(v as Record<string, unknown>)) {
    if (typeof n === "number" && Number.isFinite(n)) out[k] = n;
  }
  return out;
}

/** 旧版「父目录 → 子项顺序」换算成 sort 值：同一层按出现次序排开 */
function orderToIndex(order: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!order || typeof order !== "object" || Array.isArray(order)) return out;
  for (const list of Object.values(order as Record<string, unknown>)) {
    if (!Array.isArray(list)) continue;
    list.forEach((p, i) => {
      if (typeof p === "string") out[p] = (i + 1) * 1000;
    });
  }
  return out;
}

function readTreePref(): Record<string, number> | null {
  try {
    const raw = localStorage.getItem(TREE_PREF_KEY) ?? localStorage.getItem(LEGACY_TREE_PREF_KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as { index?: unknown; order?: unknown };
    const index = readIndexMap(v.index);
    if (Object.keys(index).length) return index;
    const legacy = orderToIndex(v.order);
    return Object.keys(legacy).length ? legacy : null;
  } catch {
    return null;
  }
}

export function writeTreePref() {
  try {
    localStorage.setItem(TREE_PREF_KEY, JSON.stringify({ index: app.settings.treeSortIndex ?? {} }));
  } catch {
    /* localStorage 不可用时只靠设置文件 */
  }
}

function persistTreePref() {
  writeTreePref();
  if (treeSaveTimer) clearTimeout(treeSaveTimer);
  treeSaveTimer = setTimeout(() => {
    treeSaveTimer = null;
    api.saveSettings(app.settings).catch(() => {});
  }, 400);
}

/* ------------------------------- 主题 ------------------------------- */

export function applyTheme(t: "light" | "dark") {
  document.documentElement.dataset.theme = t;
}

/** 把外观与编辑器设置写成 CSS 变量：字体、字号、强调色、正文排版 */
export function applyAppearance() {
  const s = app.settings;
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

/** 修改外观/编辑器设置后统一走这里：落地 + 重新应用 */
let settingsSaveTimer: ReturnType<typeof setTimeout> | null = null;

export async function updateLook(patch: Partial<Settings>) {
  Object.assign(app.settings, patch);
  applyAppearance();
  // 拖滑杆会连续触发，攒一下再落盘
  if (settingsSaveTimer) clearTimeout(settingsSaveTimer);
  settingsSaveTimer = setTimeout(() => {
    settingsSaveTimer = null;
    api.saveSettings(app.settings).catch(() => {});
  }, 250);
}

/** 目录树的展开状态 / 排序值：改了就攒一下落盘，下次启动沿用 */
export function rememberTree(patch: {
  openDirs?: string[] | null;
  treeSort?: TreeSort;
  treeSortIndex?: Record<string, number>;
}) {
  Object.assign(app.settings, patch);
  persistTreePref();
}

/** 改名后把 sort 值的键跟着搬过去；离开原来的层（移动 / 删除）就丢掉，让它落到新位置末尾 */
export function remapTreeSortIndex(oldPath: string, newPath: string | null) {
  const cur = app.settings.treeSortIndex ?? {};
  if (newPath === oldPath) return;
  let hit = false;
  const next: Record<string, number> = {};
  for (const [k, v] of Object.entries(cur)) {
    if (k === oldPath) {
      if (newPath) next[newPath] = v;
      hit = true;
    } else if (k.startsWith(`${oldPath}/`)) {
      if (newPath) next[`${newPath}${k.slice(oldPath.length)}`] = v;
      hit = true;
    } else {
      next[k] = v;
    }
  }
  if (hit) rememberTree({ treeSortIndex: next });
}

export async function toggleTheme() {
  app.settings.theme = app.settings.theme === "light" ? "dark" : "light";
  applyTheme(app.settings.theme);
  await api.saveSettings(app.settings);
}

/* ------------------------------- 启动 ------------------------------- */

/**
 * 预设代码扩展名补种：老配置里的 previewCodeExt 是完整数组，改 DEFAULT_PREVIEW_EXT 不会自动生效。
 * 这里按版本号只补一次 nsh / toml；之后用户手动移除就不会再被加回来。
 */
const PRESET_CODE_EXT_REV = "2026-12-01-nsh-toml";
const PRESET_CODE_EXT_ADDED = ["nsh", "toml"] as const;

async function ensurePresetCodeExt() {
  if (localStorage.getItem("dd.previewCodeExtRev") === PRESET_CODE_EXT_REV) return;
  const list = app.settings.previewCodeExt;
  let saved = true;
  if (Array.isArray(list)) {
    const missing = PRESET_CODE_EXT_ADDED.filter((ext) => !list.includes(ext));
    if (missing.length) {
      list.push(...missing);
      saved = await api.saveSettings(app.settings).then(() => true).catch(() => false);
    }
  }
  if (saved) localStorage.setItem("dd.previewCodeExtRev", PRESET_CODE_EXT_REV);
}

export async function boot() {
  const s = await api.loadSettings();
  app.settings = { ...app.settings, ...s };
  await ensurePresetCodeExt();
  // 设置文件可能被重新引导 / 重装重置；排序偏好优先认本机副本。
  // 老版本存的是「排序模式 + 父目录子项数组」，这里一次性换算成 sort 值。
  app.settings.treeSortIndex = readIndexMap(app.settings.treeSortIndex);
  const legacy = orderToIndex(app.settings.treeOrder);
  if (Object.keys(legacy).length) {
    app.settings.treeSortIndex = { ...legacy, ...app.settings.treeSortIndex };
    app.settings.treeOrder = {};
  }
  // 排序跟着库走（设置文件在库目录里，会一起进备份）：库里有记录就以它为准，
  // 只有库里完全没有排序记录（重装 / 配置被重置）时，才用本机副本兜底。
  const pref = readTreePref();
  if (pref && !Object.keys(app.settings.treeSortIndex).length) {
    app.settings.treeSortIndex = pref;
    api.saveSettings(app.settings).catch(() => {});
  }
  app.settings.treeSort = "type";
  writeTreePref();
  // 字体库要在应用外观之前注册好 @font-face
  await loadFonts();
  applyTheme(app.settings.theme);
  applyAppearance();

  // 数据文件夹被删 / 移走了：不要静默建个空库进去，重新走首次配置
  // （必须放在任何会触碰 vault 的命令之前，否则后端会顺手把目录建出来）
  if (app.settings.vaultPath && !(await api.pathExists(app.settings.vaultPath).catch(() => true))) {
    app.settings.vaultPath = "";
    app.settings.onboarded = false;
    await api.saveSettings(app.settings).catch(() => {});
  }

  // 浏览器演示参数：?view=attachments|settings|lock|welcome 、?theme=dark
  const params = new URLSearchParams(location.search);
  const demoView = params.get("view");
  if (demoView === "lock" || demoView === "welcome" || demoView === "attachments" || demoView === "settings") {
    app.view = demoView;
  }
  const demoTheme = params.get("theme");
  if (demoTheme === "dark" || demoTheme === "light") {
    app.settings.theme = demoTheme;
    applyTheme(demoTheme);
  }

  // 首次启动（或还没走完配置）：先进配置向导，不直接开库
  if (!app.settings.onboarded && !demoView) {
    app.ready = true;
    app.view = "welcome";
    return;
  }

  app.ready = true;
  if (!app.settings.vaultPath) {
    app.view = "welcome";
    return;
  }

  await enterVault();
}
