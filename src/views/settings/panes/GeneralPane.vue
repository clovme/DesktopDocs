<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import Icon from "../../../components/Icon.vue";
import { app, lockNow, openHelp, toast } from "../../../lib/store";
import {
  attachmentCacheClear,
  attachmentCacheInfo,
  getAutostart,
  isTauri,
  saveSettings,
  setAutostart,
  setShotHotkey,
  setToggleHotkey,
  setTrayIconVisible,
  ttsCacheInfo,
  ttsClearCache,
  ttsTrimCache,
} from "../../../lib/api";
import { APP_NAME } from "../../../lib/brand";
import { formatBytes } from "../format";

const autoLock = computed({
  get: () => app.settings.autoLockMinutes,
  set: async (v) => {
    app.settings.autoLockMinutes = Number(v);
    await saveSettings(app.settings);
  },
});

/** 标题栏的帮助按钮显示开关；关掉后 F1 / Ctrl+Shift+H 仍然可用 */
const helpButton = computed({
  get: () => app.settings.helpButton !== false,
  set: async (v: boolean) => {
    app.settings.helpButton = v;
    await saveSettings(app.settings);
    toast(v ? "标题栏会显示帮助按钮" : "已隐藏帮助按钮，按 F1 仍可打开帮助");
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

/* ---------- 语音缓存：磁盘只存密文，预加载 / 播放时才解密到内存 ---------- */

const TTS_CACHE_MIN_MB = 10;
const TTS_CACHE_MAX_MB = 4096;

/** 缓存占用（只统计磁盘上的密文文件） */
const ttsCacheBytes = ref(0);
const ttsCacheFiles = ref(0);
const ttsCacheBusy = ref(false);

const ttsCacheLabel = computed(() => formatBytes(ttsCacheBytes.value));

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

/* ---------- 附件预览缓存：锁定 / 退出时自动清 ---------- */

const previewBytes = ref(0);
const previewFiles = ref(0);
const previewBusy = ref(false);
const previewLabel = computed(() => formatBytes(previewBytes.value));

async function refreshPreviewCache() {
  try {
    const s = await attachmentCacheInfo();
    previewBytes.value = s.bytes;
    previewFiles.value = s.files;
  } catch {
    previewBytes.value = 0;
    previewFiles.value = 0;
  }
}

async function clearPreviewCache() {
  if (previewBusy.value) return;
  previewBusy.value = true;
  try {
    const before = await attachmentCacheClear();
    previewBytes.value = 0;
    previewFiles.value = 0;
    toast(before.files ? `已清理 ${formatBytes(before.bytes)} 预览缓存` : "预览缓存已经是空的");
    await refreshPreviewCache();
  } catch (e) {
    toast("清理预览缓存失败：" + String(e instanceof Error ? e.message : e));
  } finally {
    previewBusy.value = false;
  }
}

/* ---------- 全局快捷键 ---------- */

const hotkeyToggle = computed(() => app.settings.hotkeyToggle);
const hotkeyLabel = computed(() => hotkeyToggle.value.split("+").join(" + ") || "未设置");
const capturing = ref<"" | "toggle" | "shot">("");
const hkEl = ref<HTMLInputElement | null>(null);

/** 截图快捷键：默认 Alt+A，和显示 / 隐藏那条各自独立注册 */
const hotkeyShot = computed(() => app.settings.hotkeyShot ?? "");
const hotkeyShotLabel = computed(() => hotkeyShot.value.split("+").join(" + ") || "未设置");
const hkShotEl = ref<HTMLInputElement | null>(null);

/** 截完默认去向 */
const shotAction = computed({
  get: () => app.settings.shotDefaultAction ?? "copy",
  set: async (v: "copy" | "save" | "insert") => {
    app.settings.shotDefaultAction = v;
    await saveSettings(app.settings);
  },
});

/** 截图前是否隐藏主窗口：默认隐藏；关掉后可以截取本应用自己的界面 */
const shotHideWindow = computed({
  get: () => app.settings.shotHideWindow !== false,
  set: async (v: boolean) => {
    app.settings.shotHideWindow = v;
    await saveSettings(app.settings);
    toast(v ? "截图会先隐藏主窗口" : "截图会保留主窗口，本应用也会入镜");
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

onMounted(() => {
  window.addEventListener("keydown", onWinKey, true);
  void refreshAutostart();
  void refreshTtsCache();
  void refreshPreviewCache();
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onWinKey, true);
});
</script>

<template>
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
        <div class="set-row">
          <div class="txt">
            <b>截图时隐藏主窗口</b>
            <span>默认隐藏，截出来是桌面和其它程序；关掉后会把 {{ APP_NAME }} 自己的窗口一起拍进去，适合截本应用界面。</span>
          </div>
          <div class="ctl">
            <span class="chip">{{ shotHideWindow ? "隐藏" : "保留" }}</span>
            <button class="switch" :class="{ on: shotHideWindow }" @click="shotHideWindow = !shotHideWindow"></button>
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
        <b>帮助</b>
        <span class="tag">{{ helpButton ? "标题栏显示中" : "已隐藏按钮" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>标题栏显示帮助按钮</b>
            <span>关掉后标题栏不再出现问号按钮，但随时可以按 <span class="kbd">F1</span> 或 <span class="kbd">Ctrl</span>+<span class="kbd">Shift</span>+<span class="kbd">H</span> 打开帮助。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: helpButton }" @click="helpButton = !helpButton"></button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>使用手册</b>
            <span>快速开始、编辑与插入、附件预览、加密与恢复密钥、备份恢复、截图和快捷键都在里面；也能从里面补回内置的「使用文档」。</span>
          </div>
          <div class="ctl">
            <button class="btn" @click="openHelp(true)"><Icon name="help" size="sm" />打开帮助</button>
          </div>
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

    <div class="set-card">
      <div class="t">
        <b>附件预览缓存</b>
        <span class="tag">{{ previewFiles }} 个文件 · {{ previewLabel }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>临时解密文件</b>
            <span>用系统程序打开附件时会先解密到本机临时目录；超过预览内存上限的大附件也会落在这里。锁定、退出或下次启动都会自动清空，也可以现在手动清理。</span>
          </div>
          <div class="ctl">
            <span class="chip">{{ previewLabel }} / {{ previewFiles }} 个文件</span>
            <button class="btn" :disabled="previewBusy || !isTauri" @click="clearPreviewCache">
              清理缓存
            </button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="shield" size="sm" />
          缓存位于 %LOCALAPPDATA%\DesktopDocs\preview，不进数据文件夹、不参与 Git 备份；锁定和退出时会自动删除。
        </div>
      </div>
    </div>
  </div>
</template>
