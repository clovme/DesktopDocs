<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import Icon from "./Icon.vue";
import MilkdownEditor from "./MilkdownEditor.vue";
import {
  app,
  activeTab,
  closeAllTabs,
  closeOtherTabs,
  closeTab,
  copyDocText,
  importDocs,
  markDirty,
  refreshAttachments,
  selectTab as syncTab,
  titleOf,
  toast,
} from "../lib/store";
import * as el from "../lib/editor";
import { toEditorMd } from "../lib/images";
import {
  toggleStrongCommand,
  toggleEmphasisCommand,
  toggleInlineCodeCommand,
  wrapInHeadingCommand,
  wrapInBulletListCommand,
  wrapInOrderedListCommand,
  wrapInBlockquoteCommand,
  insertHrCommand,
  createCodeBlockCommand,
} from "@milkdown/kit/preset/commonmark";
import { toggleStrikethroughCommand, insertTableCommand } from "@milkdown/kit/preset/gfm";
import * as api from "../lib/api";

const mode = computed(() => app.mode);

const crumbs = computed(() => {
  const t = activeTab.value;
  if (!t) return [];
  return t.path.split("/");
});

function cmd(key: any, payload?: any) {
  const ok = el.run(key, payload);
  if (!ok) toast("命令未生效：编辑器未就绪");
}

/* ---------- 工具栏动作 ---------- */

function ensureEdit() {
  if (mode.value !== "edit") {
    toast("先切到编辑模式");
    return false;
  }
  return true;
}

async function insertImageFromDisk() {
  if (!ensureEdit()) return;
  const picked = await api.pickImage("插入图片");
  if (!picked) return;
  try {
    const added = await api.importAttachments([picked]);
    await refreshAttachments();
    const a = added[0];
    if (!a || !a.id) throw new Error("没有导入成功");
    if (el.insertImage(api.attachmentUrl(a.id), a.name)) toast(`已插入图片：${a.name}`);
    else toast("插入失败：编辑器未就绪");
  } catch (e: any) {
    toast(`插入图片失败：${e?.message ?? e}`);
  }
}

/* 插入表格：先弹 10×10 网格，滑过选中 N×M 再插入 */
const tablePop = reactive({ open: false, rows: 3, cols: 3 });

function toggleTablePop() {
  if (!ensureEdit()) return;
  if (tablePop.open) {
    tablePop.open = false;
    return;
  }
  tablePop.open = true;
  tablePop.rows = 3;
  tablePop.cols = 3;
  linkPop.open = false;
}

function closeTablePop() {
  tablePop.open = false;
}

function pickTable(rows: number, cols: number) {
  tablePop.open = false;
  cmd(insertTableCommand, { row: rows, col: cols });
}

function onTableOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".tbl-pop") || t?.closest("[data-table-btn]")) return;
  tablePop.open = false;
}

watch(
  () => tablePop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onTableOutside, true);
    else document.removeEventListener("pointerdown", onTableOutside, true);
  }
);

function taskList() {
  if (!ensureEdit()) return;
  if (!el.setTaskList(false)) toast("把光标放到正文段落里再点任务清单");
}

const linkPop = reactive({ open: false, href: "", label: "" });
const linkInput = ref<HTMLInputElement | null>(null);

function openLinkPop() {
  if (!ensureEdit()) return;
  tablePop.open = false;
  linkPop.open = true;
  linkPop.href = "https://";
  linkPop.label = el.selectionInfo().text;
  nextTick(() => linkInput.value?.focus());
}

function closeLinkPop() {
  linkPop.open = false;
}

function applyLink() {
  const href = linkPop.href.trim();
  if (!href || href === "https://") {
    closeLinkPop();
    return;
  }
  if (el.insertLink(href, linkPop.label.trim())) closeLinkPop();
  else toast("插入链接失败");
}

/* 工具栏分组折叠：标题 / 列表 / 插入 各收成一个按钮，点开才展开 */
type MenuKey = "head" | "list" | "insert";
const menuPop = reactive<{ open: "" | MenuKey }>({ open: "" });

const menus: Record<
  MenuKey,
  { title: string; items: { label: string; hint?: string; act: () => void }[] }
> = {
  head: {
    title: "标题",
    items: [
      { label: "一级标题", hint: "H1", act: () => cmd(wrapInHeadingCommand, 1) },
      { label: "二级标题", hint: "H2", act: () => cmd(wrapInHeadingCommand, 2) },
      { label: "三级标题", hint: "H3", act: () => cmd(wrapInHeadingCommand, 3) },
      { label: "正文（去掉标题）", hint: "¶", act: () => cmd(wrapInHeadingCommand, 0) },
    ],
  },
  list: {
    title: "列表",
    items: [
      { label: "无序列表", hint: "•", act: () => cmd(wrapInBulletListCommand) },
      { label: "有序列表", hint: "1.", act: () => cmd(wrapInOrderedListCommand) },
      { label: "任务清单（勾选框）", hint: "☑", act: () => taskList() },
    ],
  },
  insert: {
    title: "插入",
    items: [
      { label: "图片（存进附件库）", hint: "图", act: () => insertImageFromDisk() },
      { label: "表格（网格选行列）", hint: "表", act: () => toggleTablePop() },
      { label: "链接", hint: "链", act: () => openLinkPop() },
      { label: "分隔线", hint: "—", act: () => cmd(insertHrCommand) },
    ],
  },
};

function toggleMenu(k: MenuKey, ev: MouseEvent) {
  if (!ensureEdit()) return;
  tablePop.open = false;
  linkPop.open = false;
  if (menuPop.open === k) {
    menuPop.open = "";
    return;
  }
  // 贴着触发按钮的左下角弹出；右边留 190px 余量，别顶出窗口
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  menuPos.x = Math.min(r.left, window.innerWidth - 190);
  menuPos.y = r.bottom + 4;
  menuPop.open = k;
}

function runMenu(act: () => void) {
  menuPop.open = "";
  act();
}

const menuPos = reactive({ x: 0, y: 0 });
const activeMenu = computed(() => (menuPop.open ? menus[menuPop.open] : null));

function onMenuOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".fmt-group") || t?.closest(".tb-menu")) return;
  menuPop.open = "";
}

/** 全局 Esc：任一面板开着就关掉（面板本身可能没有焦点） */
function onEscKey(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  if (tablePop.open) {
    tablePop.open = false;
  } else if (linkPop.open) {
    linkPop.open = false;
  } else if (menuPop.open) {
    menuPop.open = "";
  } else {
    return;
  }
  e.stopPropagation();
}

watch(
  () => menuPop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onMenuOutside, true);
    else document.removeEventListener("pointerdown", onMenuOutside, true);
  }
);

function setMode(m: "edit" | "read") {  app.mode = m;
  el.applyEditable(m);
}

function selectTab(path: string) {
  syncTab(path);
  app.mode = "read";
  el.applyEditable("read");
}

/* ---------- 标签右键菜单 ---------- */

const tabCtx = reactive({ open: false, path: "", x: 0, y: 0 });
const stripEl = ref<HTMLElement | null>(null);

function openTabMenu(ev: MouseEvent, path = "") {
  tabCtx.path = path;
  tabCtx.x = Math.min(ev.clientX, window.innerWidth - 180);
  tabCtx.y = Math.min(ev.clientY, window.innerHeight - 140);
  tabCtx.open = true;
}

function closeTabMenu() {
  tabCtx.open = false;
}

async function doClose() {
  const p = tabCtx.path;
  closeTabMenu();
  if (p) await closeTab(p);
}

async function doCloseOthers() {
  const p = tabCtx.path;
  closeTabMenu();
  if (p) await closeOtherTabs(p);
}

async function doCloseAll() {
  closeTabMenu();
  await closeAllTabs();
}

/** 滚轮在标签栏上横着滚，标签一多也能翻到 */
function onWheel(ev: WheelEvent) {
  const el = stripEl.value;
  if (!el || el.scrollWidth <= el.clientWidth) return;
  ev.preventDefault();
  el.scrollLeft += ev.deltaY + ev.deltaX;
}

/** 切标签时把它滚进可视区，不用手动找 */
function revealActive() {
  const el = stripEl.value;
  if (!el) return;
  const on = el.querySelector(".tab.on") as HTMLElement | null;
  on?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

watch(
  () => app.active,
  () => revealActive()
);

/* ---------- 切换文档时把正文滚回顶部 ---------- */

const scrollEl = ref<HTMLElement | null>(null);

watch(
  () => app.active,
  async () => {
    await nextTick();
    const box = scrollEl.value;
    if (!box) return;
    box.scrollTop = 0;
    // 新文档的正文是异步塞进 Milkdown 的，等它渲染完再保一次，
    // 免得旧文档的滚动位置把短文档顶到一半
    requestAnimationFrame(() => {
      if (scrollEl.value && scrollEl.value.scrollTop !== 0) scrollEl.value.scrollTop = 0;
    });
  }
);

function onDocKey(ev: KeyboardEvent) {
  if (ev.key === "Escape" && tabCtx.open) tabCtx.open = false;
}

function onDocDown(ev: Event) {
  if (!tabCtx.open) return;
  const t = ev.target as HTMLElement | null;
  if (t?.closest(".tab-ctx")) return;
  tabCtx.open = false;
}

onMounted(() => {
  window.addEventListener("pointerdown", onDocDown, true);
  window.addEventListener("keydown", onDocKey, true);
  window.addEventListener("keydown", onEscKey, true);
});
onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", onDocDown, true);
  window.removeEventListener("keydown", onDocKey, true);
  window.removeEventListener("keydown", onEscKey, true);
});
</script>

<template>
  <div class="center">
    <div ref="stripEl" class="tabs" @wheel="onWheel" @contextmenu.prevent="openTabMenu($event)">
      <button
        v-for="t in app.tabs"
        :key="t.path"
        class="tab"
        :class="{ on: t.path === app.active }"
        @click="selectTab(t.path)"
        @contextmenu.prevent.stop="openTabMenu($event, t.path)"
      >
        <span v-if="t.dirty" class="dirty"></span>
        <span class="nm">{{ t.title }}</span>
        <span class="x" @click.stop="closeTab(t.path)">
          <Icon name="close" size="sm" />
        </span>
      </button>
    </div>

    <div
      v-if="tabCtx.open"
      class="dropdown tab-ctx"
      :style="{ left: tabCtx.x + 'px', top: tabCtx.y + 'px', position: 'fixed' }"
      @contextmenu.prevent
    >
      <div class="lbl">{{ tabCtx.path ? titleOf(tabCtx.path) : "标签页" }}</div>
      <button class="it" :disabled="!tabCtx.path" @click="doClose">
        <Icon name="close" size="sm" />关闭
      </button>
      <button class="it" :disabled="!tabCtx.path || app.tabs.length < 2" @click="doCloseOthers">
        <Icon name="list" size="sm" />关闭其他
      </button>
      <div class="hr"></div>
      <button class="it danger" :disabled="!app.tabs.length" @click="doCloseAll">
        <Icon name="trash" size="sm" />全部关闭
      </button>
    </div>

    <div class="crumb-bar">
      <template v-if="activeTab">
        <div class="crumb">
          <template v-for="(c, i) in crumbs" :key="i">
            <span v-if="i" class="sep">/</span>
            <b v-if="i === crumbs.length - 1">{{ c.replace(/\.md$/i, "") }}</b>
            <span v-else>{{ c }}</span>
          </template>
        </div>
        <div class="spacer"></div>

        <button class="chip-btn" title="导入 Markdown 文件（Ctrl+Shift+O）" @click="importDocs()">
          <Icon name="inbox" size="sm" />导入
        </button>
        <button class="chip-btn" title="复制全文到剪贴板（Ctrl+Shift+C）" @click="copyDocText()">
          <Icon name="copy" size="sm" />复制
        </button>
        <span class="bar-sep"></span>

        <div class="seg">
          <button :class="{ on: mode === 'edit' }" @click="setMode('edit')">
            <Icon name="pen" size="sm" />编辑
          </button>
          <button :class="{ on: mode === 'read' }" @click="setMode('read')">
            <Icon name="eye" size="sm" />阅读
          </button>
        </div>

        <span class="bar-sep"></span>
        <button class="icon-btn" title="附件库" @click="app.view = 'attachments'">
          <Icon name="clip" size="sm" />
        </button>
      </template>
      <template v-else>
        <span class="crumb">未打开文档</span>
      </template>
    </div>

    <div v-if="activeTab && mode === 'edit'" class="fmt-wrap">
      <div class="fmt-bar">
      <!-- ① 文字：常显 -->
      <div class="fmt-group">
        <button class="icon-btn" title="加粗 (Ctrl+B)" @click="cmd(toggleStrongCommand)">
          <b style="font-size: 12px">B</b>
        </button>
        <button class="icon-btn" title="斜体 (Ctrl+I)" @click="cmd(toggleEmphasisCommand)">
          <span style="font-style: italic; font-size: 12px">I</span>
        </button>
        <button class="icon-btn" title="删除线" @click="cmd(toggleStrikethroughCommand)">
          <span style="text-decoration: line-through; font-size: 12px">S</span>
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ② 标题：折叠成一个 H 按钮 -->
      <div class="fmt-group" :class="{ open: menuPop.open === 'head' }">
        <button class="icon-btn fmt-fold" title="标题（点开选级别）" @click="toggleMenu('head', $event)">
          <span class="fold-txt-strong">H</span>
          <Icon name="chev" size="sm" class="caret" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ③ 代码与引用：常显 -->
      <div class="fmt-group">
        <button class="icon-btn" title="行内代码" @click="cmd(toggleInlineCodeCommand)">
          <span style="font-family: var(--mono); font-size: 11px">&lt;/&gt;</span>
        </button>
        <button class="icon-btn" title="代码块" @click="cmd(createCodeBlockCommand)">
          <span style="font-family: var(--mono); font-size: 11px">{ }</span>
        </button>
        <button class="icon-btn" title="引用块" @click="cmd(wrapInBlockquoteCommand)">
          <Icon name="quote" size="sm" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ④ 列表：折叠 -->
      <div class="fmt-group" :class="{ open: menuPop.open === 'list' }">
        <button class="icon-btn fmt-fold" title="列表（点开选类型）" @click="toggleMenu('list', $event)">
          <Icon name="list" size="sm" />
          <Icon name="chev" size="sm" class="caret" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ⑤ 插入：折叠 -->
      <div class="fmt-group" :class="{ open: menuPop.open === 'insert' }">
        <button
          class="icon-btn fmt-fold wide"
          data-table-btn
          title="插入（图片 / 表格 / 链接 / 分隔线）"
          @click="toggleMenu('insert', $event)"
        >
          <Icon name="plus" size="sm" />
          <span class="fold-txt">插入</span>
          <Icon name="chev" size="sm" class="caret" />
        </button>
      </div>
      </div>

      <!-- 分组折叠菜单：贴着触发的按钮下方，用 fixed 定位避免被横向滚动条裁掉 -->
      <div
        v-if="activeMenu"
        class="tb-menu"
        :style="{ left: menuPos.x + 'px', top: menuPos.y + 'px' }"
        @keydown.esc.prevent="menuPop.open = ''"
      >
        <div class="tb-menu-t">{{ activeMenu.title }}</div>
        <button
          v-for="it in activeMenu.items"
          :key="it.label"
          class="tb-item"
          @click="runMenu(it.act)"
        >
          <span class="tb-item-name">{{ it.label }}</span>
          <span class="tb-hint">{{ it.hint }}</span>
        </button>
      </div>

      <div v-if="linkPop.open" class="link-pop">
        <div class="hint">插入链接</div>
        <input
          ref="linkInput"
          v-model="linkPop.href"
          class="ipt"
          placeholder="https://example.com"
          spellcheck="false"
          @keydown.enter.prevent="applyLink()"
          @keydown.esc.prevent="closeLinkPop()"
        />
        <input
          v-model="linkPop.label"
          class="ipt"
          placeholder="显示文字（有选区时可留空）"
          spellcheck="false"
          @keydown.enter.prevent="applyLink()"
          @keydown.esc.prevent="closeLinkPop()"
        />
        <div class="row">
          <button class="btn sm" @click="closeLinkPop()">取消</button>
          <button class="btn sm primary" @click="applyLink()">插入</button>
        </div>
      </div>

      <div v-if="tablePop.open" class="tbl-pop" @keydown.esc.prevent="closeTablePop()">
        <div class="tbl-head">
          <span class="hint">插入表格</span>
          <span class="tbl-size">{{ tablePop.cols }} × {{ tablePop.rows }}</span>
        </div>
        <div class="tbl-grid" @mouseleave="tablePop.rows = 3; tablePop.cols = 3">
          <button
            v-for="i in 100"
            :key="i"
            type="button"
            class="tbl-cell"
            :class="{ on: Math.ceil(i / 10) <= tablePop.rows && ((i - 1) % 10) + 1 <= tablePop.cols }"
            :title="`${((i - 1) % 10) + 1} × ${Math.ceil(i / 10)}`"
            @mouseenter="tablePop.rows = Math.ceil(i / 10); tablePop.cols = ((i - 1) % 10) + 1"
            @click="pickTable(Math.ceil(i / 10), ((i - 1) % 10) + 1)"
          ></button>
        </div>
        <div class="tbl-foot">滑过格子选行列，最多 10 × 10；点一下即插入</div>
      </div>
    </div>

    <div ref="scrollEl" class="editor-scroll">
      <div v-if="activeTab" class="paper">
        <MilkdownEditor
          :markdown="toEditorMd(activeTab.content)"
          :doc-path="activeTab.path"
          @change="(md) => markDirty(activeTab!.path, md)"
        />
      </div>
      <div v-else class="empty-state">
        <Icon name="file" />
        <p>
          从左侧目录里选一篇文档开始。<br />
          按 <span class="kbd">Ctrl</span> <span class="kbd">N</span> 新建，或在工具栏里导入已有的 Markdown。
        </p>
        <button class="btn" @click="importDocs()">导入 Markdown 文件</button>
      </div>
    </div>
  </div>
</template>
