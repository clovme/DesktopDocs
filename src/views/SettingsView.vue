<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import Icon from "../components/Icon.vue";
import {
  app,
  askTypedConfirm,
  changeDbPassword,
  clearAccessPassword,
  clearDbPassword,
  clearRecovery,
  exportToFolder,
  forgetDevicePassword,
  lockNow,
  pullNow,
  refreshGit,
  restartOnboarding,
  saveActive,
  saveGitRemote,
  syncNow,
  saveRecovery,
  setDbPassword,
  toast,
  updateLook,
  verifyAccess,
} from "../lib/store";
import { apiStatus, openExternal, pickFolder, pickImage, saveSettings, setToggleHotkey, verifyDbPassword } from "../lib/api";
import { copyText } from "../lib/clipboard";
import { APP_NAME } from "../lib/brand";
import { fontLibrary, fontsOfKind, loadFonts } from "../lib/fonts";
import type { Settings } from "../lib/types";

const nav = ref<"general" | "appearance" | "editor" | "storage" | "sync" | "security" | "keys" | "about" | "api">("appearance");

const navs = [
  { id: "appearance", name: "外观", icon: "sun" },
  { id: "editor", name: "编辑器", icon: "pen" },
  { id: "general", name: "通用", icon: "settings" },
  { id: "storage", name: "存储与数据", icon: "disk" },
  { id: "sync", name: "同步", icon: "refresh" },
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

/* ---------- 清除密码：先验原密码，再输 y 才真清 ---------- */

const clearKind = ref<"" | "access" | "db">("");
const clearPwd = ref("");
const clearBusy = ref(false);
const clearEl = ref<HTMLInputElement | null>(null);

async function openClear(kind: "access" | "db") {
  clearKind.value = kind;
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
  const kind = clearKind.value;
  if (!kind) return;
  const p = clearPwd.value.trim();
  if (!p) {
    toast("先输原来的密码");
    return;
  }
  clearBusy.value = true;
  try {
    // 第一步：考验原始密码
    const ok = kind === "access" ? await verifyAccess(p) : await verifyDbPassword(p);
    if (!ok) {
      toast(kind === "access" ? "原访问密码不对" : "原数据库密码不对");
      return;
    }
    // 第二步：必须手打 y
    const go = await askTypedConfirm({
      title: kind === "access" ? "清除访问密码？" : "清除数据库密码？",
      message:
        kind === "access"
          ? "访问密码只是一把门锁：清除后启动、锁定、唤醒都不再需要它；数据库密码、库里的文档与密保之外的东西一个字都不会变（密保一起收掉）。"
          : "清除会把整库转回明文：文件头变回 SQLite，任何人拿到这个文件夹都能直接打开看文档。要先验原密码、再手打 y。",
      expect: "y",
      ok: kind === "access" ? "清除访问密码" : "清除数据库密码",
      placeholder: "输入 y 确认",
    });
    if (!go) return;
    if (kind === "access") await clearAccessPassword();
    else await clearDbPassword(p);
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


/** 外观 / 编辑器设置统一入口：写回 settings.json 并立即生效 */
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
  | "bgImage"
  | "bgOpacity"
  | "bgBlur"
  | "bgDim"
  | "bgFit";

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
const bgImage = look("bgImage");
const bgOpacity = look("bgOpacity");
const bgBlur = look("bgBlur");
const bgDim = look("bgDim");
const bgFit = look("bgFit");

const bgName = computed(() => (bgImage.value ? bgImage.value.replace(/^.*[\\/]/, "") : ""));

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
  { keys: ["Ctrl", "N"], name: "新建文档", desc: "在当前目录树里新建一篇空文档" },
  { keys: ["Ctrl", "S"], name: "保存", desc: "立刻写回数据库，不等自动保存" },
  { keys: ["Ctrl", "Shift", "C"], name: "复制全文", desc: "把当前 Markdown 正文复制到剪贴板" },
  { keys: ["Ctrl", "Shift", "O"], name: "导入 Markdown", desc: "从磁盘挑文件收进库" },
  { keys: ["Ctrl", "Shift", "A"], name: "附件库", desc: "打开附件列表" },
  { keys: ["Ctrl", ","], name: "设置", desc: "打开这个设置页" },
  { keys: ["Ctrl", "L"], name: "立即锁定", desc: "加密版回到解锁界面" },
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

/* ---------- Git 同步 ---------- */

const gitRemoteDraft = ref(app.settings.gitRemote);

const gitAutoCommit = computed({
  get: () => !!app.settings.gitAutoCommit,
  set: async (v: boolean) => {
    app.settings.gitAutoCommit = v;
    await saveSettings(app.settings);
    toast(v ? "有改动就自动提交" : "已关掉自动提交");
  },
});

const gitAutoPush = computed({
  get: () => !!app.settings.gitAutoPush,
  set: async (v: boolean) => {
    app.settings.gitAutoPush = v;
    await saveSettings(app.settings);
    toast(v ? "提交后会推到云端" : "只提交，不推送");
  },
});

const gitPullOnStart = computed({
  get: () => !!app.settings.gitPullOnStart,
  set: async (v: boolean) => {
    app.settings.gitPullOnStart = v;
    await saveSettings(app.settings);
    toast(v ? "启动时先拉一次" : "启动不再自动拉取");
  },
});

const gitSyncMinutes = computed({
  get: () => app.settings.gitSyncMinutes,
  set: async (v: number) => {
    app.settings.gitSyncMinutes = Number(v);
    await saveSettings(app.settings);
    toast(Number(v) === 0 ? "只在手动点「立即同步」时同步" : `每 ${v} 分钟自动同步一次`);
  },
});

async function reloadGit() {
  await refreshGit();
}

async function applyRemote() {
  await saveGitRemote(gitRemoteDraft.value);
}

function fmtGitTime(ms: number) {
  if (!ms) return "还没有提交";
  const d = new Date(ms);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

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
const capturing = ref(false);
const hkEl = ref<HTMLInputElement | null>(null);

/** 进入录制态：把焦点放到方框上，同时挂一个窗口级 keydown 兜底（焦点被抢也不会漏） */
async function startHotkeyCapture() {
  capturing.value = true;
  await nextTick();
  hkEl.value?.focus();
}

function onWinKey(e: KeyboardEvent) {
  if (capturing.value) onHotkey(e);
}

watch(nav, async (v) => {
  if (v === "sync") await refreshGit();
});

onMounted(() => window.addEventListener("keydown", onWinKey, true));
onBeforeUnmount(() => window.removeEventListener("keydown", onWinKey, true));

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
  if (e.key === "Escape") {
    capturing.value = false;
    hkEl.value?.blur();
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
  hkBusy = true;
  try {
    const ok = await setToggleHotkey(accel);
    app.settings.hotkeyToggle = ok ? accel : "";
    await saveSettings(app.settings);
    capturing.value = false;
    hkEl.value?.blur();
    toast(ok ? `显示 / 隐藏已改为 ${accel.split("+").join(" + ")}` : "这个组合注册不上，换一个试试");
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
                <span class="chip">{{ app.settings.dataLocation === "program" ? "程序目录 · data" : "用户文档 · DesktopDocs" }}</span>
                <button class="btn" @click="openSub('')"><Icon name="export" size="sm" />打开</button>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                位置只有两个：用户文档下的 DesktopDocs，或程序目录下的 data。换位置走「重新引导」，旧数据不会自动搬过去。
              </div>
              <div class="set-row">
                <div class="txt"><b>首次启动配置</b><span>重新走一遍「数据文件夹 / 访问密钥 / 外观」引导，不会动已有数据。</span></div>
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
                <div class="txt"><b>保存全部</b><span>把所有未保存的改动写回文档库（并清掉草稿缓存）。</span></div>
                <div class="ctl"><button class="btn" @click="saveActive(false)">立即保存</button></div>
              </div>
            </div>
          </div>
        </div>
      </template>


      <!-- 同步 -->
      <template v-else-if="nav === 'sync'">
        <div class="hd">
          <h2>同步</h2>
          <p>数据文件夹本身就是一个 Git 仓库：元数据库、正文密文、附件、缓存整份提交，不写 .gitignore。私有库的登录交给 git 自己的凭据窗口，应用不存账号密码。</p>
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
                <button class="btn" @click="reloadGit"><Icon name="refresh" size="sm" />刷新状态</button>
              </div>
              <div class="set-row">
                <div class="txt"><b>仓库地址</b><span>改地址只动远端配置，不会覆盖工作区里已有的文件。</span></div>
                <div class="ctl col">
                  <input
                    class="git-in"
                    v-model="gitRemoteDraft"
                    placeholder="https://github.com/clovme/DesktopDocsData.git"
                    @keyup.enter="applyRemote"
                  />
                  <button class="btn" @click="applyRemote">保存</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>环境</b><span>{{ app.git.installed ? app.git.version : "这台机器没检测到 git，同步用不了" }}</span></div>
                <div class="ctl"><span class="chip">{{ app.git.branch || "main" }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>工作区</b><span>改动条数 / 领先云端 / 落后云端。落后大于 0 说明别的机器先写过。</span></div>
                <div class="ctl">
                  <span class="chip">未提交 {{ app.git.dirty }}</span>
                  <span class="chip">领先 {{ app.git.ahead }}</span>
                  <span class="chip" :class="{ warn: app.git.behind > 0 }">落后 {{ app.git.behind }}</span>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>最近一次提交</b><span>{{ app.git.commitSubject || "还没有提交记录" }}</span></div>
                <div class="ctl"><span class="chip">{{ fmtGitTime(app.git.commitTime) }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>立即同步</b><span>先看有没有改动：没有就跳过这次；有就提交，开了推送再一条龙推上去。</span></div>
                <div class="ctl">
                  <button class="btn" :disabled="app.git.busy" @click="syncNow">
                    {{ app.git.busy ? "处理中…" : "立即同步" }}
                  </button>
                  <button class="btn" :disabled="app.git.busy" @click="pullNow">立即拉取</button>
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
              <b>自动同步</b>
              <span class="tag">{{ app.settings.gitSyncMinutes ? `每 ${app.settings.gitSyncMinutes} 分钟` : "仅手动" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt"><b>自动提交</b><span>库里有改动（写文档、传附件、改标签）就自动 commit，提交消息带机名与时间。</span></div>
                <div class="ctl"><button class="switch" :class="{ on: gitAutoCommit }" @click="gitAutoCommit = !gitAutoCommit"></button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>自动推送</b><span>提交后推到云端。推之前会先 fetch：云端有新提交就停手，不覆盖别人的。</span></div>
                <div class="ctl"><button class="switch" :class="{ on: gitAutoPush }" @click="gitAutoPush = !gitAutoPush"></button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>启动时拉取</b><span>开库之前先拉一次：本机有未提交改动会先自动提交，再合并云端。</span></div>
                <div class="ctl"><button class="switch" :class="{ on: gitPullOnStart }" @click="gitPullOnStart = !gitPullOnStart"></button></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>同步间隔</b><span>每隔一段时间检查一次：有改动才提交推送，没改动直接跳过。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="gitSyncMinutes">
                    <option :value="0">仅手动</option>
                    <option :value="5">每 5 分钟</option>
                    <option :value="10">每 10 分钟</option>
                    <option :value="15">每 15 分钟</option>
                    <option :value="30">每 30 分钟</option>
                    <option :value="60">每 60 分钟</option>
                  </select>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                {{ app.git.lastMsg || "还没有同步记录。改动会在下一个间隔点被提交。" }}
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 外观 -->
      <template v-else-if="nav === 'appearance'">
        <div class="hd">
          <h2>外观</h2>
          <p>配色、界面字体与字号。界面字体用程序自带的字体库，不依赖系统里装了什么。改动即时生效，也会立刻写进设置。</p>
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
                字体随安装包一起分发，安装在程序目录的 fonts 里，均为此类应用可再分发的 OFL 开源字体（思源黑体、思源宋体、霞鹜文楷、JetBrains Mono）。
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
                    <option :value="760">760 px · 默认</option>
                    <option :value="860">860 px</option>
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
            访问密码与密保存在这个文档库里，数据库密码只记在 Windows 凭据管理器——文件夹里没有别的元文件。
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
                  <button class="btn" @click="app.view = 'lock'">{{ app.hasKey ? "修改" : "设置" }}</button>
                  <button class="btn" :disabled="!app.hasKey" @click="openClear('access')">清除</button>
                </div>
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
                  <button class="btn" :disabled="!app.hasDbKey" @click="openClear('db')">清除</button>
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
              <div v-if="clearKind === 'db'" class="set-row">
                <div class="txt">
                  <b>先验原密码，再输 y</b>
                  <span>清除等于把整库转回明文：文件头变回普通 SQLite，谁拿到这个文件夹都能直接打开。</span>
                </div>
                <div class="ctl">
                  <input
                    ref="clearEl"
                    v-model="clearPwd"
                    class="db-input"
                    type="password"
                    placeholder="原数据库密码"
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
                  !app.secure
                    ? "当前版本不带数据库加密，这个开关不可用（正式版才启用）。"
                    : app.hasDbKey
                      ? "库已加密：打开前先输数据库密码；这台电脑记过的话会自动带上。"
                      : "库现在是明文：任何人拿到这个文件夹都能直接看文档。"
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
                  <b>Windows 凭据管理器</b>
                  <span>记住之后启动不用再输长密码；代价是同一 Windows 账号下的其它程序也读得到，换电脑则没有这份记忆。</span>
                </div>
                <div class="ctl">
                  <button class="btn" :disabled="!app.credSaved" @click="forgetCred">清除</button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="key" size="sm" />
                条目名是库路径的哈希，不在凭据列表里暴露你的文件夹位置。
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
                <div class="txt"><b>空闲自动锁定</b><span>离开电脑一段时间后自动回到解锁界面，编辑内容会先自动保存。</span></div>
                <div class="ctl">
                  <select class="select" v-model.number="autoLock">
                    <option :value="0">从不</option>
                    <option :value="1">1 分钟</option>
                    <option :value="5">5 分钟</option>
                    <option :value="15">15 分钟</option>
                    <option :value="30">30 分钟</option>
                  </select>
                  <button class="btn" @click="lockNow">立即锁定</button>
                </div>
              </div>
              <div class="set-row">
                <div class="txt"><b>新建文档位置</b><span>新建的文档一律落在当前目录树的「笔记」根下，可在左侧目录里拖动归档。</span></div>
                <div class="ctl"><span class="chip">笔记/</span></div>
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="t">
              <b>后台与快捷键</b>
              <span class="tag">{{ closeToTray ? "常驻托盘" : "关窗即退出" }}</span>
            </div>
            <div class="bd">
              <div class="set-row">
                <div class="txt">
                  <b>关窗时收进托盘</b>
                  <span>点右上角 × 不退出程序，缩到托盘继续待命；要真正结束得用托盘菜单里的「退出 {{ APP_NAME }}」。</span>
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
                    :class="{ rec: capturing }"
                    readonly
                    :value="capturing ? '按下组合键…' : hotkeyLabel"
                    @click="startHotkeyCapture"
                    @blur="capturing = false"
                  />
                  <button v-if="hotkeyToggle" class="btn" @click="clearHotkey">清除</button>
                </div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                托盘图标：左键单击显示 / 隐藏窗口，右键出菜单（显示主窗口、隐藏到托盘、退出）。快捷键要求至少带一个修饰键，被别的程序占用时会提示换一个。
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
            </div>
          </div>
        </div>
      </template>

      <!-- 关于 -->
      <template v-else-if="nav === 'about'">
        <div class="hd"><h2>关于</h2><p>一个把 Markdown 文档收进本地库、又能随时导出成普通文件的写作工具。</p></div>
        <div class="stack">
          <div class="set-card">
            <div class="t"><b>{{ APP_NAME }}</b><span class="tag">v{{ appVersion }}</span></div>
            <div class="bd">
              <div class="set-row">
<div class="txt"><b>技术栈</b><span>Tauri 2 · Rust · Vue 3 · TypeScript · Vite · Milkdown / ProseMirror · SQLite</span></div>
                <div class="ctl"><span class="chip">{{ app.secure ? "加密版" : "开发版" }}</span></div>
              </div>
              <div class="set-row">
                <div class="txt"><b>字体库</b><span>{{ fontLibrary.length }} 个字体族，随安装包分发，装好即用。</span></div>
                <div class="ctl"><button class="btn" @click="openFontsDir">打开字体目录</button></div>
              </div>
              <div class="set-note">
                <Icon name="info" size="sm" />
                字体：思源黑体 / 思源宋体 / 霞鹜文楷 / JetBrains Mono，均为 SIL Open Font License 1.1，许可全文在字体目录的 OFL.txt。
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

