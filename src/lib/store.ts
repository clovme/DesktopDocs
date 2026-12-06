import { computed, reactive, ref } from "vue";
import * as api from "./api";
import * as el from "./editor";
import { copyText } from "./clipboard";
import { fontKindOf, fontStack, loadFonts } from "./fonts";
import { DEFAULT_PREVIEW_EXT } from "./preview-defaults";
import { toStoreMd } from "./images";
import { renderMermaidForExport } from "./mermaid";
import type { Attachment, Security, Settings, TreeNode, TreeSort, VaultProbe } from "./types";

export interface Tab {
  path: string;
  title: string;
  dirty: boolean;
  content: string;
}

export type ViewName = "workspace" | "attachments" | "settings" | "welcome" | "lock";

export const app = reactive({
  ready: false,
  view: "workspace" as ViewName,
  settings: {
    vaultPath: "",
    theme: "light",
    blockTheme: "dark",
    recentVaults: [],
    lastDoc: "",
    autoLockMinutes: 5,
    lockOnStart: false,
    helloEnabled: true,
    onboarded: false,
    uiFont: "ms-yahei",
    uiSize: 13,
    accent: "blue",
    editorFont: "noto-sans-sc",
    editorSize: 16,
    editorLineHeight: 1.85,
    editorWidth: 860,
    editorParaGap: 14,
    editorIndent: false,
    editorMono: "jetbrains-mono",
    autosaveSeconds: 2,
    spellcheck: false,
    mathEnabled: false,
    mermaidEnabled: false,
    chartEnabled: false,
    sidebar: true,
    sideWidth: 292,
    inspector: true,
    insWidth: 306,
    bgImage: "",
    bgOpacity: 80,
    bgBlur: 12,
    bgDim: 30,
    bgFit: "cover",
    closeToTray: true,
    hideTrayIcon: false,
    hotkeyToggle: "Ctrl+Shift+D",
  hotkeyShot: "Alt+A",
  shotDefaultAction: "copy",
    openDirs: null,
    treeSort: "name",
    treeOrder: {},
    treeSortIndex: {},
    apiEnabled: false,
    ttsEnabled: false,
    ttsVoice: "zh-CN-XiaoxiaoNeural",
    ttsRate: 0,
    ttsPrefetch: 3,
    ttsCacheMb: 200,
    searchIndexEnabled: true,
    previewAudioExt: [...DEFAULT_PREVIEW_EXT.audio],
    previewVideoExt: [...DEFAULT_PREVIEW_EXT.video],
    previewTextExt: [...DEFAULT_PREVIEW_EXT.text],
    previewCodeExt: [...DEFAULT_PREVIEW_EXT.code],
    dataLocation: "documents",
    gitEnabled: false,
    gitRemote: "",
    gitAutoCommit: true,
    gitAutoPush: true,
    gitKeepSnapshots: 30,
    gitSyncMinutes: 10,
  } as Settings,
  tree: null as TreeNode | null,
  tabs: [] as Tab[],
  active: "" as string,
  selected: "" as string,
  /** 正在侧栏里就地改名的那一项（新建后自动进入） */
  renaming: "" as string,
  outline: [] as { level: number; text: string; id: string }[],
  attachments: [] as Attachment[],
  /** 附件 id → 被多少篇文档引用；没人引用的在附件库里标灰 */
  attachRefs: {} as Record<string, number>,
  activeAttach: "" as string,
  stats: { docs: 0, size: 0, attachments: 0, drafts: 0 },
  saving: false,
  /** git 同步状态（设置页「同步」用） */
  git: {
    installed: true,
    version: "",
    isRepo: false,
    branch: "",
    remote: "",
    dirty: 0,
    snapshots: 0,
    latestTag: "",
    pushedTag: "",
    commitSubject: "",
    commitTime: 0,
    lastAt: 0,
    lastOk: true,
    lastMsg: "",
    busy: false,
  },
  locked: true,
  /** 库里有没有访问密码（门锁）——它现在存在库内，不在元文件里 */
  hasKey: false,
  hasRecovery: false,
  /** 密保问题（明文存着，只用于提示；答案只存派生值） */
  recoveryQuestion: "",
  /** 当前库是不是加密的（= 有没有数据库密码） */
  hasDbKey: false,
  /** 库文件状态：none（还没建库）/ plain（明文）/ encrypted（密文）/ corrupt（读不出头） */
  dbState: "none" as "none" | "plain" | "encrypted" | "corrupt",
  /** 这台电脑的凭据里有没有记住数据库密码 */
  credSaved: false,
  /** 当前构建是否带 SQLCipher（正式版为 true） */
  secure: false,
  /** 加密版必须解锁后数据库才可用 */
  dbReady: false,
  /** 打不开时的原因（加密库遇上不带 SQLCipher 的构建、库文件损坏等） */
  blocked: "",
  toast: "",
  /** 应用内确认框（替代原生 confirm） */
  dialog: null as null | {
    title: string;
    message: string;
    ok?: string;
    danger?: boolean;
    /** 需要手动输入的确认词（清除密码时用 y） */
    expect?: string;
    placeholder?: string;
  },
  mode: "read" as "read" | "edit",
});

/* --------- 应用内确认框 --------- */

let dialogAnswer: ((v: boolean) => void) | null = null;

/** 收起 / 展开左右面板，顺手记进设置，下次启动还是这个样子 */
export function togglePanel(which: "sidebar" | "inspector") {
  app.settings[which] = !app.settings[which];
  api.saveSettings(app.settings).catch(() => {});
}

/** 用自绘弹框替代 window.confirm：返回 true 表示确定 */
export function askConfirm(opts: { title: string; message: string; ok?: string; danger?: boolean }) {
  return new Promise<boolean>((resolve) => {
    dialogAnswer = resolve;
    app.dialog = opts;
  });
}

export function answerConfirm(ok: boolean) {
  const d = app.dialog;
  const fn = dialogAnswer;
  app.dialog = null;
  dialogAnswer = null;
  if (!d || !fn) return;
  if (ok && d.expect) return; // 需要输入确认词的，由 ConfirmDialog 走 answerTypedConfirm
  fn(ok);
}

/** 需要先输入确认词（如 y）才放行的确认框 */
export function askTypedConfirm(opts: { title: string; message: string; expect: string; ok?: string; placeholder?: string }) {
  return new Promise<boolean>((resolve) => {
    dialogAnswer = resolve;
    app.dialog = { ...opts, danger: true };
  });
}

/** ConfirmDialog 校验通过后回调 */
export function answerTypedConfirm(text: string) {
  const d = app.dialog;
  const fn = dialogAnswer;
  if (!d || !fn) return;
  if (text.trim().toLowerCase() !== (d.expect ?? "").toLowerCase()) return;
  app.dialog = null;
  dialogAnswer = null;
  fn(true);
}

export const activeTab = computed(() =>
  app.tabs.find((t) => t.path === app.active) ?? null
);

export const activeAttachment = computed(
  () => app.attachments.find((a) => a.path === app.activeAttach) ?? null
);

let saveTimer: number | undefined;
let draftTimer: number | undefined;
let toastTimer: number | undefined;

/* ---------------- 目录排序：设置文件之外再留一份本机副本 ----------------
 * 设置文件会在重新引导 / 重装时被重置，排序却只是「看起来」的偏好，不该跟着丢。
 * 这里把 sort 值同步到 localStorage：启动时优先恢复它。 */
const TREE_PREF_KEY = "dd.treePref.v2";
const LEGACY_TREE_PREF_KEY = "dd.treePref.v1";
let treeSaveTimer: ReturnType<typeof setTimeout> | null = null;

/** 只收 path → 有限数字，别把坏数据写进设置 */
function readIndexMap(v: unknown): Record<string, number> {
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

function writeTreePref() {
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

export function toast(msg: string) {
  app.toast = msg;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (app.toast = ""), 1800);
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

/**
 * 按「这个库本身的状态」决定怎么进：
 * 密文库 → 先数据库密码（凭据里有就直接开），再（库里有访问密码才）问访问密码；
 * 明文库 / 新库 → 不再直接打开，统一回到引导第 2 步，必须先建 / 加密成密文库。
 */
async function enterVault() {
  app.blocked = "";
  let probe;
  try {
    probe = await api.vaultProbe(app.settings.vaultPath);
  } catch (e) {
    console.warn("probe failed", e);
    probe = { path: app.settings.vaultPath, hasDb: false, dbState: "none", sqlcipher: app.secure };
  }
  app.secure = probe.sqlcipher;
  app.dbState = probe.dbState as any;
  app.hasDbKey = probe.dbState === "encrypted";

  if (probe.dbState === "corrupt") {
    app.blocked = "文档库文件读不出文件头，可能是被中断的写入或拷贝损坏了。";
    app.locked = true;
    app.view = "lock";
    return;
  }

  if (probe.dbState === "encrypted") {
    if (!app.secure) {
      app.blocked = "这个文档库是加密的，但当前版本不带 SQLCipher，打不开它。";
      app.locked = true;
      app.view = "lock";
      return;
    }
    const ok = await unlockFromCredential();
    if (!ok) {
      // 这台电脑没记着密码（或记错了）：锁屏上输数据库密码
      app.locked = true;
      app.view = "lock";
      return;
    }
    await afterDbOpen();
    return;
  }

  // 明文库 / 还没建库：一律不进工作区，回到引导把库加密出来
  app.blocked = probe.dbState === "plain" ? "这个文档库还是明文，必须先加密才能继续使用。" : "";
  app.locked = false;
  app.dbReady = false;
  app.view = "welcome";
}

/** 打开已解锁的加密库并装载目录 / 附件 */
async function loadVault() {
  await api.initVault(app.settings.vaultPath);
  await refreshTree();
  app.stats = await api.vaultStats();
  app.attachments = await api.listAttachments();
  app.dbReady = true;
}

/**
 * 重新把目录 / 附件 / 统计装进界面。
 * 解锁、加密、解密、换密码之后都要走一遍：这些动作要么清空过界面状态，
 * 要么换掉了库文件，界面里那份旧列表不能接着用。
 */
export async function reloadVault() {
  // 密文库还没用数据库密码打开时，后端每条命令都会拒绝，别刷错误
  if (app.dbState === "encrypted" && !app.dbReady) return;
  try {
    await loadVault();
  } catch (e) {
    console.warn("reload vault failed", e);
    toast("打开文档库失败：" + String(e instanceof Error ? e.message : e));
  }
}

/** 数据库打开之后：装界面、读门锁，再决定停在锁屏还是进工作区 */
async function afterDbOpen() {
  try {
    await loadVault();
  } catch (e) {
    console.warn("open vault after db failed", e);
    toast("打开文档库失败：" + String(e));
  }
  await refreshSecurity();
  if (app.hasKey) {
    app.locked = true;
    app.view = "lock";
    return;
  }
  app.locked = false;
  app.view = "workspace";
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
}

function fileExists(path: string): boolean {
  const walk = (n: TreeNode | null): boolean => {
    if (!n) return false;
    if (!n.isDir && n.path === path) return true;
    return n.children.some(walk);
  };
  return walk(app.tree);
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
function remapTreeSortIndex(oldPath: string, newPath: string | null) {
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

/* ------------------------------- 目录树 ------------------------------- */

/** 判断一个标签是不是被删掉的路径本身，或它下面的文档 */
function tabUnder(tabPath: string, path: string) {
  return tabPath === path || tabPath.startsWith(`${path}/`);
}

/** 删掉某个文档 / 文件夹后，顺手把它们占着的标签也关掉，并选一个还活着的邻居 */
function closeTabsForPaths(paths: string[]) {
  if (!paths.length) return;
  const doomed = (p: string) => paths.some((x) => tabUnder(p, x));
  if (!app.tabs.some((t) => doomed(t.path))) return;
  const oldActive = app.active;
  const oldIdx = app.tabs.findIndex((t) => t.path === oldActive);
  const kept = app.tabs.filter((t) => !doomed(t.path));
  app.tabs = kept;
  if (doomed(oldActive)) {
    const next = kept[Math.min(Math.max(oldIdx, 0), kept.length - 1)];
    app.active = next?.path ?? "";
    updateOutline(next?.content ?? "");
  }
}

/** 目录树刷新后，把磁盘上已经不存在的文档标签清掉（外部删除也管） */
function pruneTabsToTree() {
  const root = app.tree;
  if (!root) return;
  const alive = new Set<string>();
  const walk = (n: TreeNode) => {
    if (n.isDir) n.children.forEach(walk);
    else alive.add(n.path);
  };
  walk(root);
  const missing = app.tabs.filter((t) => !alive.has(t.path)).map((t) => t.path);
  if (missing.length) closeTabsForPaths(missing);
}

/** 文件夹改名 / 移动时，把标签里记录的旧路径一起换掉，别让它们变成孤儿 */
function remapTabPaths(oldPath: string, newPath: string) {
  const remap = (p: string) =>
    p === oldPath ? newPath : p.startsWith(`${oldPath}/`) ? `${newPath}${p.slice(oldPath.length)}` : p;
  for (const t of app.tabs) {
    const next = remap(t.path);
    if (next !== t.path) {
      t.path = next;
      t.title = titleOf(next);
    }
  }
  if (tabUnder(app.active, oldPath)) app.active = remap(app.active);
  if (tabUnder(app.selected, oldPath)) app.selected = remap(app.selected);
}

export async function refreshTree() {
  app.tree = await api.scanTree();
  pruneTabsToTree();
}

export async function chooseVault() {
  const dir = await api.pickFolder();
  if (!dir) return;
  await switchVault(dir);
}

/** 换文件夹后的公共收尾：存设置、清界面、清内存里的数据库密码 */
async function applyVaultPath(dir: string) {
  app.settings.vaultPath = dir;
  app.settings.recentVaults = [dir, ...app.settings.recentVaults.filter((v) => v !== dir)].slice(0, 5);
  app.settings.lastDoc = "";
  await api.saveSettings(app.settings);
  app.tabs = [];
  app.active = "";
  app.selected = "";
  app.outline = [];
  app.activeAttach = "";
  app.tree = null;
  app.mode = "read";
  app.dbReady = false;
  dbPassword = null;
  app.credSaved = false;
  app.blocked = "";
  // 换库：让后端把当前库切到新目录（密文库它不会去开，等前端按状态处理）
  await api.initVault(dir);
  // 再看文件头，判断这个文件夹里的库是什么状态
  const probe = await api.vaultProbe(dir).catch(() => null);
  if (probe) {
    app.secure = probe.sqlcipher;
    app.dbState = probe.dbState as any;
    app.hasDbKey = probe.dbState === "encrypted";
  }
}

/* ------------------------------- 文档 ------------------------------- */

export function titleOf(path: string) {
  const name = path.split("/").pop() ?? path;
  return name.replace(/\.md$/i, "");
}

export async function openDoc(path: string, focus = true, mode: "read" | "edit" = "read") {
  if (!app.tabs.some((t) => t.path === path)) {
    let content = "";
    let restored = false;
    try {
      content = await api.readDoc(path);
      // 有未保存的草稿就恢复，避免崩溃 / 误关丢字
      const draft = await api.draftGet(path).catch(() => null);
      if (draft && draft.content && draft.content !== content) {
        content = draft.content;
        restored = true;
      }
    } catch {
      content = "";
    }
    app.tabs.push({ path, title: titleOf(path), dirty: restored, content });
    if (restored) toast("已恢复未保存的草稿");
    // 「按使用频率排序」看的就是这个数：后端已经 +1，界面这份也跟着 +1，
    // 不然要到下次重载目录才反映出来
    const node = findNode(path);
    if (node && !node.isDir) node.opens = (node.opens ?? 0) + 1;
  }
  app.active = path;
  app.selected = path;
  app.mode = mode;
  app.settings.lastDoc = path;
  if (focus) app.view = "workspace";
  updateOutline(app.tabs.find((t) => t.path === path)?.content ?? "");
}

/** 切到某个已打开的标签：同步选中项、大纲、最近打开 */
export function selectTab(path: string) {
  const tab = app.tabs.find((t) => t.path === path);
  if (!tab) return;
  app.active = path;
  app.selected = path;
  app.settings.lastDoc = path;
  updateOutline(tab.content);
}

/** 关标签前先把没提交的正文落库，避免随手关掉丢字 */
async function persistTab(tab: { path: string; content: string; dirty: boolean }) {
  if (!tab.dirty) return;
  try {
    await api.writeDoc(tab.path, tab.content);
    await api.draftClear(tab.path).catch(() => {});
    tab.dirty = false;
  } catch {
    /* 存不上就留给下次 */
  }
}

export async function closeTab(path: string) {
  const i = app.tabs.findIndex((t) => t.path === path);
  if (i < 0) return;
  await persistTab(app.tabs[i]);
  const idx = app.tabs.findIndex((t) => t.path === path);
  if (idx < 0) return;
  app.tabs.splice(idx, 1);
  if (app.active === path) {
    const next = app.tabs[Math.max(0, idx - 1)];
    app.active = next?.path ?? "";
    updateOutline(next?.content ?? "");
  }
}

/** 关闭除当前标签之外的所有标签 */
export async function closeOtherTabs(path: string) {
  const keep = app.tabs.find((t) => t.path === path);
  if (!keep) return;
  await Promise.all(app.tabs.filter((t) => t !== keep).map(persistTab));
  app.tabs = [keep];
  app.active = keep.path;
  updateOutline(keep.content);
}

/** 关闭全部标签（回到空工作区） */
export async function closeAllTabs() {
  await Promise.all(app.tabs.map(persistTab));
  app.tabs = [];
  app.active = "";
  app.mode = "read";
  updateOutline("");
}

export function markDirty(path: string, content: string) {
  const tab = app.tabs.find((t) => t.path === path);
  if (!tab) return;
  // 编辑器里是 docimg://@id 的平台地址，落库统一还原成规范形式
  const canon = toStoreMd(content);
  tab.content = canon;
  tab.dirty = true;
  updateOutline(canon);
  // 先写草稿缓存（很快，防崩溃丢失），稍后再正式提交
  window.clearTimeout(draftTimer);
  draftTimer = window.setTimeout(() => {
    api.draftSave(path, canon).catch(() => {});
  }, 500);
  window.clearTimeout(saveTimer);
  // 0 = 关闭自动保存，只在 Ctrl+S / 切换文档时落库
  const sec = app.settings.autosaveSeconds ?? 2;
  if (sec > 0) saveTimer = window.setTimeout(() => saveActive(true), Math.max(500, sec * 1000));
}

export async function saveActive(silent = false): Promise<boolean> {
  const tab = activeTab.value;
  if (!tab || !tab.dirty) return true;
  app.saving = true;
  try {
    await api.writeDoc(tab.path, tab.content);
    await api.draftClear(tab.path).catch(() => {});
    tab.dirty = false;
    if (!silent) toast("已保存");
    return true;
  } catch (e) {
    console.error(e);
    toast("保存失败");
    return false;
  } finally {
    app.saving = false;
  }
}

export async function saveAll() {
  for (const t of app.tabs) {
    if (!t.dirty) continue;
    try {
      await api.writeDoc(t.path, t.content);
      await api.draftClear(t.path).catch(() => {});
      t.dirty = false;
    } catch {
      /* 留待用户手动保存 */
    }
  }
}

/* ------------------------------- 导出为 Markdown ------------------------------- */

/** 把整库解密导出成普通 Markdown（正文 .md + 附件按扩展名落盘） */
export async function exportToFolder(dest: string) {
  await saveAll();
  const r = await api.exportDocs(dest);
  toast(`已导出 ${r.docs} 篇文档、${r.files} 个附件`);
}

/* ------------------------------- 新建 / 重命名 / 移动 / 删除 ------------------------------- */

export function parentOf(path: string) {
  return path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
}

/** 当前选中的文件夹：若选中的是文件则取其父目录 */
export function currentFolder() {
  if (!app.selected) return "";
  const node = findNode(app.selected);
  if (node?.isDir) return node.path;
  return parentOf(app.selected);
}

export function findNode(path: string, n: TreeNode | null = app.tree): TreeNode | null {
  if (!n) return null;
  if (n.path === path) return n;
  for (const c of n.children) {
    const hit = findNode(path, c);
    if (hit) return hit;
  }
  return null;
}

export async function newDoc(folder = currentFolder()) {
  const base = "未命名文档";
  let name = `${base}.md`;
  let i = 1;
  while (findNode(folder ? `${folder}/${name}` : name)) name = `${base} ${++i}.md`;
  const path = await api.createDoc(folder, name);
  await refreshTree();
  await openDoc(path, true, "edit");
  // 不发系统弹框：直接建出来，名字在侧栏里就地改成想要的
  app.renaming = path;
}

/** 切换文档库：保存未保存改动，清空标签页，再按目标库的状态决定怎么进 */
export async function switchVault(path: string) {
  if (!path || path === app.settings.vaultPath) return;
  await saveAll();
  await applyVaultPath(path);
  await refreshKeyState();

  // 新目录（还没有库文件）：走一遍引导流程
  if (app.dbState === "none") {
    app.settings.onboarded = false;
    await api.saveSettings(app.settings);
    app.view = "welcome";
    toast("这是个新文件夹，先走一遍引导");
    return;
  }

  await enterVault();
  if (app.dbState === "encrypted" && app.view === "lock") {
    toast("已切换文档库 · 这个库是加密的，先输数据库密码");
  } else if (app.dbState === "plain") {
    toast("这个库还是明文，必须先加密才能使用");
  } else if (app.view === "workspace") {
    toast("已切换文档库");
  }
}

/** 在资源管理器中打开 documents 文件夹 */
export async function revealVault() {
  await api.openExternal("");
}

/** 把当前文档正文复制到系统剪贴板 */
export async function copyDocText() {
  const t = activeTab.value;
  if (!t) {
    toast("先打开一篇文档");
    return;
  }
  const ok = await copyText(t.content);
  toast(ok ? `已复制全文 · ${t.content.length} 字符` : "复制失败：剪贴板不可用");
}

/** 文件/文件夹名里去不掉的字符 */
function safeFileName(name: string) {
  return name.replace(/[\\/:*?"<>|\r\n]/g, "_").trim() || "file";
}

/** 把指定文档导出为 .md 文件到用户选的位置，图片落到同级 assets/（库里原件不动） */
export async function exportDoc(path?: string) {  const t = path && path !== activeTab.value?.path ? null : activeTab.value;
  const target = path ?? t?.path;
  if (!target) {
    toast("先打开一篇文档");
    return;
  }
  const tab = app.tabs.find((x) => x.path === target);
  if (tab?.dirty && app.active === target) await saveActive(true);
  const name = safeFileName((tab?.title || titleOf(target)).replace(/\.md$/i, ""));
  const dest = await api.pickSaveMarkdown(name);
  if (!dest) return;

  const sep = dest.includes("\\") ? "\\" : "/";
  const folder = dest.slice(0, dest.lastIndexOf(sep));
  let content = tab?.content ?? (await api.readDoc(target));

  // 正文里的 docimg://@<id> 换成 assets/<文件名>，图片真正落到磁盘上
  const ids = Array.from(new Set(Array.from(content.matchAll(/docimg:\/\/@([0-9A-Za-z_-]+)/g), (m) => m[1])));
  const outDir = `${folder}${sep}assets`;
  const map = new Map<string, string>();
  for (const id of ids) {
    const att = app.attachments.find((a) => a.id === id);
    const fileName = safeFileName(att?.name || `${id}.png`);
    try {
      await api.writeAttachmentFile(id, `${outDir}${sep}${fileName}`);
      map.set(id, `assets/${encodeURI(fileName)}`);
    } catch {
      toast(`图片 ${fileName} 导出失败`);
    }
  }
  if (map.size) {
    content = content.replace(/docimg:\/\/@([0-9A-Za-z_-]+)/g, (all, id: string) => map.get(id) ?? all);
  }

  await api.writeTextFile(dest, content);
  toast(map.size ? `已导出 Markdown 与 ${map.size} 张图片` : "已导出 Markdown");
}

/** 把一个文件夹连同子目录、正文、引用到的附件一起导出；库里原件不动 */
export async function exportFolder(path: string) {
  const name = path.split("/").pop() || "文件夹";
  const dest = await api.pickFolder(`导出「${name}」到哪个文件夹`);
  if (!dest) return;

  // 导出读的是数据库里的正文，先把还没落盘的编辑写回去
  try {
    if (app.active && app.tabs.some((t) => t.path === app.active && t.dirty)) {
      await saveActive(true);
    }
    for (const t of app.tabs) {
      if (!t.dirty || t.path === app.active) continue;
      await api.writeDoc(t.path, t.content);
      t.dirty = false;
    }
  } catch (e) {
    toast(`导出前保存失败：${e instanceof Error ? e.message : e}`);
    return;
  }

  try {
    const r = await api.exportFolder(path, dest);
    const extra = r.files ? `、${r.files} 个附件` : "";
    toast(r.docs ? `已导出「${name}」· ${r.docs} 篇文档${extra}` : `已导出空文件夹「${name}」`);
  } catch (e) {
    toast(`导出「${name}」失败：${e instanceof Error ? e.message : e}`);
  }
}

/** 当前（或指定）文档先落盘，再返回它可用的 path / title / 文件名 */
async function prepareExport(path?: string) {
  const target = path ?? activeTab.value?.path;
  if (!target) {
    toast("先打开一篇文档");
    return null;
  }
  const tab = app.tabs.find((x) => x.path === target);
  if (tab?.dirty) {
    // 导的是别的标签时也要先落盘，不然导出的还是上一次保存的内容
    if (app.active === target) await saveActive(true);
    else {
      await api.writeDoc(target, tab.content);
      tab.dirty = false;
    }
  }
  const title = tab?.title || titleOf(target);
  return { path: target, title, base: safeFileName(title.replace(/\.md$/i, "")) };
}

/** 正在进行的导出（后台线程跑，界面照常能用；进度条靠后端 export-progress 事件推） */
export const exportJob = ref<null | { kind: "html" | "pdf"; stage: string; pct: number }>(null);

/** 附件导入 / 另存 / 打开的后台任务（Rust 端在阻塞线程池里做，前端只显示进度） */
export const transferJob = ref<null | {
  kind: "import" | "save" | "open";
  stage: string;
  name: string;
  done: number;
  total: number;
}>(null);

let transferTimer: number | undefined;

export function applyAttachmentTransfer(p: {
  kind: string;
  stage: string;
  done: number;
  total: number;
  name: string;
}) {
  const total = Math.max(1, p.total);
  const done = Math.min(total, Math.max(0, p.done));
  const prev = transferJob.value;
  transferJob.value = {
    kind: (["import", "save", "open"].includes(p.kind) ? p.kind : "import") as "import" | "save" | "open",
    stage: p.stage || "处理中",
    name: p.name || prev?.name || "",
    done,
    total,
  };
  window.clearTimeout(transferTimer);
  if (done >= total) {
    transferTimer = window.setTimeout(() => {
      transferJob.value = null;
    }, 900);
  }
}

/** 导出为 HTML（单文件，图片内联，可直接发给人看） */
export async function exportDocAsHtml(path?: string) {
  if (exportJob.value) {
    toast("上一份还在导出，等它完成再导");
    return;
  }
  const doc = await prepareExport(path);
  if (!doc) return;
  const dest = await api.pickSaveRich(doc.base, "html");
  if (!dest) return;
  exportJob.value = { kind: "html", stage: "准备导出", pct: 2 };
  try {
    const md = await api.readDoc(doc.path);
    exportJob.value = { kind: "html", stage: "渲染图表", pct: 6 };
    const mermaid = await renderMermaidForExport(md);
    await api.exportDocHtml(doc.path, doc.title, dest, md, mermaid);
    toast("已导出 HTML，图片已内联");
  } catch (e) {
    toast(`导出 HTML 失败：${e}`);
  } finally {
    exportJob.value = null;
  }
}

/** 导出为 PDF（本机 Edge 无头打印，A4、无页眉页脚） */
export async function exportDocAsPdf(path?: string) {
  if (exportJob.value) {
    toast("上一份还在导出，等它完成再导");
    return;
  }
  const doc = await prepareExport(path);
  if (!doc) return;
  const dest = await api.pickSaveRich(doc.base, "pdf");
  if (!dest) return;
  exportJob.value = { kind: "pdf", stage: "准备导出", pct: 2 };
  try {
    const md = await api.readDoc(doc.path);
    exportJob.value = { kind: "pdf", stage: "渲染图表", pct: 6 };
    const mermaid = await renderMermaidForExport(md);
    await api.exportDocPdf(doc.path, doc.title, dest, md, mermaid);
    toast("已导出 PDF");
  } catch (e) {
    toast(`导出 PDF 失败：${e}`);
  } finally {
    exportJob.value = null;
  }
}

/** 把当前文档复制成同目录的副本并打开 */
export async function duplicateActive() {
  const t = activeTab.value;
  if (!t) {
    toast("先打开一篇文档");
    return;
  }
  const dir = parentOf(t.path);
  const base = titleOf(t.path);
  const path = await api.createDoc(dir, `${base} 副本.md`);
  await api.writeDoc(path, t.content);
  await refreshTree();
  await openDoc(path, true, "edit");
  toast("已复制为副本");
}

/** 从磁盘导入 Markdown 文件到指定文件夹（默认当前文件夹） */
export async function importDocs(folder?: string) {
  const files = await api.pickMarkdownFiles();
  if (!files.length) return;
  const dir = folder ?? currentFolder();
  const imported = await api.importDocs(files, dir);
  await refreshTree();
  if (imported[0]) await openDoc(imported[0], true, "edit");
  toast(imported.length > 1 ? `已导入 ${imported.length} 篇文档` : "已导入文档");
}

export async function newFolder(folder = currentFolder()) {
  const base = "新建文件夹";
  let name = base;
  let i = 1;
  while (findNode(folder ? `${folder}/${name}` : name)) name = `${base} ${++i}`;
  const path = await api.createDir(folder, name);
  await refreshTree();
  // 新建的文件夹直接成为当前目录：接着「新建文档」「导入」都落在它里面，
  // 不用再点一下把它选中（侧栏那边也会把它展开并高亮）
  app.selected = path;
  // 同样不发弹框，直接进入改名状态
  app.renaming = path;
}

/** 进入行内改名状态（侧栏里那一行变成输入框） */
export function rename(path: string, _currentName?: string) {
  app.renaming = path;
}

export function cancelRename() {
  app.renaming = "";
}

/** 保存文档标签（属性页里增删） */
export async function saveDocTags(path: string, tags: string[]) {
  try {
    await api.setDocTags(path, tags);
    await refreshTree();
  } catch (e) {
    console.error(e);
    toast("标签保存失败");
  }
}

/** 加 / 取消星标 */
export async function toggleDocStar(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.starred;
  try {
    await api.setDocStar(path, next);
    await refreshTree();
  } catch (e) {
    console.error(e);
    toast("星标保存失败");
  }
}

/** 标记 / 取消「可被 API 调用」 */
export async function toggleDocApi(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.api;
  try {
    await api.setDocApi(path, next);
    await refreshTree();
    toast(next ? "已开放接口调用" : "已关闭接口调用");
  } catch (e) {
    console.error(e);
    toast("接口标记保存失败");
  }
}

/** 单篇：允不允许拷走正文（关掉时下载一并关掉，下载出来的也是正文） */
export async function toggleDocApiCopy(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.apiCopy;
  try {
    await api.setDocApiCopy(path, next);
    await refreshTree();
    toast(next ? "已允许拷贝正文" : "已关闭拷贝，同时关闭下载");
  } catch (e) {
    console.error(e);
    toast("拷贝设置保存失败");
  }
}

/** 单篇：允不允许下载原文件与附件（打开时顺手打开拷贝） */
export async function toggleDocApiDownload(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.apiDownload;
  try {
    await api.setDocApiDownload(path, next);
    await refreshTree();
    toast(next ? "已允许下载原文件与附件" : "已关闭下载，只能拷正文");
  } catch (e) {
    console.error(e);
    toast("下载设置保存失败");
  }
}

/** 行内改名提交；空名/同名就当成取消，扩展名自动补 */
export async function commitRename(path: string, raw: string) {
  const value = raw.trim();
  app.renaming = "";
  if (!value) return;
  const node = findNode(path);
  if (!node) return;
  const isDir = node.isDir;
  const name = isDir || /\.(md|markdown)$/i.test(value) ? value : `${value}.md`;
  if (name === node.name) return;
  try {
    const newPath = await api.renamePath(path, name);
    remapTabPaths(path, newPath);
    remapTreeSortIndex(path, newPath);
    await refreshTree();
  } catch (e) {
    toast(String(e).replace(/^Error: /, ""));
  }
}

export async function move(path: string, targetDir: string) {
  const newPath = await api.movePath(path, targetDir);
  remapTabPaths(path, newPath);
  // 换了父目录，旧的 sort 值不再有意义，丢掉让它排到新位置末尾
  remapTreeSortIndex(path, null);
  await refreshTree();
  toast("已移动");
}

export async function remove(path: string) {
  const node = findNode(path);
  const label = node?.isDir ? "文件夹" : "文档";
  const ok = await askConfirm({
    title: `删除${label}`,
    message: `「${node?.name ?? path}」删除后不可撤销，只被它引用的图片会一起删掉。`,
    ok: "删除",
    danger: true,
  });
  if (!ok) return;
  const gone = await api.deletePath(path);
  closeTabsForPaths([path]);
  app.selected = "";
  remapTreeSortIndex(path, null);
  await refreshTree();
  if (gone.length) {
    await refreshAttachments();
    toast(`已删除，并清掉 ${gone.length} 个不再被引用的附件`);
  } else {
    toast("已删除");
  }
}

/** 批量删除（一次确认） */
export async function removeMany(paths: string[]) {
  if (!paths.length) return;
  const ok = await askConfirm({
    title: `删除 ${paths.length} 项`,
    message: "文件夹会连同内部内容一起删除，只被它们引用的图片也会一起删掉。此操作不可撤销。",
    ok: "删除",
    danger: true,
  });
  if (!ok) return;
  let gone = 0;
  for (const p of paths) gone += (await api.deletePath(p)).length;
  closeTabsForPaths(paths);
  app.selected = "";
  for (const p of paths) remapTreeSortIndex(p, null);
  await refreshTree();
  if (gone) {
    await refreshAttachments();
    toast(`已删除 ${paths.length} 项，顺带清掉 ${gone} 个无人引用的附件`);
  } else {
    toast(`已删除 ${paths.length} 项`);
  }
}

/* ------------------------------- 大纲 / 统计 ------------------------------- */

export function updateOutline(md: string) {
  // 统一换行：从外部导入的 Markdown 常带 CRLF，不归一化会把行尾 \r 当成正文
  const lines = md.replace(/\r\n?/g, "\n").split("\n");
  const out: { level: number; text: string; id: string }[] = [];
  let inCode = false;
  lines.forEach((line, i) => {
    if (line.trim().startsWith("```")) inCode = !inCode;
    if (inCode) return;
    const m = /^(#{1,6})\s+(.*)$/.exec(line);
    if (m) {
      const text = m[2].replace(/[*`]/g, "").replace(/\s*#+\s*$/, "").trim();
      if (text) out.push({ level: m[1].length, text, id: `h-${i}` });
    }
  });
  app.outline = out;
}

export function docStats(md: string) {
  const plain = md
    .replace(/```[\s\S]*?```/g, "")
    .replace(/[#>*_`~\-\[\]()!]/g, " ")
    .replace(/https?:\/\/\S+/g, " ");
  const cjk = (plain.match(/\p{Script=Han}/gu) ?? []).length;
  const words = plain.split(/\s+/).filter((w) => w && !/\p{Script=Han}/u.test(w)).length;
  return { words: cjk + words, lines: md.split("\n").length };
}

/* ------------------------------- 附件 ------------------------------- */

export async function refreshAttachments() {
  app.attachments = await api.listAttachments();
  const out: Record<string, number> = {};
  for (const a of app.attachments) {
    const n = a.refs ?? 0;
    out[a.id || a.rel] = n;
  }
  app.attachRefs = out;
}

/**
 * 后台线程算完引用数后推过来：更新计数，附件面板据此标「未引用」
 * 载荷是 [附件 id, 被多少篇文档引用] 的数组
 */
export function applyAttachmentRefs(pairs: [string, number][]) {
  if (!pairs?.length) return;
  const out = { ...app.attachRefs };
  for (const [id, n] of pairs) out[id] = n;
  app.attachRefs = out;
  app.attachments = app.attachments.map((a) => {
    const n = a.id ? out[a.id] : out[a.rel];
    return typeof n === "number" && n !== a.refs ? { ...a, refs: n } : a;
  });
}

export async function uploadAttachments() {
  const files = await api.pickFiles();
  if (!files.length) return;
  const added = await api.importAttachments(files);
  await refreshAttachments();
  if (added.length) app.activeAttach = added[0].path;
  toast(`已导入 ${added.length} 个附件`);
}

export function attachmentMarkdown(a: Attachment, alt = "") {
  if (a.kind === "image") return `![${alt || a.name}](${a.rel})`;
  return `[${a.name}](${a.rel})`;
}

/**
 * 从附件库把附件插进当前文档。
 * 编辑器在场时接光标；附件库单独占一屏时编辑器已卸载，就接到正文末尾。
 */
export async function insertAttachmentIntoActiveDoc(a: Attachment): Promise<boolean> {
  const tab = activeTab.value;
  if (!tab) {
    toast("先打开一篇文档");
    return false;
  }
  const id = a.id ?? "";
  if (!id) {
    toast("这个附件没有 id，无法插入");
    return false;
  }
  if (el.hasEditor()) {
    const ok =
      a.kind === "image"
        ? el.insertImage(api.attachmentUrl(id), a.name)
        : el.insertAttachmentBlock(id, a.name);
    if (!ok) {
      toast("插入失败：编辑器未就绪");
      return false;
    }
    toast(`已插入：${a.name}`);
    return true;
  }

  const md = attachmentMarkdown(a);
  const body = `${tab.content.replace(/\s*$/, "")}${tab.content.trim() ? "\n\n" : ""}${md}\n`;
  markDirty(tab.path, body);
  if (!(await saveActive(true))) return false;
  toast(`已插入到《${tab.title}》`);
  return true;
}

/** 在光标处插入 markdown 片段（编辑器就绪后生效） */
export function insertIntoDoc(text: string) {
  if (!el.insertText(text)) toast("先切到编辑模式再插入");
}

/* --------------------------- 密码与门锁（库内 + 凭据） --------------------------- */

const enc = new TextDecoder();
const dec = new TextEncoder();

function b64(buf: ArrayBuffer | ArrayBufferView) {
  const arr = buf instanceof Uint8Array ? buf : new Uint8Array(buf as ArrayBuffer);
  return btoa(String.fromCharCode(...arr));
}

async function pbkdf2(pwd: string, salt: string, iterations: number): Promise<ArrayBuffer> {
  const key = await crypto.subtle.importKey("raw", dec.encode(pwd), "PBKDF2", false, ["deriveBits"]);
  return crypto.subtle.deriveBits(
    { name: "PBKDF2", salt: dec.encode(salt), iterations, hash: "SHA-256" },
    key,
    256
  );
}

export async function deriveHash(pwd: string, salt: string, iterations: number) {
  return b64(await pbkdf2(pwd, salt, iterations));
}

const ITER = 210000;
const newSalt = () => b64(crypto.getRandomValues(new Uint8Array(16)));
/** 密保答案规范化：去空白、不分大小写 */
const normAnswer = (s: string) => s.trim().toLowerCase();

/**
 * 本次进程里唯一留着的明文密码：数据库密码。
 * 访问密码、密保问题与答案的派生值都只存在库内的 security 表，不在任何元文件里。
 */
let dbPassword: string | null = null;

export function dbUnlocked() {
  return !!dbPassword;
}

/** 读库里的门锁（访问密码 / 密保）并同步到界面状态；库必须已经打开 */
export async function refreshSecurity(): Promise<Security | null> {
  const s = await api.securityGet().catch(() => null);
  if (s) cachedSecurity = s;
  app.hasKey = !!s?.accessHash;
  app.hasRecovery = !!s?.recHash;
  app.recoveryQuestion = s?.recQuestion ?? "";
  return s;
}

/** 重新判断当前数据文件夹里那个库的状态（切换目录 / 引导时用） */
export async function refreshKeyState(): Promise<VaultProbe | null> {
  const probe = await api.vaultProbe(app.settings.vaultPath || undefined).catch(() => null);
  if (!probe) return null;
  app.secure = probe.sqlcipher;
  app.dbState = probe.dbState as any;
  app.hasDbKey = probe.dbState === "encrypted";
  app.credSaved = probe.dbState === "encrypted" ? !!(await api.credGet().catch(() => null)) : false;
  // 明文库不能打开读门锁了：数据库必须加密，等引导里加密完再读 security
  if (probe.dbState !== "encrypted") app.hasKey = false;
  return probe;
}

/** 最近一次读到的门锁记录（库关着时校验密码就靠它，不然会被误判成密码错） */
let cachedSecurity: Security | null = null;

/** 校验访问密码；库没打开时先自己把连接找回来，再拿门锁记录比 */
export async function verifyAccess(pwd: string) {
  let s = await api.securityGet().catch(() => null);
  if (!s && app.dbState === "encrypted") {
    // 锁屏时后端连接是关着的：先用这台机器记住的数据库密码把库重开一次
    if (await unlockFromCredential().catch(() => false)) {
      s = await api.securityGet().catch(() => null);
    }
    if (!s && cachedSecurity) {
      // 连不上库但门锁记录在手上：就地比哈希，别把「读不到」当成「密码错」
      s = cachedSecurity;
      const ok = b64(await pbkdf2(pwd, s.accessSalt ?? "", s.accessIter ?? ITER)) === s.accessHash;
      return ok;
    }
  }
  if (!s?.accessSalt || !s.accessHash) return false;
  return b64(await pbkdf2(pwd, s.accessSalt, s.accessIter ?? ITER)) === s.accessHash;
}

/** 设 / 改访问密码，顺手可以带一对密保；两者都写进库里的 security 表 */
export async function setAccessPassword(
  pwd: string,
  opts: { question?: string; answer?: string } = {}
) {
  if (pwd.length < 8) throw new Error("访问密码至少 8 位");
  const cur = (await api.securityGet().catch(() => null)) ?? { createdAt: Date.now() };
  const salt = newSalt();
  const s: Security = {
    ...cur,
    createdAt: cur.createdAt || Date.now(),
    accessSalt: salt,
    accessHash: b64(await pbkdf2(pwd, salt, ITER)),
    accessIter: ITER,
  };
  if (opts.question && opts.answer) {
    const recSalt = newSalt();
    s.recQuestion = opts.question.trim();
    s.recSalt = recSalt;
    s.recIter = ITER;
    s.recHash = b64(await pbkdf2(normAnswer(opts.answer), recSalt, ITER));
  }
  await api.securitySet(s);
  await refreshSecurity();
}

/**
 * 清除访问密码（连带密保，因为没密码可找回了）。
 * 调用方必须先验过原密码、并拿到手打 y 的确认。
 */
export async function clearAccessPassword() {
  const cur = await api.securityGet().catch(() => null);
  if (!cur) return;
  await api.securitySet({ createdAt: cur.createdAt || Date.now() });
  app.hasKey = false;
  app.hasRecovery = false;
  app.recoveryQuestion = "";
  app.locked = false;
  app.settings.lockOnStart = false;
  await api.saveSettings(app.settings);
  app.view = "workspace";
  toast("访问密码已清除 · 数据库密码与文档库未受影响");
}

/** 设 / 换密保问题（只用于找回访问密码） */
export async function saveRecovery(question: string, answer: string) {
  if (!question.trim()) throw new Error("先把问题写上");
  if (normAnswer(answer).length < 2) throw new Error("答案至少 2 个字");
  const cur = (await api.securityGet().catch(() => null)) ?? { createdAt: Date.now() };
  if (!cur.accessHash) throw new Error("先设一个访问密码，密保是给它用的");
  const recSalt = newSalt();
  const s: Security = {
    ...cur,
    recQuestion: question.trim(),
    recSalt,
    recIter: ITER,
    recHash: b64(await pbkdf2(normAnswer(answer), recSalt, ITER)),
  };
  await api.securitySet(s);
  app.hasRecovery = true;
  app.recoveryQuestion = s.recQuestion ?? "";
  toast("密保已保存 · 它跟密码一起存在这个文档库里");
}

export async function clearRecovery() {
  const cur = await api.securityGet().catch(() => null);
  if (!cur) return;
  const s: Security = { ...cur };
  delete s.recQuestion;
  delete s.recSalt;
  delete s.recHash;
  delete s.recIter;
  await api.securitySet(s);
  app.hasRecovery = false;
  app.recoveryQuestion = "";
  toast("密保已清除");
}

/** 密保找回：答对答案就直接换掉访问密码，不碰数据库密码，也不动库 */
export async function resetAccessByRecovery(answer: string, newPwd: string) {
  if (newPwd.length < 8) throw new Error("至少 8 位");
  const s = await api.securityGet().catch(() => null);
  if (!s?.recSalt || !s.recHash) throw new Error("这个库没设密保，只能用数据库密码清除访问密码");
  const ok = b64(await pbkdf2(normAnswer(answer), s.recSalt, s.recIter ?? ITER)) === s.recHash;
  if (!ok) throw new Error("答案不对");
  await setAccessPassword(newPwd);
  return true;
}

/* --------------------------- 数据库密码（凭据 + rekey） --------------------------- */

/** 把数据库密码记进这台电脑的凭据管理器；存不下就明说，别让用户下次干瞪眼 */
async function rememberDbPassword(pwd: string): Promise<boolean> {
  try {
    await api.credSet(pwd);
    app.credSaved = true;
    return true;
  } catch (e) {
    app.credSaved = false;
    toast("这台电脑没记下数据库密码：" + String(e instanceof Error ? e.message : e) + " · 下次启动要手输");
    return false;
  }
}

/**
 * 给明文库设数据库密码：整库加密，口令同时记进这台电脑的凭据管理器。
 * 加密后「删掉任何文件都不会露出明文」——密码只在你脑子里和系统凭据里。
 */
export async function setDbPassword(pwd: string, remember = true) {
  if (pwd.length < 8) throw new Error("数据库密码至少 8 位");
  // 只看当前这个文件夹的库文件头：全局 dbState 可能被上一次自动开库的探测覆盖过，不能拿来当依据
  const probe = await api.vaultProbe(app.settings.vaultPath || undefined).catch(() => null);
  const already = probe ? probe.dbState === "encrypted" : app.dbState === "encrypted";
  if (already) throw new Error("库已经是加密的，换密码请用「更换」");
  await api.encryptDb(pwd);
  dbPassword = pwd;
  app.hasDbKey = true;
  app.dbState = "encrypted";
  app.dbReady = true;
  if (remember) {
    await rememberDbPassword(pwd);
  } else {
    await api.credClear().catch(() => {});
    app.credSaved = false;
  }
  await reloadVault();
  toast(remember ? "文档库已加密 · 密码也记在这台电脑上" : "文档库已加密 · 这台电脑没有记密码");
}

/** 换数据库密码：整库用新口令重新加密（rekey），旧口令我直接作废 */
export async function changeDbPassword(oldPwd: string, newPwd: string, remember = true) {
  if (newPwd.length < 8) throw new Error("新密码至少 8 位");
  await api.changeDbPassword(oldPwd, newPwd);
  dbPassword = newPwd;
  app.dbState = "encrypted";
  app.hasDbKey = true;
  if (remember) {
    await rememberDbPassword(newPwd);
  } else {
    await api.credClear().catch(() => {});
    app.credSaved = false;
  }
  await reloadVault();
  toast("数据库密码已更换 · 整库已重新加密");
}

/** 输对数据库密码才开库；开库后读库里的门锁，有访问密码就交给锁屏那一关 */
export async function unlockWithDbPassword(pwd: string) {
  await api.unlockDb(pwd);
  dbPassword = pwd;
  app.dbReady = true;
  app.dbState = "encrypted";
  app.hasDbKey = true;
  if (!app.credSaved) {
    await rememberDbPassword(pwd);
  }
  await refreshSecurity();
}

/** 凭据里记着这台机器的数据库密码：静默开库。没有或失效返回 false */
export async function unlockFromCredential(): Promise<boolean> {
  const p = await api.credGet().catch(() => null);
  if (!p) return false;
  try {
    await api.unlockDb(p);
  } catch {
    // 记着的那份打不开（库换过密码 / 被拷到了别的库）：删掉它，转手输
    await api.credClear().catch(() => {});
    app.credSaved = false;
    return false;
  }
  dbPassword = p;
  app.dbReady = true;
  app.credSaved = true;
  await refreshSecurity();
  return true;
}

/** 锁屏回到主解锁页时，用内存里的口令把库重新连上（不用再输长密码） */
export async function resumeEncryptedDb(): Promise<boolean> {
  if (app.dbState !== "encrypted" || app.dbReady) return true;
  if (!dbPassword) return false;
  try {
    await api.unlockDb(dbPassword);
  } catch {
    dbPassword = null;
    return false;
  }
  app.dbReady = true;
  return true;
}

/** 忘掉这台电脑记住的数据库密码（库本身不动，下次要手输） */
export async function forgetDevicePassword() {
  await api.credClear().catch(() => {});
  app.credSaved = false;
  toast("已清除这台电脑记住的数据库密码 · 下次需要手输");
}

/* --------------------------- 引导 / 进入 / 锁定 --------------------------- */

/**
 * 克隆完一个已有仓库后，先把库里那份设置读回来。
 *
 * 设置文件（`.desktopdocs/desktopdocs.cfg`）跟着库一起进备份，所以快照里就带着上次的
 * 排序、外观、朗读、备份策略。以前克隆完直接沿用内存里的默认设置，一保存就把快照
 * 那份覆盖成默认——排序退回拼音序，配置也得重设一遍。这里改成：库里的为准，
 * 只保留必须由本机重新决定的几项（数据文件夹、引导是否走完）。
 */
export async function adoptVaultSettings(dir: string, patch: Partial<Settings> = {}) {
  const snap = await api.loadSettings().catch(() => null);
  if (!snap) return;
  app.settings = {
    ...snap,
    ...patch,
    vaultPath: dir,
    recentVaults: [dir, ...(snap.recentVaults ?? []).filter((v) => v !== dir)].slice(0, 5),
    onboarded: false,
  };
  app.settings.treeSortIndex = readIndexMap(app.settings.treeSortIndex);
  // 本机副本也换成库里的顺序，免得下次启动又被旧副本顶回去
  writeTreePref();
  applyTheme(app.settings.theme);
  applyAppearance();
}

/** 首次配置：先记住数据文件夹，再判断这个文件夹里的库是什么状态 */
export async function chooseOnboardVault(dir: string) {
  app.settings.vaultPath = dir;
  app.settings.recentVaults = [dir, ...app.settings.recentVaults.filter((v) => v !== dir)].slice(0, 5);
  // 走到这一步 Git 克隆已经结束，目标文件夹肯定不是空的：
  // 现在才建 documents / attachments / .desktopdocs 和设置文件，下一步加密数据库才有地方落库。
  await api.saveSettings(app.settings);
  await api.initVault(dir);
  dbPassword = null;
  // 换了文件夹：上一把库的「已打开」不能算数，等这里重新拿到钥匙再说
  app.dbReady = false;
  await refreshKeyState();
}

/** 数据库打开之后把库装进界面（加密构建用） */
export async function openVaultAfterDb() {
  await afterDbOpen();
}

/** 从设置里重新走一遍首次配置（不动数据，只重开引导） */
export async function restartOnboarding() {
  app.settings.onboarded = false;
  await api.saveSettings(app.settings);
  app.view = "welcome";
}

/** 首次配置收尾：落主题、标记已完成，再按库状态进工作区 / 锁屏 */
export async function completeOnboarding(theme: "light" | "dark", accessVerified = false) {
  app.settings.theme = theme;
  app.settings.onboarded = true;
  applyTheme(theme);
  await api.saveSettings(app.settings);

  // 配置走完把首页数据重新装一遍：不重装的话左侧是空的，还得手动点「重载数据」
  if (app.settings.vaultPath && (app.dbState !== "encrypted" || app.dbReady)) {
    try {
      await loadVault();
      await refreshSecurity();
      await refreshGit();
    } catch (e) {
      console.warn("onboarding load vault failed", e);
    }
  }

  // 刚才在引导里亲手输过访问密码（或刚设完），就不用再锁一次让人重输
  if (app.hasKey && !accessVerified) {
    app.locked = true;
    app.view = "lock";
    return;
  }
  app.locked = false;
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
  app.view = "workspace";
  toast("配置完成，可以开始写了");
}

/** 用访问密码进门（库此时已经打开） */
export async function unlockAccess(pwd: string): Promise<boolean> {
  const ok = await verifyAccess(pwd);
  if (!ok) return false;
  app.locked = false;
  app.view = "workspace";
  // 锁定时目录 / 附件 / 统计都被清空了，进门之后必须重新装一遍，
  // 否则左侧是空的（库本身没问题，只是界面没再问后端要一次）
  await reloadVault();
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
  return true;
}

/** 已经用数据库密码证明过身份时，直接清掉访问密码入口 */
export async function clearAccessByDb() {
  await clearAccessPassword();
}

/** 锁定：只清后端连接与界面；数据库密码留在内存里，下次输访问密码就能重连 */
export async function lockNow() {
  // 没有访问密码就没有解锁的门：这种库不做「锁定」这个动作
  if (!app.hasKey) return;
  if (app.dbState === "encrypted") {
    await saveAll();
    // 有访问密码：后端只关连接、口令留在内存，解锁时读门锁才打得开库
    // 没有访问密码：口令一起丢掉，否则「锁定」点一下就能被静默重连，等于没锁
    await api.lockDb(!!app.hasKey).catch(() => {});
    app.dbReady = false;
    if (!app.hasKey) dbPassword = null;
  }
  app.tabs = [];
  app.active = "";
  app.selected = "";
  app.outline = [];
  app.tree = null;
  app.attachments = [];
  app.activeAttach = "";
  app.stats = { docs: 0, size: 0, attachments: 0, drafts: 0 };
  app.locked = true;
  app.view = "lock";
}

/**
 * 进设置页的唯一入口：库锁着的时候一律不开。
 * 设置里有库路径、附件、索引、凭据这些该遮起来的东西，锁屏状态下从标题栏齿轮、
 * Ctrl+, 或命令面板随手点进去，等于给锁开了个后门。
 */
export function openSettings() {
  if (app.locked || app.view === "lock" || app.view === "welcome") return;
  app.view = "settings";
}

let idleTimer: number | undefined;
export function touchActivity() {
  window.clearTimeout(idleTimer);
  const mins = app.settings.autoLockMinutes;
  // 只有设了访问密码才有「锁」这回事：没密码的库不做空闲锁定
  if (!mins || !app.hasKey || app.locked) return;
  idleTimer = window.setTimeout(() => lockNow(), mins * 60 * 1000);
}

export { enc };

/* ------------------------------- Git 同步 ------------------------------- */

/** 读一次仓库状态（没启用 git 就清空） */
export async function refreshGit() {
  if (!app.settings.gitEnabled) {
    app.git.isRepo = false;
    app.git.dirty = 0;
    app.git.snapshots = 0;
    app.git.latestTag = "";
    app.git.pushedTag = "";
    app.git.remote = "";
    return;
  }
  try {
    const [info, st] = await Promise.all([api.gitProbe(), api.gitRepoState()]);
    app.git.installed = info.installed;
    app.git.version = info.version;
    app.git.isRepo = st.isRepo;
    app.git.branch = st.branch;
    app.git.remote = st.remote;
    app.git.dirty = st.dirty;
    app.git.snapshots = st.snapshots;
    app.git.latestTag = st.latestTag;
    app.git.pushedTag = st.pushedTag;
    app.git.commitSubject = st.commitSubject;
    app.git.commitTime = st.commitTime;
    const last = await api.gitLastSync().catch(() => null);
    if (last) {
      app.git.lastAt = last.at;
      app.git.lastOk = last.ok;
      app.git.lastMsg = last.message;
    }
  } catch (e) {
    console.warn("git state failed", e);
  }
}

/** 立即备份：打一个快照（孤儿提交 + 标签），开了推送就推上去 */
export async function snapshotNow(): Promise<void> {
  if (app.git.busy) return;
  app.git.busy = true;
  try {
    // 快照会把 `.desktopdocs/desktopdocs.cfg` 一起提交（排序、外观等配置都在里面），
    // 所以先把还压在 400ms 防抖里的设置落盘，别让这一份快照少带东西
    await api.saveSettings(app.settings).catch(() => {});
    const o = await api.gitSnapshotNow();
    app.git.lastOk = o.ok;
    app.git.lastMsg = o.message;
    app.git.lastAt = Date.now();
    toast(o.skipped ? "内容没变，这次没有新快照" : o.message);
    await refreshGit();
  } catch (e) {
    const msg = String(e instanceof Error ? e.message : e);
    app.git.lastOk = false;
    app.git.lastMsg = msg;
    app.git.lastAt = Date.now();
    toast("备份失败：" + msg);
  } finally {
    app.git.busy = false;
  }
}

/** 一键清空备份。默认只清云端（本地文件、本地库、本地快照全都不动）；
 *  alsoLocal = true 时连本机快照标签一起删，并把 HEAD 退回未出生状态 ——
 *  工作区文件照旧，下一次备份就是真·全新的第一份（测试与重置都靠这个）。 */
export async function purgeCloudBackups(alsoLocal = false): Promise<void> {
  if (app.git.busy) return;
  const ok = await askTypedConfirm({
    title: alsoLocal ? "清空全部快照" : "清空云端备份",
    message: alsoLocal
      ? "云端和本机的 snap-* 快照标签都会被删掉，只有工作区里的文件、库原样留着 —— 快照历史彻底归零。清完后下一次备份会重新打一份完整的第一份。删掉的东西找不回来，确定吗？"
      : "只删远端仓库里的 snap-* 快照标签：本机的文档、库和本地快照一个都不动，云端对象也会被远端自己回收。清空后云端从零开始，下一次备份会把当前内容整份推上去，成为云端的第一份。删掉的东西找不回来，确定要清吗？",
    expect: alsoLocal ? "全部清空" : "清空",
    ok: alsoLocal ? "全部清空" : "清空云端备份",
    placeholder: alsoLocal ? "输入「全部清空」" : "输入「清空」",
  });
  if (!ok) return;
  app.git.busy = true;
  try {
    const o = await api.gitPurgeRemote(alsoLocal);
    app.git.lastOk = true;
    app.git.lastMsg = o.message;
    app.git.lastAt = Date.now();
    toast(o.message);
    await refreshGit();
  } catch (e) {
    const msg = String(e instanceof Error ? e.message : e);
    app.git.lastOk = false;
    app.git.lastMsg = msg;
    app.git.lastAt = Date.now();
    toast("清空失败：" + msg);
  } finally {
    app.git.busy = false;
  }
}

/** 换仓库地址：只改远端，不动工作区 */
export async function saveGitRemote(url: string): Promise<void> {
  const u = url.trim();
  app.settings.gitRemote = u;
  await api.saveSettings(app.settings);
  try {
    await api.gitRemoteSet(u);
    toast("仓库地址已更新");
  } catch (e) {
    toast("改地址失败：" + String(e instanceof Error ? e.message : e));
    return;
  }
  await refreshGit();
}