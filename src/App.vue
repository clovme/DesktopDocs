<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { listen } from "@tauri-apps/api/event";
import TitleBar from "./components/TitleBar.vue";
import SideBar from "./components/SideBar.vue";
import EditorPane from "./components/EditorPane.vue";
import Inspector from "./components/Inspector.vue";
import CommandPalette from "./components/CommandPalette.vue";
import ContextMenu from "./components/ContextMenu.vue";
import ConfirmDialog from "./components/ConfirmDialog.vue";
import HelpDialog from "./components/HelpDialog.vue";
import LockView from "./views/LockView.vue";
import WelcomeView from "./views/WelcomeView.vue";
import Icon from "./components/Icon.vue";
import AttachmentsView from "./views/AttachmentsView.vue";
import SettingsView from "./views/settings/SettingsView.vue";
import * as api from "./lib/api";
import { countMindNodes, isMindPath, parseMind } from "./lib/mindmap";
import { openFind } from "./lib/find";
import {
  app,
  activeTab,
  applyAttachmentRefs,
  applyAttachmentTransfer,
  boot,
  copyDocText,
  exportJob,
  helpOpen,
  importDocs,
  insertAttachmentIntoActiveDoc,
  lockNow,
  newDoc,
  openHelp,
  openLocalMarkdown,
  openSettings,
  refreshAttachments,
  saveActive,
  saveAll,
  toast,
  togglePanel,
  touchActivity,
  transferJob,
} from "./lib/store";

const palette = ref(false);
const savedAt = ref("刚刚");

/**
 * 截图覆盖层把「插入文档」这条交给了插件：插件落一个临时 PNG，
 * 再 emit `shot:committed`（crates/tauri-plugin-shot）。这里走和拖文件一样的
 * import_attachments，截图自然变成加密附件、docimg 渲染，不另开一条落盘通道。
 */
async function onShotInsert(e: { payload: { path: string; name: string | null } }) {
  try {
    const added = await api.importAttachments([e.payload.path]);
    await refreshAttachments();
    const a = added[0];
    if (!a?.id) throw new Error("没有导入成功");
    if (app.view !== "workspace") app.view = "workspace";
    await insertAttachmentIntoActiveDoc(a);
  } catch (err: any) {
    toast(`截图插入失败：${err?.message ?? err}`);
  }
}

/* ---------------- 左右面板宽度（拖动分界线改变，双击复位） ---------------- */

const SIDE_MIN = 210;
const SIDE_MAX = 460;
const INS_MIN = 220;
const INS_MAX = 520;
const SIDE_DEF = 292;
const INS_DEF = 306;
/** 中间正文至少留这么多，拖到头也不会把编辑区挤没 */
const EDITOR_MIN = 360;

function clamp(v: number, lo: number, hi: number) {
  return Math.max(lo, Math.min(hi, v));
}

const sideW = ref(clamp(app.settings.sideWidth ?? SIDE_DEF, SIDE_MIN, SIDE_MAX));
const insW = ref(clamp(app.settings.insWidth ?? INS_DEF, INS_MIN, INS_MAX));
const dragging = ref<"" | "side" | "ins">("");

let dragStartX = 0;
let dragStartW = 0;

function beginDrag(which: "side" | "ins", e: PointerEvent) {
  if (e.button !== 0) return;
  e.preventDefault();
  dragging.value = which;
  dragStartX = e.clientX;
  dragStartW = which === "side" ? sideW.value : insW.value;
  document.body.style.cursor = "col-resize";
  window.addEventListener("pointermove", onDragMove);
  window.addEventListener("pointerup", endDrag, { once: true });
}

function onDragMove(e: PointerEvent) {
  if (!dragging.value) return;
  const dx = e.clientX - dragStartX;
  const win = window.innerWidth;
  if (dragging.value === "side") {
    const hi = Math.max(SIDE_MIN, Math.min(SIDE_MAX, win - (app.settings.inspector ? insW.value : 24) - EDITOR_MIN));
    sideW.value = clamp(dragStartW + dx, SIDE_MIN, hi);
  } else {
    const hi = Math.max(INS_MIN, Math.min(INS_MAX, win - (app.settings.sidebar ? sideW.value : 24) - EDITOR_MIN));
    insW.value = clamp(dragStartW - dx, INS_MIN, hi);
  }
}

function commitWidths() {
  app.settings.sideWidth = sideW.value;
  app.settings.insWidth = insW.value;
  api.saveSettings(app.settings).catch(() => {});
}

function endDrag() {
  if (dragging.value) {
    dragging.value = "";
    document.body.style.cursor = "";
    window.removeEventListener("pointermove", onDragMove);
  }
  commitWidths();
}

function resetWidth(which: "side" | "ins") {
  if (which === "side") sideW.value = SIDE_DEF;
  else insW.value = INS_DEF;
  commitWidths();
}

const words = computed(() => {
  const md = activeTab.value?.content ?? "";
  const plain = md.replace(/```[\s\S]*?```/g, "").replace(/[#>*_`~\-\[\]()!]/g, " ");
  const cjk = (plain.match(/\p{Script=Han}/gu) ?? []).length;
  const w = plain.split(/\s+/).filter((x) => x && !/\p{Script=Han}/u.test(x)).length;
  return cjk + w;
});
const lines = computed(() => (activeTab.value?.content ?? "").split("\n").length);

/** 脑图文档：状态栏报主题数，别把 JSON 长度当字数吓人 */
const isMindTab = computed(() => isMindPath(activeTab.value?.path ?? ""));
const mindTopics = computed(() => {
  if (!isMindTab.value) return 0;
  return countMindNodes(parseMind(activeTab.value?.content ?? "", "").root);
});

const transferTitle = computed(() => {
  const j = transferJob.value;
  if (!j) return "";
  return j.kind === "save" ? "正在另存附件" : j.kind === "open" ? "正在打开附件" : "正在导入附件";
});
const transferPct = computed(() => {
  const j = transferJob.value;
  if (!j) return 0;
  return Math.min(100, Math.max(4, Math.round((j.done / j.total) * 100)));
});
const transferIcon = computed(() => {
  const j = transferJob.value;
  return j?.kind === "save" ? "export" : j?.kind === "open" ? "folder" : "inbox";
});

let lastTouch = 0;
function activity() {
  const t = Date.now();
  if (t - lastTouch < 1500) return;
  lastTouch = t;
  touchActivity();
}

function onKey(e: KeyboardEvent) {
  const ctrl = e.ctrlKey || e.metaKey;
  const k = e.key.toLowerCase();
  // 屏蔽引擎自带的系统快捷键：F5 / Ctrl+R 重载会丢编辑状态，F7 光标浏览、
  // Ctrl+P 打印、Ctrl+U 看源码、Ctrl+J 下载列表都不该出现在桌面程序里。
  // Ctrl+O 只挡不带 Shift 的（应用自己用 Ctrl+Shift+O 导入文档）。
  if (e.key === "F5" || e.key === "F7") {
    e.preventDefault();
    return;
  }
  if (ctrl && (k === "r" || k === "p" || k === "u" || k === "j")) {
    e.preventDefault();
    return;
  }
  if (ctrl && !e.shiftKey && k === "o") {
    e.preventDefault();
    // Ctrl+O 留给「打开桌面上的 .md」：另开临时窗口预览，不动当前文档
    if (!app.locked && app.view !== "lock" && app.view !== "welcome") void openLocalMarkdown();
    return;
  }
  // 锁屏 / 空闲自动锁定 / 首次引导：上面该挡的照挡，但应用自己的快捷键一律不响应。
  // 否则锁着的时候 Ctrl+K 能翻出全部文档标题、Ctrl+, 直接进设置，锁等于没锁。
  if (app.locked || app.view === "lock" || app.view === "welcome") return;
  // 帮助弹窗开着时只处理 Esc，别让 Ctrl+N 之类在弹窗背后生效
  if (helpOpen.value) {
    if (e.key === "Escape") {
      e.preventDefault();
      openHelp(false);
    }
    return;
  }
  // 帮助：F1 或 Ctrl+Shift+H（Ctrl+H 已经是查找替换，所以这里必须带 Shift）
  if (e.key === "F1" || (ctrl && e.shiftKey && k === "h")) {
    e.preventDefault();
    openHelp(true);
    return;
  }
  if (ctrl && k === "k") {
    e.preventDefault();
    palette.value = !palette.value;
    return;
  }
  // 锁定文档库：Ctrl+L。没设访问密码时不响应——那时锁了也没有解锁的门
  // （锁屏 / 引导页已经在上面被挡掉了，走到这里一定在库里面）
  if (ctrl && k === "l") {
    e.preventDefault();
    if (app.hasKey) lockNow();
    return;
  }
  // 文内查找 / 替换：Ctrl+F 查，Ctrl+H 带替换行（浏览器自带的那个由 Rust 侧屏蔽）
  // 阅读视图不给替换：Ctrl+H 也只会打开查找条，替换行在编辑/源码视图才出现
  if (ctrl && (k === "f" || k === "h")) {
    e.preventDefault();
    // 只有正文档区里才有「本篇」可查；设置页 / 附件库 / 锁屏都不弹
    if (app.view === "workspace") openFind(k === "h" && app.mode === "edit");
    return;
  }
  if (ctrl && k === "s") {
    e.preventDefault();
    saveActive(false).then((ok) => {
      if (ok) savedAt.value = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
    });
    return;
  }
  if (ctrl && k === "n") {
    e.preventDefault();
    newDoc();
    return;
  }
  if (ctrl && e.shiftKey && k === "c") {
    e.preventDefault();
    copyDocText();
    return;
  }
  if (ctrl && e.shiftKey && k === "o") {
    e.preventDefault();
    importDocs();
    return;
  }
  if (ctrl && e.shiftKey && k === "a") {
    e.preventDefault();
    app.view = "attachments";
    return;
  }
  if (ctrl && e.key === ",") {
    e.preventDefault();
    openSettings();
    return;
  }
  if (ctrl && k === "l") {
    e.preventDefault();
    lockNow();
    return;
  }
  if (e.key === "Escape" && (app.view === "settings" || app.view === "attachments")) {
    app.view = "workspace";
  }
}

onMounted(async () => {
  await boot();
  window.addEventListener("keydown", onKey);
  window.addEventListener("mousemove", activity);
  window.addEventListener("keydown", activity);
  // 后台线程算完附件引用会推过来，附件面板直接跟着更新
  if (api.isTauri) {
    listen<[string, number][]>("attachment-refs", (e) => applyAttachmentRefs(e.payload));
    // 导出进度：后端在后台线程逐步推过来
    listen<{ kind: string; stage: string; pct: number }>("export-progress", (e) => {
      if (!exportJob.value) return;
      exportJob.value = {
        kind: exportJob.value.kind,
        stage: e.payload.stage,
        pct: Math.max(exportJob.value.pct, e.payload.pct),
      };
    });
    // 附件导入 / 另存 / 打开：同样在后台线程跑，右下角只显示进度
    listen<{ kind: string; stage: string; done: number; total: number; name: string }>(
      "attachment-transfer",
      (e) => applyAttachmentTransfer(e.payload)
    );
    // 截图选了「插入文档」：插件把临时文件路径 emit 过来，这里接着走附件导入
    listen<{ path: string; name: string | null }>("shot:committed", onShotInsert);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("mousemove", activity);
  window.removeEventListener("keydown", activity);
  saveAll();
});
</script>

<template>
  <div class="shell">
    <div v-if="app.settings.bgImage" class="app-bg" aria-hidden="true"></div>
    <TitleBar @search="palette = true" @open-settings="openSettings" @help="openHelp(true)" />

    <div class="body">
      <div
        v-if="app.view === 'workspace' && !app.locked"
        class="workspace"
        :class="{ 'no-side': !app.settings.sidebar, 'no-ins': !app.settings.inspector, dragging: !!dragging }"
        :style="{ '--side-w': sideW + 'px', '--ins-w': insW + 'px' }"
      >
        <template v-if="app.settings.sidebar">
          <SideBar />
        </template>
        <button v-else class="rail left" title="展开导航树" @click="togglePanel('sidebar')">
          <Icon name="chev" size="sm" />
        </button>

        <!-- 拖这条分界线改左栏宽度，双击复位 -->
        <div
          v-if="app.settings.sidebar"
          class="grab left"
          title="拖动改变左栏宽度，双击恢复默认"
          @pointerdown="beginDrag('side', $event)"
          @dblclick="resetWidth('side')"
        ></div>

        <EditorPane />

        <template v-if="app.settings.inspector">
          <Inspector />
        </template>
        <button v-else class="rail right" title="展开大纲面板" @click="togglePanel('inspector')">
          <Icon name="chev" size="sm" />
        </button>

        <div
          v-if="app.settings.inspector"
          class="grab right"
          title="拖动改变右侧栏宽度，双击恢复默认"
          @pointerdown="beginDrag('ins', $event)"
          @dblclick="resetWidth('ins')"
        ></div>
      </div>
      <LockView v-else-if="app.locked || app.view === 'lock'" />
      <WelcomeView v-else-if="app.view === 'welcome'" />
      <AttachmentsView v-else-if="app.view === 'attachments'" />
      <SettingsView v-else />
    </div>

    <div class="statusbar">
      <template v-if="app.view === 'workspace' && activeTab">
        <span>{{ isMindTab ? "脑图" : "Markdown" }}</span>
        <span>UTF-8</span>
        <span v-if="isMindTab">{{ mindTopics.toLocaleString() }} 个主题</span>
        <span v-else>{{ words.toLocaleString() }} 字</span>
        <span v-if="!isMindTab">{{ lines }} 行</span>
        <span class="spacer"></span>
        <span class="ok-dot">{{ activeTab.dirty ? "有未保存改动" : "自动保存" }}</span>
        <span>{{ savedAt }}</span>
      </template>
      <template v-else>
        <span>{{
          app.view === "attachments" ? "附件库" : app.view === "settings" ? "设置" : app.view === "lock" ? "已锁定" : "文档库"
        }}</span>
        <span class="spacer"></span>
        <span class="ok-dot">本地 · 未联网</span>
      </template>
    </div>

    <!-- 锁着的时候面板也不许留：自动锁定可能在面板开着时触发 -->
    <CommandPalette :open="palette && !app.locked" @close="palette = false" />
    <ContextMenu />
    <ConfirmDialog />
    <HelpDialog :open="helpOpen" @close="openHelp(false)" />

    <div v-if="app.toast" class="toast fade-up">{{ app.toast }}</div>

    <!-- 导出进度：不挡操作，导出在后台线程跑，窗口不会假死 -->
    <div
      v-if="exportJob"
      class="export-hud"
      :class="{ printing: exportJob.kind === 'pdf' && exportJob.pct >= 76 && exportJob.pct < 100 }"
    >
      <div class="hd-row">
        <Icon name="export" size="sm" />
        <b>正在导出 {{ exportJob.kind === "pdf" ? "PDF" : "HTML" }}</b>
        <span class="pct">{{ exportJob.pct }}%</span>
      </div>
      <div class="stage">{{ exportJob.stage }}</div>
      <div class="bar"><i :style="{ width: String(Math.max(4, exportJob.pct)) + '%' }"></i></div>
      <div v-if="exportJob.kind === 'pdf' && exportJob.pct >= 76 && exportJob.pct < 100" class="hint">
        打印交给本机 Edge，这一段会慢一些
      </div>
      <div class="hint">导出期间可以继续写，不会打断你</div>
    </div>

    <!-- 附件后台任务：导入 / 另存 / 打开都不堵界面，右下角显示进度 -->
    <div v-if="transferJob && !exportJob" class="export-hud transfer-hud">
      <div class="hd-row">
        <Icon :name="transferIcon" size="sm" />
        <b>{{ transferTitle }}</b>
        <span class="pct">{{ transferPct }}%</span>
      </div>
      <div class="stage">{{ transferJob.stage }}<template v-if="transferJob.name"> · {{ transferJob.name }}</template></div>
      <div class="bar"><i :style="{ width: String(transferPct) + '%' }"></i></div>
      <div class="hint">后台处理，界面可以继续用</div>
    </div>
  </div>
</template>

