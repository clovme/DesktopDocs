<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import Icon from "../components/Icon.vue";
import {
  app,
  askTypedConfirm,
  changeDbPassword,
  clearAccessPassword,
  clearRecovery,
  exportDocAsHtml,
  exportDocAsPdf,
  exportToFolder,
  forgetDevicePassword,
  lockNow,
  purgeCloudBackups,
  refreshGit,
  restartOnboarding,
  saveActive,
  saveGitRemote,
  setAccessPassword,
  snapshotNow,
  saveRecovery,
  setDbPassword,
  toast,
  updateLook,
  verifyAccess,
} from "../lib/store";
import { apiStatus, getAutostart, isTauri, openExternal, pickFolder, pickImage, revealPath, saveSettings, searchIndexStatus, setAutostart, setSearchIndexEnabled, setShotHotkey, setToggleHotkey, setTrayIconVisible, rebuildSearchIndex, ttsPreview, ttsCacheInfo, ttsClearCache, ttsTrimCache } from "../lib/api";
import { copyText } from "../lib/clipboard";
import { APP_NAME } from "../lib/brand";
import { fontLibrary, fontsOfKind, loadFonts } from "../lib/fonts";
import { READ_ALOUD_VOICES, DEFAULT_READ_ALOUD_VOICE } from "../lib/readaloud";
import {
  AMBIGUOUS_PREVIEW_EXT,
  DEFAULT_PREVIEW_EXT,
  PREVIEW_SETTING_KEY,
  RENDER_FORMATS,
  isReservedPreviewExt,
  type PreviewGroup,
  type RenderFormat,
} from "../lib/preview-defaults";
import type { SearchIndexStatus, Settings } from "../lib/types";

const nav = ref<"general" | "appearance" | "editor" | "preview" | "extensions" | "speech" | "index" | "storage" | "sync" | "security" | "keys" | "about" | "api">("appearance");

const navs = [
  { id: "appearance", name: "外观", icon: "sun" },
  { id: "editor", name: "编辑器", icon: "pen" },
  { id: "preview", name: "附件", icon: "clip" },
  { id: "extensions", name: "扩展", icon: "sigma" },
  { id: "speech", name: "语音", icon: "volume" },
  { id: "index", name: "索引", icon: "search" },
  { id: "general", name: "通用", icon: "settings" },
  { id: "storage", name: "存储与数据", icon: "disk" },
  { id: "sync", name: "备份", icon: "refresh" },
  { id: "api", name: "接口", icon: "api" },
  { id: "security", name: "安全与加密", icon: "shield" },
  { id: "keys", name: "快捷键", icon: "list" },
  { id: "about", name: "关于", icon: "info" },
] as const;

const theme = computed({
  get: () => app.settings.theme,
  set: async (v) => {
    app.settings.theme = v;
    document.documentElement.dataset.theme = v;
    await saveSettings(app.settings);
  },
});

/* ---------- 语音朗读 ---------- */
const ttsOn = computed({
  get: () => !!app.settings.ttsEnabled,
  set: async (v: boolean) => {
    app.settings.ttsEnabled = v;
    if (!v) stopTtsTest();
    await saveSettings(app.settings);
  },
});

const ttsVoice = computed({
  get: () => app.settings.ttsVoice || DEFAULT_READ_ALOUD_VOICE,
  set: async (v: string) => {
    app.settings.ttsVoice = v;
    await saveSettings(app.settings);
  },
});

const ttsRate = computed({
  get: () => Number(app.settings.ttsRate ?? 0),
  set: (v: number) => {
    app.settings.ttsRate = Number(v);
    if (ttsSaveTimer) clearTimeout(ttsSaveTimer);
    ttsSaveTimer = setTimeout(() => {
      ttsSaveTimer = null;
      saveSettings(app.settings).catch(() => {});
    }, 300);
  },
});
let ttsSaveTimer: ReturnType<typeof setTimeout> | null = null;

/** 预加载段数：边读当前段，提前合成后面几段 */
const TTS_PREFETCH_MAX = 8;
const ttsPrefetch = computed({
  get: () => Math.min(TTS_PREFETCH_MAX, Math.max(1, Number(app.settings.ttsPrefetch ?? 3))),
  set: (v: number) => {
    app.settings.ttsPrefetch = Math.min(TTS_PREFETCH_MAX, Math.max(1, Math.round(Number(v))));
    if (ttsSaveTimer) clearTimeout(ttsSaveTimer);
    ttsSaveTimer = setTimeout(() => {
      ttsSaveTimer = null;
      saveSettings(app.settings).catch(() => {});
    }, 300);
  },
});

/* ---------- 语音缓存：磁盘只存密文，预加载 / 播放时才解密到内存 ---------- */

const TTS_CACHE_MIN_MB = 10;
const TTS_CACHE_MAX_MB = 4096;

/** 缓存占用（只统计磁盘上的密文文件） */
const ttsCacheBytes = ref(0);
const ttsCacheFiles = ref(0);
const ttsCacheBusy = ref(false);

const ttsCacheLabel = computed(() => formatBytes(ttsCacheBytes.value));

function formatBytes(n: number): string {
  if (!n || n < 0) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

const ttsCacheMb = computed({
  get: () =>
    Math.min(TTS_CACHE_MAX_MB, Math.max(TTS_CACHE_MIN_MB, Number(app.settings.ttsCacheMb ?? 200))),
  set: async (v: number) => {
    const next = Math.min(TTS_CACHE_MAX_MB, Math.max(TTS_CACHE_MIN_MB, Math.round(Number(v) || 0)));
    app.settings.ttsCacheMb = next;
    await saveSettings(app.settings);
    // 立刻按新上限裁剪一次，超过的部分从最旧的文件开始删
    try {
      const s = await ttsTrimCache(next);
      ttsCacheBytes.value = s.bytes;
      ttsCacheFiles.value = s.files;
    } catch {
      /* 裁剪失败不影响设置保存 */
    }
  },
});

/** 下拉里的档位；当前值不在预设里时补进去，避免显示成空 */
const ttsCacheOptions = computed(() => {
  const base = [10, 20, 50, 100, 200, 300, 500, 800, 1000, 2000, 4096];
  const cur = ttsCacheMb.value;
  return base.includes(cur) ? base : [...base, cur].sort((a, b) => a - b);
});

async function refreshTtsCache() {
  try {
    const s = await ttsCacheInfo();
    ttsCacheBytes.value = s.bytes;
    ttsCacheFiles.value = s.files;
  } catch {
    ttsCacheBytes.value = 0;
    ttsCacheFiles.value = 0;
  }
}

async function clearTtsCache() {
  if (ttsCacheBusy.value) return;
  ttsCacheBusy.value = true;
  try {
    const before = await ttsClearCache();
    ttsCacheBytes.value = 0;
    ttsCacheFiles.value = 0;
    toast(before.files ? `已清理 ${formatBytes(before.bytes)} 语音缓存` : "语音缓存已经是空的");
    await refreshTtsCache();
  } catch (e) {
    toast("清理缓存失败：" + String(e instanceof Error ? e.message : e));
  } finally {
    ttsCacheBusy.value = false;
  }
}

const ttsTesting = ref(false);
let testAudio: HTMLAudioElement | null = null;
function stopTtsTest() {
  if (testAudio) {
    testAudio.pause();
    testAudio = null;
  }
  ttsTesting.value = false;
}

async function testTtsVoice() {
  if (ttsTesting.value) {
    stopTtsTest();
    return;
  }
  if (!isTauri) return toast("浏览器预览里听不到语音");
  stopTtsTest();
  ttsTesting.value = true;
  try {
    const preview = await ttsPreview(
      "你好，我是" + (READ_ALOUD_VOICES.find((v) => v.id === ttsVoice.value)?.name ?? "朗读音色") + "，这是试听。",
      ttsVoice.value,
      ttsRate.value,
    );
    const audio = new Audio(`data:audio/mpeg;base64,${preview.audio}`);
    audio.defaultPlaybackRate = preview.playbackRate;
    audio.playbackRate = preview.playbackRate;
    testAudio = audio;
    audio.onended = () => {
      if (testAudio === audio) stopTtsTest();
    };
    audio.onerror = () => {
      stopTtsTest();
      toast("试听失败：音频播放不了");
    };
    await audio.play();
    audio.playbackRate = preview.playbackRate;
  } catch (e: any) {
    ttsTesting.value = false;
    toast(`试听失败：${e?.message ?? e}`);
  }
}

/* ---------- 数据库密码：明文库设、加密库换（整库 rekey） ---------- */

const dbEdit = ref(false);
const dbPwd = ref("");
const dbPwd2 = ref("");
const dbBusy = ref(false);
const dbEl = ref<HTMLInputElement | null>(null);
const dbEl2 = ref<HTMLInputElement | null>(null);

async function openDbPwd() {
  dbEdit.value = true;
  dbPwd.value = "";
  dbPwd2.value = "";
  await nextTick();
  (dbEl.value ?? dbEl2.value)?.focus();
}

function closeDbPwd() {
  dbEdit.value = false;
  dbPwd.value = "";
  dbPwd2.value = "";
}

async function saveDbPwd() {
  if (dbBusy.value) return;
  dbBusy.value = true;
  try {
    if (app.hasDbKey) await changeDbPassword(dbPwd.value, dbPwd2.value);
    else await setDbPassword(dbPwd2.value);
    closeDbPwd();
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    dbBusy.value = false;
  }
}

/* ---------- 访问密码：没设就直接设，已设就验旧的再换新的 ---------- */

const keyEdit = ref(false);
const keyCur = ref("");
const keyPwd = ref("");
const keyPwd2 = ref("");
const keyBusy = ref(false);

async function openKey() {
  keyEdit.value = true;
  keyCur.value = "";
  keyPwd.value = "";
  keyPwd2.value = "";
  await nextTick();
}

function closeKey() {
  keyEdit.value = false;
  keyCur.value = "";
  keyPwd.value = "";
  keyPwd2.value = "";
}

/** 改访问密码只动 security 表里的门锁记录，不碰数据库、也不重新加密库 */
async function saveKey() {
  if (keyBusy.value) return;
  const had = app.hasKey;
  if (keyPwd.value.length < 8) return toast("访问密码至少 8 位");
  if (keyPwd.value !== keyPwd2.value) return toast("两次输入的新密码不一致");
  if (had) {
    if (!keyCur.value) return toast("先输一次现在的访问密码");
    if (!(await verifyAccess(keyCur.value))) return toast("原访问密码不对");
  }
  keyBusy.value = true;
  try {
    await setAccessPassword(keyPwd.value);
    closeKey();
    toast(had ? "访问密码已更新 · 锁屏用新密码" : "访问密码已设好 · 下次启动会先停在解锁界面");
  } catch (e) {
    toast("设访问密码失败：" + String(e instanceof Error ? e.message : e));
  } finally {
    keyBusy.value = false;
  }
}

/* ---------- 清除密码：先验原密码，再输 y 才真清 ---------- */

const clearKind = ref<"" | "access">("");
const clearPwd = ref("");
const clearBusy = ref(false);
const clearEl = ref<HTMLInputElement | null>(null);

async function openClear() {
  clearKind.value = "access";
  clearPwd.value = "";
  await nextTick();
  clearEl.value?.focus();
}

function closeClear() {
  clearKind.value = "";
  clearPwd.value = "";
}

async function doClear() {
  if (clearBusy.value) return;
  if (!clearKind.value) return;
  const p = clearPwd.value.trim();
  if (!p) {
    toast("先输原来的访问密码");
    return;
  }
  clearBusy.value = true;
  try {
    // 第一步：考验原始访问密码
    const ok = await verifyAccess(p);
    if (!ok) {
      toast("原访问密码不对");
      return;
    }
    // 第二步：必须手打 y
    const go = await askTypedConfirm({
      title: "清除访问密码？",
      message:
        "访问密码只是一把门锁：清除后启动、锁定、唤醒都不再需要它；数据库密码、库里的文档与密保之外的东西一个字都不会变（密保一起收掉）。",
      expect: "y",
      ok: "清除访问密码",
      placeholder: "输入 y 确认",
    });
    if (!go) return;
    await clearAccessPassword();
    closeClear();
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    clearBusy.value = false;
  }
}

/** 忘掉这台电脑记住的数据库密码（库本身完全不动） */
async function forgetCred() {
  const go = await askTypedConfirm({
    title: "清除记住的数据库密码？",
    message: "只会删掉 Windows 凭据里这条记录，库仍然是加密的；下次启动要自己输数据库密码。",
    expect: "y",
    ok: "清除记住的密码",
    placeholder: "输入 y 确认",
  });
  if (!go) return;
  await forgetDevicePassword();
}

/* ---------- 密保问题：只用来找回访问密码 ---------- */

const recEdit = ref(false);
const recQ = ref(app.recoveryQuestion);
const recA = ref("");
const recBusy = ref(false);

async function openRecovery() {
  recEdit.value = true;
  recQ.value = app.recoveryQuestion;
  recA.value = "";
  await nextTick();
}

async function saveRec() {
  if (recBusy.value) return;
  recBusy.value = true;
  try {
    await saveRecovery(recQ.value, recA.value);
    recEdit.value = false;
    recA.value = "";
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    recBusy.value = false;
  }
}

async function dropRec() {
  const go = await askTypedConfirm({
    title: "清除密保问题？",
    message: "清掉之后就不能用密保找回访问密码了，只能先输数据库密码再清除访问密码。",
    expect: "y",
    ok: "清除密保",
    placeholder: "输入 y 确认",
  });
  if (!go) return;
  await clearRecovery();
}


/** 外观 / 编辑器设置统一入口：写回加密的配置二进制并立即生效 */
type LookKey =
  | "uiFont"
  | "uiSize"
  | "accent"
  | "editorFont"
  | "editorSize"
  | "editorLineHeight"
  | "editorWidth"
  | "editorParaGap"
  | "editorIndent"
  | "editorMono"
  | "autosaveSeconds"
  | "spellcheck"
  | "mathEnabled"
  | "mermaidEnabled"
  | "chartEnabled"
  | "bgImage"
  | "bgOpacity"
  | "bgBlur"
  | "bgDim"
  | "bgFit"
  | "blockTheme";

function look<K extends LookKey>(key: K) {
  return computed({
    get: () => app.settings[key] as Settings[K],
    set: (v: Settings[K]) => void updateLook({ [key]: v } as Partial<Settings>),
  });
}

const uiFont = look("uiFont");
const uiSize = look("uiSize");
const accent = look("accent");
const editorFont = look("editorFont");
const editorSize = look("editorSize");
const editorLineHeight = look("editorLineHeight");
const editorWidth = look("editorWidth");
const editorParaGap = look("editorParaGap");
const editorIndent = look("editorIndent");
const editorMono = look("editorMono");
const autosaveSeconds = look("autosaveSeconds");
const spellcheck = look("spellcheck");
const mathEnabled = look("mathEnabled");
const mermaidEnabled = look("mermaidEnabled");
const chartEnabled = look("chartEnabled");
const blockTheme = look("blockTheme");
const extCount = computed(
  () => [mathEnabled.value, mermaidEnabled.value, chartEnabled.value].filter(Boolean).length
);
const bgImage = look("bgImage");
const bgOpacity = look("bgOpacity");
const bgBlur = look("bgBlur");
const bgDim = look("bgDim");
const bgFit = look("bgFit");

const bgName = computed(() => (bgImage.value ? bgImage.value.replace(/^.*[\\/]/, "") : ""));

/* ---------- 附件预览类型 ---------- */

const PREVIEW_GROUPS: {
  id: PreviewGroup;
  name: string;
  desc: string;
  placeholder: string;
}[] = [
  {
    id: "audio",
    name: "音频",
    desc: "用卡片里的播放器打开；编码不支持时仍会提示播放失败。",
    placeholder: "mp3、wav、m4a",
  },
  {
    id: "video",
    name: "视频",
    desc: "MP4 / WebM 等直接播放，TS 会在打开前自动识别，不在这里配置。",
    placeholder: "mp4、mov、webm",
  },
  {
    id: "text",
    name: "纯文本",
    desc: "不加载语法语言包，按等宽纯文本显示。CSV / 字幕也默认放这里。",
    placeholder: "txt、md、csv",
  },
  {
    id: "code",
    name: "代码文本",
    desc: "用只读 CodeMirror 查看，按文件名自动加载语法高亮与行号。",
    placeholder: "css、js、vue",
  },
];

const previewDrafts = reactive<Record<PreviewGroup, string>>({
  audio: "",
  video: "",
  text: "",
  code: "",
});

/** 代码组默认有近百个扩展名，先折叠一部分，避免整页被标签铺满 */
const PREVIEW_CHIP_LIMIT = 18;
const previewExpanded = reactive<Record<PreviewGroup, boolean>>({
  audio: false,
  video: false,
  text: false,
  code: false,
});

function visiblePreviewList(group: PreviewGroup) {
  const list = previewList(group);
  return previewExpanded[group] ? list : list.slice(0, PREVIEW_CHIP_LIMIT);
}

function hiddenPreviewCount(group: PreviewGroup) {
  return Math.max(0, previewList(group).length - PREVIEW_CHIP_LIMIT);
}

function previewList(group: PreviewGroup) {
  const key = PREVIEW_SETTING_KEY[group];
  const list = app.settings[key];
  return Array.isArray(list) ? list : [...DEFAULT_PREVIEW_EXT[group]];
}

async function savePreviewList(group: PreviewGroup, list: string[]) {
  app.settings[PREVIEW_SETTING_KEY[group]] = [...new Set(list)];
  await saveSettings(app.settings);
}

function normalizeExt(raw: string) {
  return raw.trim().toLowerCase().replace(/^\.+/, "").replace(/[^a-z0-9+#_-]/g, "");
}

async function addPreviewExt(group: PreviewGroup) {
  const tokens = previewDrafts[group]
    .split(/[,，、\s]+/)
    .map(normalizeExt)
    .filter(Boolean);
  if (!tokens.length) {
    toast("先输入扩展名，例如 css 或 css,scss");
    return;
  }
  const list = [...previewList(group)];
  let added = 0;
  for (const ext of tokens) {
    if (isReservedPreviewExt(ext)) {
      toast(`.${ext} 是固定渲染型或自动识别格式，不能加入可配置组`);
      continue;
    }
    const other = PREVIEW_GROUPS.find(
      (g) => g.id !== group && previewList(g.id).includes(ext)
    );
    if (other) {
      toast(`.${ext} 已在「${other.name}」里，先移除再添加`);
      continue;
    }
    if (list.includes(ext)) continue;
    list.push(ext);
    added++;
  }
  if (!added) return;
  await savePreviewList(group, list);
  previewDrafts[group] = "";
  toast(`已加入 ${added} 个扩展名`);
}

async function removePreviewExt(group: PreviewGroup, ext: string) {
  await savePreviewList(
    group,
    previewList(group).filter((x) => x !== ext)
  );
}

async function resetPreviewGroup(group: PreviewGroup) {
  await savePreviewList(group, [...DEFAULT_PREVIEW_EXT[group]]);
  toast(`「${PREVIEW_GROUPS.find((g) => g.id === group)?.name ?? group}」已恢复默认`);
}

function renderExtLabel(f: RenderFormat) {
  return f.exts.map((e) => `.${e}`).join(" / ");
}

async function pickBg() {
  const p = await pickImage("选择背景图片");
  if (!p) return;
  bgImage.value = p;
  toast("背景已应用");
}

function clearBg() {
  bgImage.value = "";
  toast("已恢复纯色背景");
}

const ACCENTS = [
  { id: "violet", name: "雾紫", color: "#5f53d6" },
  { id: "blue", name: "静谧蓝", color: "#2f6fed" },
  { id: "teal", name: "青瓷", color: "#0f9384" },
  { id: "amber", name: "琥珀", color: "#b4701b" },
  { id: "rose", name: "绛红", color: "#cf3f68" },
] as const;

const SHORTCUTS = [
  { keys: ["Ctrl", "K"], name: "命令面板", desc: "搜文档、标签，也能当快速跳转用" },
  { keys: ["Ctrl", "F"], name: "文内查找", desc: "在当前文档里找字，Enter 下一个，Shift+Enter 上一个" },
  { keys: ["Ctrl", "H"], name: "查找替换", desc: "带替换行打开；替换 / 全部替换都走这一份命中" },
  { keys: ["Ctrl", "N"], name: "新建文档", desc: "在当前目录树里新建一篇空文档" },
  { keys: ["Ctrl", "S"], name: "保存", desc: "立刻写回数据库，不等自动保存" },
  { keys: ["Ctrl", "Shift", "C"], name: "复制全文", desc: "把当前 Markdown 正文复制到剪贴板" },
  { keys: ["Ctrl", "Shift", "O"], name: "导入 Markdown", desc: "从磁盘挑文件收进库" },
  { keys: ["Ctrl", "Shift", "A"], name: "附件库", desc: "打开附件列表" },
  { keys: ["Ctrl", ","], name: "设置", desc: "打开这个设置页" },
  { keys: ["Ctrl", "L"], name: "立即锁定", desc: "回到解锁界面（要先设访问密码）" },
  { keys: ["Esc"], name: "返回", desc: "退出设置页 / 附件库" },
];

const sansFonts = computed(() => fontsOfKind("sans", "display"));
const textFonts = computed(() => fontsOfKind("serif", "kai", "sans"));
const monoFonts = computed(() => fontsOfKind("mono"));

const take = (list: { id: string; name: string; desc?: string }[], id: string) =>
  list.find((f) => f.id === id)?.name ?? "缺失";

const uiFontName = computed(() =>
  uiFont.value === "system" ? "系统默认" : take(sansFonts.value, uiFont.value)
);
const editorFontName = computed(() =>
  editorFont.value === "system" ? "系统宋体" : take(textFonts.value, editorFont.value)
);
const editorMonoName = computed(() =>
  editorMono.value === "system" ? "系统等宽" : take(monoFonts.value, editorMono.value)
);

const lineHeightLabel = computed(() => editorLineHeight.value.toFixed(2).replace(/0$/, ""));
const widthLabel = computed(() => (editorWidth.value ? `${editorWidth.value} px` : "铺满窗口"));

const fontsDir = ref("");
const appVersion = ref("0.1.0");
onMounted(async () => {
  if (!fontLibrary.value.length) await loadFonts();
  fontsDir.value = await invoke<string>("fonts_dir_path").catch(() => "");
  appVersion.value = await getVersion().catch(() => "0.1.0");
  await refreshApiState();
  await refreshGit();
  await refreshAutostart();
});

async function openFontsDir() {
  if (!fontsDir.value) return toast("没有找到字体目录");
  await openExternal(fontsDir.value).catch(() => toast("打不开字体目录"));
}

const autoLock = computed({
  get: () => app.settings.autoLockMinutes,
  set: async (v) => {
    app.settings.autoLockMinutes = Number(v);
    await saveSettings(app.settings);
  },
});

/** 立即锁定：没有访问密码就不锁 —— 那时没有解锁的门，锁了只能靠数据库密码回，不划算 */
function doLock() {
  if (!app.hasKey) {
    toast("还没设访问密码，锁定挡不住任何人；先到「安全」里设一个访问密码");
    return;
  }
  lockNow();
}

/* ---------- 导出为 Markdown ---------- */

async function doExport() {
  const dest = await pickFolder("选择导出到哪个文件夹");
  if (!dest) return;
  await exportToFolder(dest);
  toast(`已导出到 ${dest}`);
}

/* ---------- 后台运行 / 托盘 / 显示隐藏快捷键 ---------- */

const closeToTray = computed({
  get: () => app.settings.closeToTray,
  set: async (v: boolean) => {
    app.settings.closeToTray = v;
    await saveSettings(app.settings);
  },
});

const hideTrayIcon = computed({
  get: () => !!app.settings.hideTrayIcon,
  set: async (v: boolean) => {
    const prev = !!app.settings.hideTrayIcon;
    app.settings.hideTrayIcon = v;
    try {
      await setTrayIconVisible(!v);
      await saveSettings(app.settings);
      toast(v ? "托盘图标已隐藏，窗口可用快捷键唤回" : "托盘图标已恢复到任务栏通知区");
    } catch (e) {
      app.settings.hideTrayIcon = prev;
      toast("切换托盘图标失败：" + String(e instanceof Error ? e.message : e));
    }
  },
});

/* ---------- 开机自启 ---------- */

const autostart = ref(false);
const autostartBusy = ref(false);

async function refreshAutostart() {
  autostart.value = await getAutostart().catch(() => false);
}

async function toggleAutostart() {
  if (autostartBusy.value) return;
  autostartBusy.value = true;
  try {
    const next = !autostart.value;
    autostart.value = await setAutostart(next);
    toast(next ? "已开启开机自启 · 登录 Windows 后自动打开" : "已关闭开机自启");
  } catch (e) {
    toast("设置开机自启失败：" + String(e instanceof Error ? e.message : e));
  } finally {
    autostartBusy.value = false;
  }
}

/* ---------- Git 备份（快照） ---------- */

const gitRemoteDraft = ref(app.settings.gitRemote);

const gitAutoCommit = computed({
  get: () => !!app.settings.gitAutoCommit,
  set: async (v: boolean) => {
    app.settings.gitAutoCommit = v;
    await saveSettings(app.settings);
    toast(v ? "会按间隔自动打快照" : "已关掉自动备份");
  },
});

const gitAutoPush = computed({
  get: () => !!app.settings.gitAutoPush,
  set: async (v: boolean) => {
    app.settings.gitAutoPush = v;
    await saveSettings(app.settings);
    toast(v ? "快照生成后会推到远端" : "只在本机打快照，不推送");
  },
});

const gitKeepSnapshots = computed({
  get: () => app.settings.gitKeepSnapshots ?? 30,
  set: async (v: number) => {
    app.settings.gitKeepSnapshots = Number(v);
    await saveSettings(app.settings);
    toast(Number(v) === 0 ? "不清理旧快照，仓库会一直变大" : `只保留最近 ${v} 个快照，旧的本地和远端一起删`);
  },
});

const gitSyncMinutes = computed({
  get: () => app.settings.gitSyncMinutes,
  set: async (v: number) => {
    app.settings.gitSyncMinutes = Number(v);
    await saveSettings(app.settings);
    toast(Number(v) === 0 ? "不自动推远端，只在手动点「立即备份」时推" : `每 ${v} 分钟把新快照推一次`);
  },
});

/** 备份状态一句话：先看还没提交的改动，再看有没有没推上去的快照 */
const gitStateText = computed(() => {
  if (!app.settings.gitEnabled) return "未启用";
  if (!app.git.isRepo) return "仓库异常";
  if (app.git.dirty > 0) return `未提交 ${app.git.dirty}`;
  if (app.git.latestTag && app.git.latestTag !== app.git.pushedTag) return "待推送";
  return app.git.latestTag ? "已提交" : "还没有快照";
});
const gitStateWarn = computed(
  () => app.settings.gitEnabled && (app.git.dirty > 0 || !app.git.isRepo || (!!app.git.latestTag && app.git.latestTag !== app.git.pushedTag)),
);

async function reloadGit() {
  await refreshGit();
}

/** 只清云端（本地快照与文件都不动） */
async function purgeCloud() {
  await purgeCloudBackups();
}

/** 连本机快照一起清（模板里直接传参会被当成事件对象，所以包一层） */
async function purgeAll() {
  await purgeCloudBackups(true);
}

async function applyRemote() {
  await saveGitRemote(gitRemoteDraft.value);
}

function fmtGitTime(ms: number) {
  if (!ms) return "还没有记录";
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

/* ---------- 关于 ---------- */

/** 字节数说人话 */
function fmtSize(n: number) {
  if (!n) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

async function revealVault() {
  if (!app.settings.vaultPath) return toast("还没有打开文档库");
  await revealPath(app.settings.vaultPath).catch(() => toast("打不开这个文件夹"));
}

/** 反馈问题时贴这段就够，不夹任何正文内容 */
async function copyDiag() {
  const lines = [
    `文档笔记 v${appVersion.value}（${app.secure ? "加密版" : "开发版"}）`,
    `平台：${navigator.userAgent.match(/Windows NT [0-9.]+/)?.[0] || "Windows"}`,
    `文档库：${app.settings.vaultPath || "（未打开）"}`,
    `规模：${app.stats.docs} 篇文档 / ${app.stats.attachments} 个附件 / ${fmtSize(app.stats.size)}`,
    `保护：数据库${app.secure ? "已加密" : "未加密"}，访问密码${app.hasKey ? "已设" : "未设"}，密保${app.hasRecovery ? "已设" : "未设"}`,
    app.settings.gitEnabled
      ? `备份：已启用，${app.git.snapshots} 个快照，最近 ${app.git.latestTag || "无"}，远端 ${app.settings.gitRemote || "未配置"}`
      : "备份：未启用",
  ];
  const ok = await copyText(lines.join("\n"));
  toast(ok ? "版本信息已复制" : "复制失败，可以手动截图");
}


/* ---------- 索引 ---------- */

const idxState = ref<SearchIndexStatus | null>(null);
const idxError = ref("");
const idxBusy = ref(false);
let idxTimer: ReturnType<typeof setInterval> | null = null;

async function refreshIndexState() {
  try {
    idxState.value = await searchIndexStatus();
    idxError.value = "";
  } catch (err) {
    idxState.value = null;
    idxError.value = String(err);
  }
}

function startIndexPolling() {
  stopIndexPolling();
  void refreshIndexState();
  idxTimer = setInterval(() => void refreshIndexState(), 1000);
}

function stopIndexPolling() {
  if (idxTimer !== null) {
    clearInterval(idxTimer);
    idxTimer = null;
  }
}

const idxPercent = computed(() => {
  const st = idxState.value;
  if (!st || !st.total) return 0;
  return Math.min(100, Math.round((st.indexed / st.total) * 100));
});

const idxStateText = computed(() => {
  if (!app.settings.searchIndexEnabled) return "已关闭";
  if (idxError.value) return "读不到状态";
  const st = idxState.value;
  if (!st) return "正在读取…";
  if (st.building) return `正在建立 ${st.indexed}/${st.total}`;
  if (st.pending > 0) return `待补建 ${st.pending} 篇`;
  if (!st.total) return "还没有文档";
  if (!st.indexed) return "索引为空";
  if (st.indexed < st.total) return `部分完成 ${st.indexed}/${st.total}`;
  return "索引就绪";
});

const idxStateWarn = computed(() => {
  if (idxError.value) return true;
  const st = idxState.value;
  return !!st && st.total > 0 && st.indexed < st.total && !st.building && st.pending > 0;
});

async function toggleSearchIndex() {
  const next = !app.settings.searchIndexEnabled;
  try {
    await setSearchIndexEnabled(next);
    app.settings.searchIndexEnabled = next;
    await saveSettings(app.settings);
    await refreshIndexState();
    toast(
      next
        ? "全文索引已开启，后台会补齐还没建的文档"
        : "全文索引已关闭，搜索不再返回正文结果；已有索引文件保留",
    );
  } catch (err) {
    toast(String(err));
  }
}

async function rebuildIndex() {
  if (!app.settings.searchIndexEnabled) return toast("先打开全文索引");
  idxBusy.value = true;
  try {
    const total = await rebuildSearchIndex();
    toast(`索引已清空，后台开始重建 · ${total} 篇`);
    await refreshIndexState();
  } catch (err) {
    toast(String(err));
  } finally {
    idxBusy.value = false;
  }
}

watch(nav, (v) => {
  if (v === "index") startIndexPolling();
  else stopIndexPolling();
});

onBeforeUnmount(stopIndexPolling);

/* ---------- 接口（API） ---------- */

const apiEnabled = computed({
  get: () => !!app.settings.apiEnabled,
  set: async (v: boolean) => {
    app.settings.apiEnabled = v;
    await saveSettings(app.settings);
    toast(v ? "已开启接口：左侧多了「接口」入口" : "已关闭接口：入口与标记一起隐藏");
    await refreshApiState();
  },
});

/** 本地服务的真实状态（端口每次启动随机，所以得问后端） */
const apiState = ref<{ enabled: boolean; running: boolean; port: number; base: string } | null>(null);

async function refreshApiState() {
  try {
    apiState.value = await apiStatus();
  } catch {
    apiState.value = null;
  }
}

async function copyApiBase() {
  const base = apiState.value?.base;
  if (!base) return;
  const ok = await copyText(base);
  toast(ok ? `已复制 ${base}` : "复制失败");
}

// 切到「接口」分区时刷一次，端口 / 开关状态都是实时的
watch(nav, (v) => {
  if (v === "api") void refreshApiState();
});

// 切到「通用」时刷新语音缓存占用
watch(nav, (v) => {
  if (v === "general") void refreshTtsCache();
});

/** 当前被标记成可被 API 调用的文档数 */
const apiCount = computed(() => {
  let n = 0;
  const walk = (node: { isDir: boolean; children: any[]; api?: boolean }) => {
    if (!node.isDir && node.api) n++;
    node.children.forEach(walk);
  };
  if (app.tree) walk(app.tree);
  return n;
});

const hotkeyToggle = computed(() => app.settings.hotkeyToggle);
const hotkeyLabel = computed(() => hotkeyToggle.value.split("+").join(" + ") || "未设置");
const hkChips = computed(() => (hotkeyToggle.value ? hotkeyToggle.value.split("+") : ["未设置"]));
const capturing = ref<"" | "toggle" | "shot">("");
const hkEl = ref<HTMLInputElement | null>(null);

/** 截图快捷键：默认 Alt+A，和显示 / 隐藏那条各自独立注册 */
const hotkeyShot = computed(() => app.settings.hotkeyShot ?? "");
const hotkeyShotLabel = computed(() => hotkeyShot.value.split("+").join(" + ") || "未设置");
const hkShotChips = computed(() => (hotkeyShot.value ? hotkeyShot.value.split("+") : ["未设置"]));
const hkShotEl = ref<HTMLInputElement | null>(null);

/** 截完默认去向 */
const shotAction = computed({
  get: () => app.settings.shotDefaultAction ?? "copy",
  set: async (v: "copy" | "save" | "insert") => {
    app.settings.shotDefaultAction = v;
    await saveSettings(app.settings);
  },
});

/** 进入录制态：把焦点放到对应方框上，同时挂一个窗口级 keydown 兜底（焦点被抢也不会漏） */
async function startHotkeyCapture(which: "toggle" | "shot") {
  capturing.value = which;
  await nextTick();
  (which === "toggle" ? hkEl.value : hkShotEl.value)?.focus();
}

function onWinKey(e: KeyboardEvent) {
  if (capturing.value) onHotkey(e);
}

watch(nav, async (v) => {
  if (v === "sync") await refreshGit();
});

onMounted(() => window.addEventListener("keydown", onWinKey, true));
onBeforeUnmount(() => {
  stopTtsTest();
  window.removeEventListener("keydown", onWinKey, true);
});

/** 按键事件 → 全局快捷键插件认识的键名 */
function keyName(e: KeyboardEvent): string {
  const code = e.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^Numpad[0-9]$/.test(code)) return `Num${code.slice(6)}`;
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  const map: Record<string, string> = {
    Space: "Space",
    Backquote: "`",
    Minus: "-",
    Equal: "=",
    BracketLeft: "[",
    BracketRight: "]",
    Backslash: "\\",
    Semicolon: ";",
    Quote: "'",
    Comma: ",",
    Period: ".",
    Slash: "/",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    Insert: "Insert",
    Delete: "Delete",
    NumpadAdd: "Plus",
    NumpadSubtract: "-",
    NumpadMultiply: "*",
    NumpadDivide: "/",
    NumpadDecimal: ".",
  };
  return map[code] ?? "";
}

let hkBusy = false;

async function onHotkey(e: KeyboardEvent) {
  if (hkBusy) return;
  e.preventDefault();
  e.stopPropagation();
  const which = capturing.value;
  if (!which) return;
  if (e.key === "Escape") {
    capturing.value = "";
    (which === "toggle" ? hkEl.value : hkShotEl.value)?.blur();
    return;
  }
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Meta");
  const k = keyName(e);
  if (!k) return;
  if (!mods.length) {
    toast("至少要带一个修饰键（Ctrl / Alt / Shift）");
    return;
  }
  const accel = [...mods, k].join("+");
  const pretty = accel.split("+").join(" + ");
  hkBusy = true;
  try {
    const ok = which === "toggle" ? await setToggleHotkey(accel) : await setShotHotkey(accel);
    if (which === "toggle") app.settings.hotkeyToggle = ok ? accel : "";
    else app.settings.hotkeyShot = ok ? accel : "";
    await saveSettings(app.settings);
    capturing.value = "";
    (which === "toggle" ? hkEl.value : hkShotEl.value)?.blur();
    const what = which === "toggle" ? "显示 / 隐藏" : "截图";
    toast(ok ? `${what}已改为 ${pretty}` : "这个组合注册不上，换一个试试");
  } catch (err) {
    toast(String(err));
  } finally {
    hkBusy = false;
  }
}

async function clearHotkey() {
  await setToggleHotkey("").catch(() => false);
  app.settings.hotkeyToggle = "";
  await saveSettings(app.settings);
  toast("已关闭显示 / 隐藏快捷键");
}

async function clearShotHotkey() {
  await setShotHotkey("").catch(() => false);
  app.settings.hotkeyShot = "";
  await saveSettings(app.settings);
  toast("已关闭截图快捷键（托盘菜单里仍可截图）");
}

async function openSub(path: string) {
  await openExternal(path);
}
</script>

<template>
  <div class="settings">
    <div class="set-nav">
      <div class="lbl">设置</div>
      <button v-for="n in navs" :key="n.id" :class="{ on: nav === n.id }" @click="nav = n.id">
        <Icon :name="n.icon" size="sm" />{{ n.name }}
      </button>
    </div>

    <div class="set-main">
      <!-- 存储与数据 -->
      <template v-if="nav === 'storage'">
        <div class="hd">
          <h2>存储与数据</h2>
          <p>库只存元数据；正文与附件都在数据文件夹里，按「库内 salt + 文件 id」派生的密钥加密。换数据库密码不用重写任何文件。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>数据文件夹</b><span class="tag">当前使用中</span></div>
            <div class="bd">
              <div class="path-box">
                <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ app.settings.vaultPath || "未选择" }}</span></div>
                <button class="btn" @click="openSub('')"><Icon name="export" size="sm" />打开</button>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                数据文件夹固定在用户文档下的 DesktopDocs。换位置走「重新引导」，旧数据不会自动搬过去。
              </div>
              <div class="set-row">
                <div class="txt"><b>首次启动配置</b><span>重新走一遍「Git / 门锁 / 外观」引导，不会动已有数据。</span></div>
                <div class="ctl"><button class="btn" @click="restartOnboarding">重新引导</button></div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>库与文件</b>
<span class="tag" :class="{ warn: !app.hasDbKey }">{{ app.hasDbKey ? "库已加密" : "明文库" }}</span>
            </div>
            <div class="bd">
              <div class="dir-row">
                <Icon name="disk" size="sm" />
                <span class="nm">library.db</span>
                <span class="ds">元数据：目录树、标题、标签、salt 与草稿（正文不在这里）</span>
                <span class="sz">{{ app.stats.drafts }} 草稿</span>
                <button class="btn" @click="openSub('.desktopdocs')">打开</button>
              </div>
              <div class="dir-row">
                <Icon name="folder" size="sm" />
                <span class="nm">documents/</span>
                <span class="ds">正文存储：&lt;文件夹&gt;/&lt;文档 id&gt;.dd，AES-256-GCM 密文</span>
                <span class="sz">{{ app.stats.docs }} 篇</span>
                <button class="btn" @click="openSub('documents')">打开</button>
              </div>
              <div class="dir-row">
                <Icon name="clip" size="sm" />
                <span class="nm">attachments/</span>
                <span class="ds">附件存储：与库内记录一一对应，同样加密</span>
                <span class="sz">{{ app.stats.attachments }} 个</span>
                <button class="btn" @click="openSub('attachments')">打开</button>
              </div>
              <div class="dir-row">
                <Icon name="clock" size="sm" />
                <span class="nm">.desktopdocs/cache/</span>
                <span class="ds">打开附件时导出的临时副本，可随时清空</span>
                <span class="sz">—</span>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>导出</b><span class="tag">解密导出</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>导出为 Markdown…</b><span>选一个文件夹：正文解密成 .md，附件解密成带扩展名的普通图片，图片链接自动改成相对路径。</span></div>
                <div class="ctl"><button class="btn" @click="doExport">选择目录…</button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>导出当前文档</b><span>HTML 是单文件，图片已内联，可以直接发给别人；PDF 按 A4 排版、无页眉页脚，用本机 Edge 打印。</span></div>
                <div class="ctl" style="display: flex; gap: 6px">
                  <button class="btn" @click="exportDocAsHtml()">HTML</button>
                  <button class="btn" @click="exportDocAsPdf()">PDF</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>保存全部</b><span>把所有未保存的改动写回文档库（并清掉草稿缓存）。</span></div>
                <div class="ctl"><button class="btn" @click="saveActive(false)">立即保存</button></div>
              </div>
            </div>
          </div>
        </div>
      </template>


      <!-- 备份 -->
      <template v-else-if="nav === 'sync'">
        <div class="hd">
          <h2>备份</h2>
          <p>每次备份 = 一个孤儿提交 + 一个标签（<code>snap-时间</code>），不推进任何分支：没有版本、没有合并、也不会冲突。数据文件夹里全是密文，远端拿到手也没有钥匙。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>Git 仓库</b>
              <span class="tag">{{ app.settings.gitEnabled ? (app.git.isRepo ? "已连接" : "仓库异常") : "未启用" }}</span>
            </div>
            <div class="bd">
              <div class="path-box">
                <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ app.settings.vaultPath || "未选择数据文件夹" }}</span></div>
                <button class="btn" @click="openSub('')"><Icon name="export" size="sm" />打开</button>
                <button class="btn" @click="reloadGit"><Icon name="sync" size="sm" />刷新状态</button>
              </div>
              <div class="set-row">
                <div class="txt"><b>仓库地址</b><span>改地址只动远端配置，不会覆盖工作区里已有的文件。</span></div>
                <div class="ctl col">
                  <input
                    class="git-in"
                    v-model="gitRemoteDraft"
                    placeholder="https://github.com/clovme/docs.git"
                    @keyup.enter="applyRemote"
                  />
                  <button class="btn" @click="applyRemote">保存</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>环境</b><span>{{ app.git.installed ? app.git.version : "这台机器没检测到 git，备份用不了" }}</span></div>
                <div class="ctl"><span class="chip">快照模式</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>快照</b><span>每个快照都是一份独立、不可变的东西；远端不会因为多台机器写入而打架。</span></div>
                <div class="ctl">
                  <span class="chip">{{ app.git.snapshots }} 个快照</span>
                  <span class="chip">{{ app.git.latestTag || "还没有快照" }}</span>
                  <span class="chip" :class="{ warn: gitStateWarn }">{{ gitStateText }}</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>立即备份</b><span>先在本机提交（清掉「未提交」计数），有变化才生成新快照；开了推送再推上去，内容没变就跳过。</span></div>
                <div class="ctl">
                  <button class="btn" :disabled="app.git.busy" @click="snapshotNow"><Icon name="cloudSync" size="sm" />
                    {{ app.git.busy ? "处理中…" : "立即备份" }}
                  </button>
                </div>
              </div>
              <div v-if="!app.settings.gitEnabled" class="set-note">
                <Icon name="info" size="sm" />
                这个数据文件夹还没接 git。走一次「存储与数据 › 重新引导」就能选位置并克隆仓库。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>自动备份</b>
              <span class="tag">{{ app.settings.gitSyncMinutes ? `每 ${app.settings.gitSyncMinutes} 分钟` : "仅手动" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>自动提交</b><span>数据文件夹里有改动就先在本机提交一次（30 秒最多一次），不去碰网络；提交也顺便当作变化检测。</span></div>
                <div class="ctl"><button class="switch" :class="{ on: gitAutoCommit }" @click="gitAutoCommit = !gitAutoCommit"></button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>推到远端</b><span>只推标签，不推分支；推之前不 fetch、不比对，永远不会有「被抢先」这回事。离线时会自动跳过，不会刷报错。</span></div>
                <div class="ctl"><button class="switch" :class="{ on: gitAutoPush }" @click="gitAutoPush = !gitAutoPush"></button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>保留快照</b><span>超过这个数量就删最旧的：本地标签、远端标签一起删，再 gc 掉对象。0 = 不清理。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="gitKeepSnapshots">
                    <option :value="10">保留 10 个</option>
                    <option :value="20">保留 20 个</option>
                    <option :value="30">保留 30 个</option>
                    <option :value="50">保留 50 个</option>
                    <option :value="0">不清理</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>推送间隔</b><span>每到一个间隔点才看远端：有没推过的新快照就推一次，没有就跳过，不推空快照。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="gitSyncMinutes">
                    <option :value="0">仅手动</option>
                    <option :value="5">每 5 分钟</option>
                    <option :value="10">每 10 分钟</option>
                    <option :value="30">每 30 分钟</option>
                    <option :value="60">每 60 分钟</option>
                    <option :value="180">每 3 小时</option>
                  </select>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                {{ app.git.lastMsg || "还没有备份记录。改动会在下一个间隔点打成快照。" }}
              </div>
            </div>
          </div>

          <div class="set-card danger-card">
            <div class="t">
              <b>清空云端备份</b>
              <span class="tag warn">只动云端</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>清空远端所有快照</b>
                  <span>只删远端仓库里的 <code>snap-*</code> 标签：本机的文档、库和本地快照一个都不动。清完云端从零开始，下一次备份会把当前内容整份推上去，成为云端的第一份 —— 想从干净状态重测一遍就点它。</span>
                </div>
                <div class="ctl">
                  <button
                    class="btn danger"
                    :disabled="app.git.busy || !app.git.isRepo || !app.git.remote"
                    @click="purgeCloud"
                  >
                    <Icon name="trash" size="sm" />{{ app.git.busy ? "处理中…" : "清空云端备份" }}
                  </button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>连本地快照一起清</b>
                  <span>云端和本机的 <code>snap-*</code> 标签全删、提交历史归零，只留工作区里的文件与 <code>library.db</code>。下一次备份重新打一份完整的第一份 —— 想要「像个全新库」那样重测，就用这个。</span>
                </div>
                <div class="ctl">
                  <button
                    class="btn danger"
                    :disabled="app.git.busy || !app.git.isRepo || !app.git.remote"
                    @click="purgeAll"
                  >
                    <Icon name="trash" size="sm" />{{ app.git.busy ? "处理中…" : "清空全部快照" }}
                  </button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                本地数据不受影响；删掉的云端快照找不回来。远端仓库还有别的机器在用的话，先想清楚。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 外观 -->
      <template v-else-if="nav === 'appearance'">
        <div class="hd">
          <h2>外观</h2>
          <p>配色、界面字体与字号。界面默认用本机的微软雅黑 UI，也可换成随包分发的思源黑体、鸿蒙黑体等。改动即时生效，也会立刻写进设置。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>主题</b><span class="tag">{{ theme === "dark" ? "炭黑" : "纸白" }}</span></div>
            <div class="bd">
              <div class="theme-row">
                <button class="theme-tile" :class="{ on: theme === 'light' }" @click="theme = 'light'">
                  <span class="sw light"><i></i></span>
                  <b>纸白</b>
                  <em>默认，接近纸张底色</em>
                </button>
                <button class="theme-tile" :class="{ on: theme === 'dark' }" @click="theme = 'dark'">
                  <span class="sw dark"><i></i></span>
                  <b>炭黑</b>
                  <em>夜间使用，正文不刺眼</em>
                </button>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>内容块主题</b><span class="tag">{{ blockTheme === "dark" ? "深色" : "浅色" }}</span></div>
            <div class="bd">
              <div class="theme-row">
                <button class="theme-tile" :class="{ on: blockTheme === 'light' }" @click="blockTheme = 'light'">
                  <span class="sw light"><i></i></span>
                  <b>浅色</b>
                  <em>代码、公式、图表卡片用浅底</em>
                </button>
                <button class="theme-tile" :class="{ on: blockTheme === 'dark' }" @click="blockTheme = 'dark'">
                  <span class="sw dark"><i></i></span>
                  <b>深色</b>
                  <em>默认，代码和图表卡片用深底</em>
                </button>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                只影响正文里的代码块、公式卡和图表卡，不改变界面与正文的纸白 / 炭黑主题。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>界面字体</b><span class="tag">{{ uiFontName }}</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>字体</b><span>侧栏、菜单、设置面板等界面文字的字体。</span></div>
                <div class="ctl">
                  <select class="select" v-model="uiFont">
                    <option value="system">系统默认</option>
                    <option v-for="f in sansFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>界面字号</b><span>13 px 为默认；更大的字号会按比例放大整个界面。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="uiSize">
                    <option :value="12">12 px · 紧凑</option>
                    <option :value="13">13 px · 默认</option>
                    <option :value="14">14 px · 舒适</option>
                    <option :value="15">15 px · 大</option>
                  </select>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>强调色</b><span class="tag">按钮、链接、选中态</span></div>
            <div class="bd">
              <div class="accent-row">
                <button
                  v-for="a in ACCENTS"
                  :key="a.id"
                  class="swatch"
                  :class="{ on: accent === a.id }"
                  :style="{ '--c': a.color }"
                  @click="accent = a.id"
                >
                  <span class="dot"></span>
                  <b>{{ a.name }}</b>
                  <Icon v-if="accent === a.id" name="check" size="sm" />
                </button>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                强调色只换品牌色（按钮、链接、勾选、光标），纸张底色与文字色跟随主题，不影响正文阅读对比度。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>自定义背景</b><span class="tag">{{ bgImage ? bgName : "未设置" }}</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>背景图片</b><span>选一张本地图片铺在窗口最底层；开启后标题栏、导航树、正文会变成半透明。</span>
                </div>
                <div class="ctl">
                  <button class="btn" @click="pickBg"><Icon name="img" size="sm" />选择图片</button>
                  <button v-if="bgImage" class="btn" @click="clearBg">清除</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>不透明度</b><span>图片整体的浓淡，越低越像底色。当前 {{ bgOpacity }}%。</span></div>
                <div class="ctl">
                  <input class="range" type="range" min="0" max="100" step="1" v-model.number="bgOpacity" :disabled="!bgImage" />
                  <span class="range-val">{{ bgOpacity }}%</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>模糊</b><span>背景虚化程度，模糊一点正文更好读。当前 {{ bgBlur }} px。</span></div>
                <div class="ctl">
                  <input class="range" type="range" min="0" max="40" step="1" v-model.number="bgBlur" :disabled="!bgImage" />
                  <span class="range-val">{{ bgBlur }} px</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>蒙层</b><span>再盖一层主题底色，越大图片越淡。当前 {{ bgDim }}%。</span></div>
                <div class="ctl">
                  <input class="range" type="range" min="0" max="100" step="1" v-model.number="bgDim" :disabled="!bgImage" />
                  <span class="range-val">{{ bgDim }}%</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>填充方式</b><span>窗口比例和图片不一致时，图片怎么摆。</span></div>
                <div class="ctl">
                  <select class="select" v-model="bgFit" :disabled="!bgImage">
                    <option value="cover">铺满（裁切）</option>
                    <option value="contain">完整显示（留边）</option>
                    <option value="tile">平铺</option>
                  </select>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                只记路径不搬文件，也不会写进数据库；原图被删或挪走后背景会自动失效。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>字体库</b><span class="tag">{{ fontLibrary.length }} 个字体族</span></div>
            <div class="bd">
              <div class="path-box">
                <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ fontsDir || "程序目录/fonts" }}</span></div>
                <button class="btn" @click="openFontsDir"><Icon name="export" size="sm" />打开目录</button>
              </div>
              <div class="font-list">
                <div v-for="f in fontLibrary" :key="f.id" class="font-line">
                  <span class="nm" :style="{ fontFamily: `'dd-${f.id}', var(--${f.kind === 'mono' ? 'mono' : f.kind === 'sans' ? 'sans' : 'serif'})` }">
                    {{ f.name }}
                  </span>
                  <span class="ds">{{ f.desc }}</span>
                  <span class="chip">{{ f.files.length }} 款字重</span>
                </div>
                <div v-if="!fontLibrary.length" class="set-note warn-note">
                  <Icon name="info" size="sm" />
                  没读到字体库：开发版请确认 src-tauri/fonts 存在，安装版请确认程序目录下有 fonts 文件夹。
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                字体随安装包一起分发，安装在程序目录的 fonts 里：思源黑体、思源宋体、霞鹜文楷、JetBrains Mono（OFL 开源）；鸿蒙黑体（华为免费商用协议，原样分发）；Ubuntu 与 Ubuntu Mono（OFL）。微软雅黑（Microsoft YaHei UI）不随包分发，直接用这台电脑已装的。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 编辑器 -->
      <template v-else-if="nav === 'editor'">
        <div class="hd">
          <h2>编辑器</h2>
          <p>正文的字体、字号、行距、栏宽与缩进，只影响阅读与写作正文，不改界面。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>正文排版</b>
              <span class="tag">{{ editorFontName }} · {{ editorSize }} px · {{ lineHeightLabel }} 行高</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>正文字体</b><span>默认思源宋体，长篇阅读更稳；霞鹜文楷更接近手写。</span></div>
                <div class="ctl">
                  <select class="select" v-model="editorFont">
                    <option value="system">系统宋体</option>
                    <option v-for="f in textFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>正文字号</b><span>标题与行距会随字号一起缩放。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="editorSize">
                    <option :value="14">14 px</option>
                    <option :value="15">15 px</option>
                    <option :value="16">16 px · 默认</option>
                    <option :value="17">17 px</option>
                    <option :value="18">18 px</option>
                    <option :value="20">20 px</option>
                    <option :value="22">22 px</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>行高</b><span>中文正文 1.8 左右比较舒服，行距越小单屏信息越多。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="editorLineHeight">
                    <option :value="1.6">1.60 · 紧凑</option>
                    <option :value="1.7">1.70</option>
                    <option :value="1.85">1.85 · 默认</option>
                    <option :value="2">2.00</option>
                    <option :value="2.2">2.20 · 宽松</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>段间距</b><span>段落之间的空白，与行高叠加生效。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="editorParaGap">
                    <option :value="8">8 px · 紧凑</option>
                    <option :value="12">12 px</option>
                    <option :value="14">14 px · 默认</option>
                    <option :value="18">18 px</option>
                    <option :value="22">22 px · 宽松</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>正文栏宽</b><span>当前 {{ widthLabel }}；窄栏更利阅读，铺满可用整块窗口。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="editorWidth">
                    <option :value="640">640 px · 窄</option>
                    <option :value="700">700 px</option>
                    <option :value="760">760 px</option>
                    <option :value="860">860 px · 默认</option>
                    <option :value="960">960 px · 宽</option>
                    <option :value="0">铺满窗口</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>段首缩进</b><span>每个正文段落首行缩进两个字符，图片段与引用不动。</span></div>
                <div class="ctl">
                  <button class="switch" :class="{ on: editorIndent }" @click="editorIndent = !editorIndent"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>代码字体</b><span>代码块与行内代码使用的等宽字体。</span></div>
                <div class="ctl">
                  <select class="select" v-model="editorMono">
                    <option value="system">系统等宽</option>
                    <option v-for="f in monoFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
                  </select>
                </div>
              </div>

              <div class="look-sample" :data-indent="editorIndent ? 'on' : 'off'">
                <div class="lp-label">预览 · {{ editorFontName }} {{ editorSize }}px / {{ editorMonoName }}</div>
                <div class="lp-body">
                  <p class="lp-h1">一级标题的样式</p>
                  <p>正文段落会按上面的字体、字号、行高与段间距排版。中文默认两字一缩进时，正文的第一行会退后两个字符。The quick brown fox jumps over 13 lazy dogs.</p>
                  <p>第二段用来确认段间距是否合适，<strong>加粗</strong>与<em>斜体</em>都还是会跟着字号缩放。</p>
                  <blockquote><p>引用段落的字号略小，颜色更淡。</p></blockquote>
                  <code>const width = paper.maxWidth;</code>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>编辑行为</b></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>自动保存</b><span>停止输入后多久写回数据库；关掉后就只按 Ctrl+S 保存。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="autosaveSeconds">
                    <option :value="0">关闭</option>
                    <option :value="1">1 秒</option>
                    <option :value="2">2 秒 · 默认</option>
                    <option :value="3">3 秒</option>
                    <option :value="5">5 秒</option>
                  </select>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>拼写检查</b><span>给正文加系统拼写检查（中文文档基本用不到，英文写作时再开）。</span></div>
                <div class="ctl">
                  <button class="switch" :class="{ on: spellcheck }" @click="spellcheck = !spellcheck"></button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                粘贴图片会自动存进附件库、正文里只留引用，这条行为始终开启，不受这里的设置影响。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 附件预览 -->
      <template v-else-if="nav === 'preview'">
        <div class="hd">
          <h2>附件预览</h2>
          <p>按扩展名决定附件卡片用哪种预览方式。音频、视频、纯文本、代码文本可以调整；HTML、PDF、Word 等依赖内置渲染器的格式固定处理。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>可配置类型</b>
              <span class="tag">按扩展名 · 小写、不带点</span>
            </div>
            <div class="bd">
              <div v-for="g in PREVIEW_GROUPS" :key="g.id" class="preview-group">
                <div class="pg-head">
                  <div class="pg-title">
                    <b>{{ g.name }}</b>
                    <span>{{ g.desc }}</span>
                  </div>
                  <div class="pg-tools">
                    <span class="chip">{{ previewList(g.id).length }} 个</span>
                    <button class="btn" @click="resetPreviewGroup(g.id)">恢复默认</button>
                  </div>
                </div>
                <div class="preview-chips">
                  <button
                    v-for="ext in visiblePreviewList(g.id)"
                    :key="ext"
                    type="button"
                    class="chip ext"
                    :title="`移除 .${ext}`"
                    @click="removePreviewExt(g.id, ext)"
                  >
                    {{ ext }}<span class="x">×</span>
                  </button>
                  <button
                    v-if="hiddenPreviewCount(g.id) > 0"
                    type="button"
                    class="chip more"
                    @click="previewExpanded[g.id] = !previewExpanded[g.id]"
                  >
                    {{ previewExpanded[g.id] ? "收起" : `还有 ${hiddenPreviewCount(g.id)} 个` }}
                  </button>
                  <span v-if="!previewList(g.id).length" class="preview-empty">还没有扩展名</span>
                </div>
                <div class="preview-add">
                  <input
                    class="db-input"
                    v-model="previewDrafts[g.id]"
                    :placeholder="g.placeholder"
                    @keydown.enter.prevent="addPreviewExt(g.id)"
                  />
                  <button class="btn" @click="addPreviewExt(g.id)">添加</button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                可以一次粘贴多个扩展名，用逗号或空格分开；同一扩展名只能属于一组。点击扩展名标签即可移除。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>固定渲染型</b>
              <span class="tag">内置渲染器</span>
            </div>
            <div class="bd">
              <div class="preview-fixed">
                <span
                  v-for="f in RENDER_FORMATS"
                  :key="f.label"
                  class="chip"
                  :class="{ warn: !f.ready }"
                >
                  {{ f.label }} · {{ renderExtLabel(f) }}<template v-if="!f.ready">（待支持）</template>
                </span>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                PDF、Word（.docx / .docm / .dotx）、HTML（.html / .htm / .xhtml）、Excel（.xlsx / .xls / .xlsm / .xlsb / .ods）、PowerPoint（.pptx / .pptm / .ppsx / .potx）、PSD / PSB、AI 均为内置渲染器；.ai 需要文件里带 PDF 兼容数据，PSD / PSB 只显示合成图。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>自动识别与其它</b>
              <span class="tag">不参与配置</span>
            </div>
            <div class="bd">
              <div class="preview-fixed">
                <span v-for="ext in AMBIGUOUS_PREVIEW_EXT" :key="ext" class="chip">
                  .{{ ext }} · 自动识别
                </span>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                .ts / .m2ts / .mts 可能是 TypeScript 源码，也可能是 MPEG-TS 视频；打开前会读文件头判断，不能放进音频、视频或代码组。exe、dll、zip 等未列出的扩展名默认归“其它”，不提供预览。
                图片继续走正文图片节点：jpg、png、gif、svg、webp、bmp 等由浏览器原生能力显示，不参与这里的分组。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 扩展 -->
      <template v-else-if="nav === 'extensions'">
        <div class="hd">
          <h2>扩展</h2>
          <p>可选插件，默认全部关着。点亮之后编辑器会换一套插件组合，重新把当前文档解析一遍。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>编辑器扩展</b>
              <span class="tag">{{ extCount ? `${extCount} 个已开启` : "全部关闭" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>公式渲染</b>
                  <span>把正文里的 $…$ 与 $$…$$ 用 KaTeX 排成公式，矩阵、分式、根号都能正常显示。关闭时它们就是普通 Markdown 原文，跟以前完全一样。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: mathEnabled }" @click="mathEnabled = !mathEnabled"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>Mermaid 图表</b>
                  <span>把 <code>```mermaid</code> 代码块画成流程图、时序图、思维导图、ER 图（关系图）、甘特图和状态图。关闭时它还是普通代码块，源码一字不动。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: mermaidEnabled }" @click="mermaidEnabled = !mermaidEnabled"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>统计图</b>
                  <span>把 <code>```chart</code> 代码块画成柱状图、折线图、饼图和环形图；块里写 type / title / labels / data 四行就够了。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: chartEnabled }" @click="chartEnabled = !chartEnabled"></button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                图表都支持点一下就地改源码（公式改 LaTeX），改完点「保存」或 Ctrl+Enter；开启后用编辑区工具栏的「插入图表」下拉选图种，插进去就是带示例的代码块。<br />
                这些开关会同时写进数据文件夹的 <code>.desktopdocs/desktopdocs.cfg</code>，用 AES-256-GCM 加密成二进制，换机器时随库一起带走。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 语音 -->
      <template v-else-if="nav === 'speech'">
        <div class="hd">
          <h2>语音</h2>
          <p>给文档加一个「朗读」按钮。默认关闭；打开后只对当前打开的文档生效，不改正文、不写库。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>朗读当前文档</b>
              <span class="tag">{{ ttsOn ? "已开启" : "默认关闭" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>启用语音朗读</b>
                  <span>在编辑区顶部显示「朗读」按钮。走微软 Edge 的在线自然音色，不需要 Azure 账号；长文按段合成，第一段出来就开始播，不用整篇等完，之后同一段会直接用临时缓存。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: ttsOn }" @click="ttsOn = !ttsOn"></button>
                </div>
              </div>

              <template v-if="ttsOn">
                <div class="set-row">
                  <div class="txt">
                    <b>音色</b>
                    <span>普通话、粤语、台湾国语、东北话、陕西话和英文都在同一份列表里。</span>
                  </div>
                  <div class="ctl">
                    <select class="select" v-model="ttsVoice">
                      <option v-for="v in READ_ALOUD_VOICES" :key="v.id" :value="v.id">
                        {{ v.name }} · {{ v.lang }} · {{ v.gender }}
                      </option>
                    </select>
                  </div>
                </div>

                <div class="set-row">
                  <div class="txt">
                    <b>语速</b>
                    <span>负值慢一点，正值快一点，最高 6 倍速；超过 2 倍速的部分由播放器继续加速，不改系统音量。当前 {{ (1 + ttsRate / 100).toFixed(1) }}x。</span>
                  </div>
                  <div class="ctl">
                    <input class="range" type="range" min="-50" max="500" step="10" v-model.number="ttsRate" />
                    <span class="range-val">{{ (1 + ttsRate / 100).toFixed(1) }}x</span>
                  </div>
                </div>

                <div class="set-row">
                  <div class="txt">
                    <b>预加载</b>
                    <span>读到第 N 段时，后台已经在合成后面这几段，接续播放不会卡；段数越多越顺，但同时连线的语音请求也越多，更容易被限流。</span>
                  </div>
                  <div class="ctl">
                    <select class="select" v-model.number="ttsPrefetch">
                      <option v-for="n in TTS_PREFETCH_MAX" :key="n" :value="n">{{ n }} 段</option>
                    </select>
                  </div>
                </div>

                <div class="set-row">
                  <div class="txt">
                    <b>试听</b>
                    <span>用上面这句固定短句听一下音色和语速；试听不落缓存，也不占文档的朗读额度。</span>
                  </div>
                  <div class="ctl">
                    <button class="btn" @click="testTtsVoice">
                      <Icon :name="ttsTesting ? 'pause' : 'volume'" size="sm" />{{ ttsTesting ? "停止" : "试听" }}
                    </button>
                  </div>
                </div>
              </template>

              <div class="set-note">
                <Icon name="info" size="sm" />
                这是个人自用通道，不是微软公开授权的正式 API：不承诺长期可用，也不要用在商用产品里。音频只落在系统临时目录
                <code>DesktopDocs\tts</code>，不会进文档库，也不会被 Git 备份；退出系统后可自行清理。关闭总开关后，「朗读」按钮和设置项都会消失。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 索引 -->
      <template v-else-if="nav === 'index'">
        <div class="hd">
          <h2>索引</h2>
          <p>全文检索靠独立的倒排索引：标题、目录、标签和正文都会进去，但索引只是一份可重建的缓存，正文始终在 documents/ 里。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>全文索引</b>
              <span class="tag" :class="{ warn: idxStateWarn }">{{ idxStateText }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>启用全文索引</b>
                  <span>关掉后不再建索引，Ctrl+K 搜正文直接返回空结果；已有索引文件留在磁盘上，重新打开只补建缺的部分。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: app.settings.searchIndexEnabled }" @click="toggleSearchIndex"></button>
                </div>
              </div>

              <div v-if="app.settings.searchIndexEnabled">
                <div v-if="idxState" class="usage-bar">
                  <i :style="{ width: idxPercent + '%', background: 'var(--brand)' }"></i>
                </div>
                <div class="set-note" :class="{ 'warn-note': !!idxError }">
                  <Icon name="info" size="sm" />
                  <span v-if="idxError">读不到索引状态：{{ idxError }}</span>
                  <span v-else-if="idxState?.building">
                    正在建立 {{ idxState.indexed }} / {{ idxState.total }} 篇（{{ idxPercent }}%）。后台每轮最多处理 24 篇，写完自动停；不影响继续写作和保存。
                  </span>
                  <span v-else-if="idxState">
                    已建 {{ idxState.indexed }} / {{ idxState.total }} 篇{{ idxState.pending ? `，还有 ${idxState.pending} 篇等后台补建` : "" }}{{ idxState.stale ? `，另有 ${idxState.stale} 条残留待清理` : "" }}。
                  </span>
                  <span v-else>正在读取索引状态…</span>
                </div>
              </div>

              <div class="set-row">
                <div class="txt">
                  <b>重建索引</b>
                  <span>清空现有索引，交给后台线程逐篇重建；命令立即返回，不会卡住界面。正文没变时指纹对得上，重建也会跳过。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.settings.searchIndexEnabled || idxBusy || idxState?.building" @click="rebuildIndex">
                    <Icon name="refresh" size="sm" />{{ idxBusy ? "处理中…" : "重建" }}
                  </button>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>索引文件</b>
              <span class="tag">{{ idxState?.encrypted ? "SQLCipher 密文" : "未加密 / 无文件" }}</span>
            </div>
            <div class="bd">
              <div class="path-box">
                <div class="p">
                  <Icon name="database" size="sm" />
                  <span class="v">{{ idxState?.path || (app.settings.vaultPath ? app.settings.vaultPath + "\\.desktopdocs\\index\\search.db" : "还没有打开文档库") }}</span>
                </div>
                <button class="btn" @click="openSub('.desktopdocs/index')">打开目录</button>
              </div>
              <div class="set-row">
                <div class="txt"><b>大小</b><span>索引主文件加 WAL 的占用；文档多了会跟着长，但始终远小于正文和附件。</span></div>
                <div class="ctl"><span class="chip">{{ fmtSize(idxState?.bytes || 0) }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>最后写入</b><span>后台对账每 500 ms 跑一次，只有真的要补建时才写文件。</span></div>
                <div class="ctl"><span class="chip">{{ fmtGitTime((idxState?.updated || 0) * 1000) }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>加密</b>
                  <span v-if="idxState?.encrypted">整个 search.db 用 SQLCipher 加密，密钥单独存在主库 meta 里；主库设了密码时，这把钥匙也一起受保护。</span>
                  <span v-else>当前索引文件不是密文。发布版会加密整个 search.db；开发构建不带 SQLCipher，索引保持明文。</span>
                </div>
                <div class="ctl">
                  <span class="chip" :class="{ ok: idxState?.encrypted }">{{ idxState?.encrypted ? "已加密" : "明文" }}</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>随备份</b>
                  <span>search.db 会跟着 Git 快照一起提交，恢复后不用重建；WAL 和 SHM 仍然不进仓库，靠 checkpoint 在备份前收干净。</span>
                </div>
                <div class="ctl">
                  <span class="chip" :class="{ ok: app.settings.gitEnabled }">{{ app.settings.gitEnabled ? "随快照" : "未开备份" }}</span>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>其他</b><span class="tag">可重建缓存</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>索引了什么</b>
                  <span>标题、目录、标签和正文。词项先按本库密钥做 HMAC-SHA256 再写进索引：中文逐字、英文 2–8 字符前缀，索引文件里看不到明文关键词。</span>
                </div>
                <div class="ctl"><span class="chip">标题 · 目录 · 标签 · 正文</span></div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                索引不是备份源：删掉或损坏都可以由后台按指纹重建。真正的正文在 <code>documents/</code>，备份也以那里和主库为准。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 接口 -->
      <template v-else-if="nav === 'api'">
        <div class="hd">
          <h2>接口</h2>
          <p>给外部脚本（自己的采集流程、Python、curl）留一个入口：先把接口打开，再把要开放的文档标记出来。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t">
              <b>开放接口</b>
              <span class="tag">{{ apiEnabled ? "已开启" : "已关闭" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>开启 API</b>
                  <span>开启后左侧栏多出第五个入口「接口」，右键文档也能把它标记成「可被 API 调用」；关掉后入口和标记入口一起隐藏，屏幕上不留痕迹。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: apiEnabled }" @click="apiEnabled = !apiEnabled"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>已开放文档</b>
                  <span>标记成可被 API 调用的文档数量。关掉接口不会清掉标记，重新打开还在。</span>
                </div>
                <div class="ctl"><span class="chip">{{ apiCount }} 篇</span></div>
              </div>
            </div>
          </div>
          <div class="set-card">
            <div class="t">
              <b>服务状态</b>
              <span class="tag">{{ apiState?.running ? "运行中" : "未启动" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>本地 HTTP 服务</b>
                  <span v-if="apiState?.running">
                    只监听本机 127.0.0.1:{{ apiState.port }}，不对外网开放，也不接受浏览器页面发起的请求。端口每次启动随机，地址写在配置文件 api.json 里，脚本读它就行。
                  </span>
                  <span v-else>接口关着，服务不放行。打开上面的开关，这里会显示真实端口和可复制的基础地址。</span>
                </div>
                <div class="ctl">
                  <span class="chip" v-if="apiState?.running">{{ apiState.base }}</span>
                  <button class="btn" v-if="apiState?.running" @click="copyApiBase">复制地址</button>
                </div>
              </div>
              <div class="set-row" v-if="apiState?.running">
                <div class="txt">
                  <b>能拿走什么</b>
                  <span>
                    列出全部已标记文档，按 path 取整篇 markdown，或直接下载 .md；文档里用到的图片也能按地址取回。拿到的是一份明文副本，怎么改都是你的事，不会回流到这里。
                  </span>
                </div>
                <div class="ctl"><span class="chip">只读</span></div>
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 安全与加密 -->
      <template v-else-if="nav === 'security'">
        <div class="hd">
          <h2>安全与加密</h2>
          <p>
            两个密码分工不同：访问密码只负责开门（可改、可清、可用密保找回），数据库密码只负责整库加密（丢了只能重建）。
            访问密码与密保存在这个文档库里；数据库密码不进文件夹，文件夹里也没有别的元文件。
          </p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>访问密码</b><span class="tag">{{ app.hasKey ? "已设置" : "未设置" }}</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>进入应用用这一个</b>
                  <span>启动、自动锁定、从托盘唤醒都只认它；改它、清它都不碰数据库，也不会重新加密库。</span>
                </div>
                <div class="ctl">
                  <button class="btn" @click="openKey">{{ app.hasKey ? "修改" : "设置" }}</button>
                  <button class="btn" :disabled="!app.hasKey" @click="openClear">清除</button>
                </div>
              </div>
              <div v-if="keyEdit" class="set-row">
                <div class="txt">
                  <b>{{ app.hasKey ? "换一个新的访问密码" : "给这个库设一个访问密码" }}</b>
                  <span>
                    {{
                      app.hasKey
                        ? "先验现在这个，再输新的；只改门锁记录，数据库和文档一个字不动。"
                        : "设好之后，启动、自动锁定、从托盘唤醒都会先停在解锁界面。"
                    }}
                  </span>
                </div>
                <div class="ctl col">
                  <input
                    v-if="app.hasKey"
                    v-model="keyCur"
                    class="db-input wide"
                    type="password"
                    placeholder="现在的访问密码"
                    autocomplete="off"
                    @keydown.enter.prevent="saveKey"
                  />
                  <input
                    v-model="keyPwd"
                    class="db-input wide"
                    type="password"
                    :placeholder="app.hasKey ? '新访问密码（至少 8 位）' : '访问密码（至少 8 位）'"
                    autocomplete="off"
                    @keydown.enter.prevent="saveKey"
                  />
                  <div class="row">
                    <input
                      v-model="keyPwd2"
                      class="db-input"
                      type="password"
                      placeholder="再输一次确认"
                      autocomplete="off"
                      @keydown.enter.prevent="saveKey"
                    />
                    <button class="btn" @click="closeKey">取消</button>
                    <button class="btn primary" :disabled="keyBusy" @click="saveKey">
                      {{ keyBusy ? "保存中…" : "保存" }}
                    </button>
                  </div>
                </div>
              </div>
              <div v-if="!app.hasRecovery && app.hasKey && !keyEdit" class="set-note">
                <Icon name="key" size="sm" />
                没设密保就记牢它：忘了只能先用数据库密码验证，再清除重设。
              </div>
              <div v-if="clearKind === 'access'" class="set-row">
                <div class="txt">
                  <b>先验原密码，再输 y</b>
                  <span>输对访问密码之后，会再让你手打一个 y 确认，避免误清。</span>
                </div>
                <div class="ctl">
                  <input
                    ref="clearEl"
                    v-model="clearPwd"
                    class="db-input"
                    type="password"
                    placeholder="原访问密码"
                    autocomplete="off"
                    @keydown.enter.prevent="doClear"
                    @keydown.esc.prevent="closeClear"
                  />
                  <button class="btn" @click="closeClear">取消</button>
                  <button class="btn danger" :disabled="clearBusy" @click="doClear">
                    {{ clearBusy ? "校验中…" : "验证并清除" }}
                  </button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                {{
                  app.hasKey
                    ? app.hasRecovery
                      ? "存在库内的 security 表 · 已设密保，忘记可以用问题答案重置"
                      : "存在库内的 security 表 · 没设密保，忘记只能先用数据库密码验证再清除"
                    : "还没设访问密码，这个库现在没有入口保护"
                }}
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>数据库密码</b>
              <span class="tag">{{ app.hasDbKey ? "已加密" : app.dbState === "corrupt" ? "库文件读不出" : "明文库" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>整库加密，钥匙只在你手里</b>
                  <span>设了它，库文件头和内容都是密文，删掉任何配置文件也读不出文档；换一台电脑要重新输一次。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.secure" @click="openDbPwd">{{ app.hasDbKey ? "更换" : "设置" }}</button>
                </div>
              </div>
              <div v-if="dbEdit" class="set-row">
                <div class="txt">
                  <b>{{ app.hasDbKey ? "换数据库密码" : "给这个明文库设数据库密码" }}</b>
                  <span>{{ app.hasDbKey ? "换密码会把整库用新口令重新加密（大库要等一会儿），旧口令立刻作废。" : "整库就地加密成密文，之后启动要先输它。" }}</span>
                </div>
                <div class="ctl col">
                  <input
                    v-if="app.hasDbKey"
                    ref="dbEl"
                    v-model="dbPwd"
                    class="db-input wide"
                    type="password"
                    placeholder="当前数据库密码"
                    autocomplete="off"
                    @keydown.esc.prevent="closeDbPwd"
                  />
                  <div class="row">
                    <input
                      ref="dbEl2"
                      v-model="dbPwd2"
                      class="db-input"
                      type="password"
                      :placeholder="app.hasDbKey ? '新的密码（至少 8 位）' : '数据库密码（至少 8 位）'"
                      autocomplete="off"
                      @keydown.enter.prevent="saveDbPwd"
                      @keydown.esc.prevent="closeDbPwd"
                    />
                    <button class="btn" @click="closeDbPwd">取消</button>
                    <button class="btn primary" :disabled="dbBusy" @click="saveDbPwd">
                      {{ dbBusy ? "处理中…" : app.hasDbKey ? "重新加密" : "加密" }}
                    </button>
                  </div>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                {{
                  !app.secure
                    ? "当前构建不带 SQLCipher，无法满足“数据库必须加密”的要求（正式版才启用）。"
                    : app.hasDbKey
                      ? "库已加密：打开前先输数据库密码；这台电脑记过的话会自动带上。数据库密码只能更换，不能清除回明文。"
                      : "这个库还没加密。正式版要求数据库必须加密，请先设置数据库密码把它就地加密。"
                }}
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>这台电脑记住的数据库密码</b>
              <span class="tag">{{ app.credSaved ? "已记住" : "未记住" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>启动时自动带上</b>
                  <span>记住之后启动不用再输长密码；换台电脑就没有这份记忆了。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.credSaved" @click="forgetCred">清除</button>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>密保问题</b>
              <span class="tag">{{ app.hasRecovery ? "已设置" : "未设置" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>忘记访问密码时用它找回</b>
                  <span>问题和答案都只存在这个文档库里（答案只存派生值）；答对就直接换新访问密码，不动数据库密码。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.hasKey" @click="openRecovery">
                    {{ app.hasRecovery ? "更换" : "设置" }}
                  </button>
                  <button class="btn" :disabled="!app.hasRecovery" @click="dropRec">清除</button>
                </div>
              </div>
              <div v-if="recEdit" class="set-row">
                <div class="txt">
                  <b>问题与答案</b>
                  <span>问题明文保存（锁屏时会显示），答案只存派生值，不区分大小写。</span>
                </div>
                <div class="ctl col">
                  <input v-model="recQ" class="db-input wide" type="text" placeholder="问题，例如：第一台电脑叫什么" />
                  <div class="row">
                    <input v-model="recA" class="db-input" type="text" placeholder="答案（至少 2 个字）" />
                    <button class="btn" @click="recEdit = false">取消</button>
                    <button class="btn primary" :disabled="recBusy" @click="saveRec">
                      {{ recBusy ? "保存中…" : "保存" }}
                    </button>
                  </div>
                </div>
              </div>
              <div v-if="app.hasRecovery && !recEdit" class="set-note">
                <Icon name="key" size="sm" />
                当前问题：{{ app.recoveryQuestion }}
              </div>
            </div>
          </div>

          <div class="set-card danger-card">
            <div class="t"><b>危险操作</b></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>重置文档库</b><span>清空索引与配置，Markdown 原文件与附件保留在磁盘上。</span></div>
                <div class="ctl"><button class="btn danger" @click="toast('原型阶段不执行删除')">重置</button></div>
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 通用 -->
      <template v-else-if="nav === 'general'">
        <div class="hd">
          <h2>通用</h2>
          <p>启动与锁定的行为。打开文档默认进阅读模式，点「编辑」才进入编辑态，这条是固定行为。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>启动与锁定</b></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>启动时的门锁</b><span>只要这个库设了访问密码，启动就一定先停在解锁界面——这条不再单独开关。</span></div>
                <div class="ctl">
                  <span class="chip">{{ app.hasKey ? "已启用" : "未设访问密码" }}</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>空闲自动锁定</b>
                  <span v-if="app.hasKey">离开电脑一段时间后自动回到解锁界面，编辑内容会先自动保存。</span>
                  <span v-else>还没设访问密码，这一项和「立即锁定」都不生效 —— 先到「安全」里设一个访问密码。</span>
                </div>
                <div class="ctl">
                  <select class="select" v-model.number="autoLock" :disabled="!app.hasKey">
                    <option :value="0">从不</option>
                    <option :value="1">1 分钟</option>
                    <option :value="5">5 分钟</option>
                    <option :value="15">15 分钟</option>
                    <option :value="30">30 分钟</option>
                  </select>
                  <button class="btn" title="没设访问密码时锁定挡不住任何人" @click="doLock">
                    立即锁定
                  </button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>开机自启</b>
                  <span>登录 Windows 后自动打开 {{ APP_NAME }}；只写当前用户的启动项，不需要管理员权限。</span>
                </div>
                <div class="ctl">
                  <span class="chip">{{ autostart ? "已开启" : "未开启" }}</span>
                  <button
                    class="switch"
                    :class="{ on: autostart }"
                    :disabled="!isTauri || autostartBusy"
                    @click="toggleAutostart"
                  ></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>新建文档位置</b><span>新建的文档一律落在当前目录树的「笔记」根下，可在左侧目录里拖动归档。</span></div>
                <div class="ctl"><span class="chip">文档库/</span></div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>后台与快捷键</b>
              <span class="tag">{{ hideTrayIcon ? "托盘已隐藏" : closeToTray ? "常驻托盘" : "关窗即退出" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>隐藏托盘图标</b>
                  <span>从任务栏通知区收起图标和菜单；窗口退到后台后，用下面的快捷键或再次启动程序唤回。</span>
                </div>
                <div class="ctl">
                  <span class="chip">{{ hideTrayIcon ? "已隐藏" : "显示中" }}</span>
                  <button class="switch" :class="{ on: hideTrayIcon }" @click="hideTrayIcon = !hideTrayIcon"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>关窗时收进托盘</b>
                  <span v-if="hideTrayIcon">托盘图标已隐藏：点右上角 × 仍会退到后台，之后用显示 / 隐藏快捷键或再次启动程序唤回。</span>
                  <span v-else>点右上角 × 不退出程序，缩到托盘继续待命；要真正结束得用托盘菜单里的「退出 {{ APP_NAME }}」。</span>
                </div>
                <div class="ctl">
                  <button class="switch" :class="{ on: closeToTray }" @click="closeToTray = !closeToTray"></button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>显示 / 隐藏快捷键</b>
                  <span>在任何程序里按下都能把窗口唤到最前，再按一次收回托盘。点右边方框直接按键改。</span>
                </div>
                <div class="ctl">
                  <input
                    ref="hkEl"
                    class="hk-input"
                    :class="{ rec: capturing === 'toggle' }"
                    readonly
                    :value="capturing === 'toggle' ? '按下组合键…' : hotkeyLabel"
                    @click="startHotkeyCapture('toggle')"
                    @blur="capturing = ''"
                  />
                  <button v-if="hotkeyToggle" class="btn" @click="clearHotkey">清除</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>截图快捷键</b>
                  <span>默认 Alt + A，按下直接进框选；键位可改，和微信 / QQ 撞车也不怕。清空后仍可从托盘菜单截图。</span>
                </div>
                <div class="ctl">
                  <input
                    ref="hkShotEl"
                    class="hk-input"
                    :class="{ rec: capturing === 'shot' }"
                    readonly
                    :value="capturing === 'shot' ? '按下组合键…' : hotkeyShotLabel"
                    @click="startHotkeyCapture('shot')"
                    @blur="capturing = ''"
                  />
                  <button v-if="hotkeyShot" class="btn" @click="clearShotHotkey">清除</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>截图默认去向</b>
                  <span>按回车 / 点「完成」时直接执行；标注条上的另外几个按钮随时可以改主意。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :class="{ on: shotAction === 'copy' }" @click="shotAction = 'copy'">复制</button>
                  <button class="btn" :class="{ on: shotAction === 'save' }" @click="shotAction = 'save'">另存为</button>
                  <button class="btn" :class="{ on: shotAction === 'insert' }" @click="shotAction = 'insert'">插入文档</button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                托盘图标：左键单击显示 / 隐藏窗口，右键出菜单（显示主窗口、隐藏到托盘、截图、全屏截图、退出）。隐藏托盘图标后，这两条入口一并收起。快捷键要求至少带一个修饰键，被别的程序占用时会提示换一个，且显示 / 隐藏与截图不能设成同一个组合。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>语音缓存</b>
              <span class="tag">{{ ttsCacheFiles }} 个文件 · {{ ttsCacheLabel }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>缓存占用</b>
                  <span>朗读时把合成结果加密后存在临时目录，下次读到同一段直接解密复用；磁盘上只有密文，别人翻到也看不出内容。</span>
                </div>
                <div class="ctl">
                  <span class="chip">{{ ttsCacheLabel }} / {{ ttsCacheFiles }} 个文件</span>
                  <button class="btn" :disabled="ttsCacheBusy || !isTauri" @click="clearTtsCache">
                    清理缓存
                  </button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>缓存上限</b>
                  <span>超过上限时从最早生成的文件开始清理，正在播放的那段会保留。范围 {{ TTS_CACHE_MIN_MB }}–{{ TTS_CACHE_MAX_MB }} MB。</span>
                </div>
                <div class="ctl">
                  <select class="select" v-model.number="ttsCacheMb" :disabled="!isTauri">
                    <option v-for="n in ttsCacheOptions" :key="n" :value="n">{{ n }} MB</option>
                  </select>
                </div>
              </div>
              <div class="set-note">
                <Icon name="shield" size="sm" />
                缓存文件使用 AES-256-GCM 加密，密钥由 Windows DPAPI 保护；预加载和播放时才在内存里解密，磁盘上不会留下明文音频。清理缓存只删除朗读临时文件，不影响文档与附件。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 快捷键 -->
      <template v-else-if="nav === 'keys'">
        <div class="hd">
          <h2>快捷键</h2>
          <p>全局快捷键，焦点在正文里时同样生效（Ctrl+S 之类除外系统保留的键位）。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>键盘</b></div>
            <div class="bd">
              <div v-for="k in SHORTCUTS" :key="k.name" class="set-row key-row">
                <div class="txt"><b>{{ k.name }}</b><span>{{ k.desc }}</span></div>
                <div class="ctl">
                  <span v-for="c in k.keys" :key="c" class="kbd">{{ c }}</span>
                </div>
              </div>
              <div class="set-row key-row">
                <div class="txt"><b>显示 / 隐藏窗口</b><span>全局生效，窗口收在托盘里也能唤出来；键位在「通用」里改</span></div>
                <div class="ctl">
                  <span v-for="c in hkChips" :key="c" class="kbd">{{ c }}</span>
                </div>
              </div>
              <div class="set-row key-row">
                <div class="txt"><b>截图</b><span>全局生效，直接进框选；键位在「通用」里改</span></div>
                <div class="ctl">
                  <span v-for="c in hkShotChips" :key="c" class="kbd">{{ c }}</span>
                </div>
              </div>
              <div class="set-row key-row">
                <div class="txt"><b>截图标注</b><span>覆盖层里可用（框选后）：Esc 取消、Enter 完成</span></div>
                <div class="ctl">
                  <span class="kbd">Ctrl</span><span class="kbd">Z</span>
                  <span class="kbd">Ctrl</span><span class="kbd">C</span>
                  <span class="kbd">Ctrl</span><span class="kbd">S</span>
                </div>
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 关于 -->
      <template v-else-if="nav === 'about'">
        <div class="hd">
          <h2>关于</h2>
          <p>本地优先的写作工具：文档在自己电脑的一个文件夹里，明文结构、可选加密、可选 Git 备份，哪天不用了直接拿文件夹走人。</p>
        </div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>{{ APP_NAME }}</b><span class="tag">v{{ appVersion }}</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>技术栈</b><span>Tauri 2 · Rust · Vue 3 · TypeScript · Vite · Milkdown / ProseMirror · SQLite</span></div>
                <div class="ctl"><button class="btn" @click="copyDiag">复制版本信息</button></div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                单文件安装、无账号、无云服务。所有文档都留在自己的文件夹里，备份只发生在你自己的 Git 远端之间。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>怎么用</b><span class="tag">四步就能写起来</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>建文档</b><span>左侧目录树右键「新建文档」；电脑里现成的 <code>.md</code> 用 Ctrl+Shift+O 导入，原文件会被收进库里。</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>写正文</b><span>Markdown 所见即所得：标题、列表、表格、代码块都能直接敲；默认停笔两秒自动保存，Ctrl+S 立刻存一次。</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>插图和附件</b><span>截图直接粘贴进正文，图片自动进附件库、正文只留引用；同一张图在多篇文档里引用不会重复占空间，没人引用的会标灰。</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>找东西</b><span>Ctrl+K 命令面板搜文档和标签，右侧属性栏还能加标签、打星标，按标签筛出同一类笔记。</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>带走</b><span>单篇可以导出成 <code>.md</code>、单文件 HTML 或 PDF；整库能在「存储与数据」里一键导出成普通 Markdown 加附件。想跨机器备份或换机器就接一个自己的 Git 远端，不用它也能一直单机写。</span></div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                键位都在「快捷键」页里，那里改起来更直观。
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>当前文档库</b>
              <span class="tag">{{ app.stats.docs }} 篇 · {{ app.stats.attachments }} 个附件</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>文件夹</b>
                  <span>{{ app.settings.vaultPath || "还没有打开文档库" }}</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.settings.vaultPath" @click="revealVault">打开文件夹</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>占用</b>
                  <span>{{ fmtSize(app.stats.size) }} · 正文、附件、索引与缓存都算在里面{{ app.stats.drafts ? `，另有 ${app.stats.drafts} 份未保存草稿` : "" }}</span>
                </div>
                <div class="ctl"><span class="chip">本地</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>保护</b><span>数据库加密、入口密码、密保问题三件事，互不影响。</span></div>
                <div class="ctl">
                  <span class="chip" :class="{ ok: app.secure }">库{{ app.secure ? "已加密" : "未加密" }}</span>
                  <span class="chip" :class="{ ok: app.hasKey }">访问密码{{ app.hasKey ? "已设" : "未设" }}</span>
                  <span class="chip" :class="{ ok: app.hasRecovery }">密保{{ app.hasRecovery ? "已设" : "未设" }}</span>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>备份</b>
              <span class="tag">{{ app.settings.gitEnabled ? (app.git.isRepo ? "已启用" : "仓库异常") : "未启用" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>远端</b>
                  <span>{{ app.settings.gitRemote || "还没配远端仓库，现在只在本地存" }}</span>
                </div>
                <div class="ctl"><span class="chip">{{ app.git.latestTag || "还没有快照" }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>快照</b>
                  <span>{{ app.git.snapshots }} 个，只保留最近 {{ app.settings.gitKeepSnapshots || 30 }} 个（0 = 不清理）</span>
                </div>
                <div class="ctl"><span class="chip" :class="{ warn: gitStateWarn }">{{ gitStateText }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt">
                  <b>上次备份</b>
                  <span>{{ app.git.lastMsg || (app.git.lastAt ? "备份完成，没有需要报告的事" : "还没跑过备份") }}</span>
                </div>
                <div class="ctl">
                  <span class="chip" :class="{ warn: !app.git.lastOk }">{{ fmtGitTime(app.git.lastAt) }}</span>
                </div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t"><b>字体与许可</b><span class="tag">{{ fontLibrary.length }} 个字体族</span></div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>随包分发</b><span>思源黑体、思源宋体、霞鹜文楷、JetBrains Mono、鸿蒙黑体、Ubuntu、Ubuntu Mono。</span></div>
                <div class="ctl"><button class="btn" @click="openFontsDir">打开字体目录</button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>用本机的</b><span>微软雅黑（Microsoft YaHei UI）、宋体、楷体、Consolas 不进安装包，直接用这台电脑系统里装的那份。</span></div>
                <div class="ctl"><span class="chip">系统字体</span></div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                思源黑体 / 思源宋体 / 霞鹜文楷 / JetBrains Mono 为 SIL Open Font License 1.1；鸿蒙黑体按 HarmonyOS 字体许可原样分发；Ubuntu 与 Ubuntu Mono 为 Ubuntu Font Licence。许可全文都在字体目录里。
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 兜底 -->
      <template v-else>
        <div class="hd"><h2>{{ navs.find((n) => n.id === nav)?.name }}</h2><p>这一页没有内容。</p></div>
      </template>
    </div>
  </div>
</template>

