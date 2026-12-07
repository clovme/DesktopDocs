import { computed, reactive, ref } from "vue";
import * as api from "../api";
import { DEFAULT_PREVIEW_EXT } from "../preview-defaults";
import type { Attachment, Settings, TreeNode } from "../types";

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
    shotHideWindow: true,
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
    previewMemoryMb: 96,
    helpButton: true,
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

/** 帮助弹窗开关：标题栏、设置页、快捷键共用同一份状态 */
export const helpOpen = ref(false);

export function openHelp(open = true) {
  helpOpen.value = open;
}

let toastTimer: number | undefined;

export function toast(msg: string) {
  app.toast = msg;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (app.toast = ""), 1800);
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
