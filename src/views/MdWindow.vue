<script setup lang="ts">
/**
 * 桌面上的 Markdown：独立的临时编辑窗口。
 *
 * 不是主窗口里的另一个标签——后端另开一个无边框窗口（label = md-*），
 * 这里改的是磁盘上那份 .md，保存直接写回原文件，不进库、不动主窗口的文档。
 * 所以它自己带一套格式工具条、自己的保存链路和状态。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import Icon from "../components/Icon.vue";
import MilkdownEditor from "../components/MilkdownEditor.vue";
import * as api from "../lib/api";
import type { MdDoc } from "../lib/api/mdwin";
import * as el from "../lib/editor";
import { loadFonts } from "../lib/fonts";
import { toEditorMd, toStoreMd } from "../lib/images";
import { applyLook, applyTheme } from "../lib/look";
import { app } from "../lib/store";
import type { Settings } from "../lib/types";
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
import { editorViewCtx, serializerCtx } from "@milkdown/kit/core";

const doc = ref<MdDoc | null>(null);
const err = ref("");
const loading = ref(true);
const settings = ref<Settings | null>(null);
const theme = ref<"light" | "dark">("light");
const maxed = ref(false);
const note = ref("");

/* 正文：text 是编辑器里的样子，saved 是上次落盘的样子，两者不等就是「未保存」 */
const text = ref("");
const saved = ref("");
const saving = ref(false);
const savedAt = ref(0);
/** 上一次保存失败：关窗口时据此把窗口留住，别带着没存的改动退出 */
const failed = ref(false);
/** 换值就重建编辑器：外部文件被改过之后「重读」要用 */
const seed = ref(0);
const ready = ref(false);

let autoTimer = 0;
let stopResize: (() => void) | null = null;
let stopClose: (() => void) | null = null;
let imgObserver: MutationObserver | null = null;
let imgTimer = 0;

/** 只读：文件不在了，或者大到只读了前一段（写回去会把原文截断） */
const readonly = computed(() => !doc.value || doc.value.missing || doc.value.truncated);
const dirty = computed(() => !readonly.value && text.value !== saved.value);

const title = computed(() => doc.value?.name || "Markdown");

const chip = computed(() => {
  if (!doc.value) return "";
  if (doc.value.missing) return "文件不在了";
  if (doc.value.truncated) return "只读 · 文件过大";
  if (saving.value) return "保存中…";
  return dirty.value ? "未保存" : "已保存";
});
const chipKind = computed(() => {
  if (readonly.value) return "warn";
  return dirty.value || saving.value ? "dirty" : "ok";
});

const sizeText = computed(() => {
  const n = doc.value?.bytes ?? 0;
  if (!n) return "";
  return n < 1024
    ? `${n} B`
    : n < 1048576
      ? `${(n / 1024).toFixed(1)} KB`
      : `${(n / 1048576).toFixed(1)} MB`;
});

const timeText = computed(() => {
  const t = savedAt.value || doc.value?.modified || 0;
  if (!t) return "";
  const d = new Date(t);
  const p = (v: number) => String(v).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
});

/** 字数：中文按字算，西文按词算，跟一般 md 编辑器口径差不多 */
const countText = computed(() => {
  const s = text.value;
  if (!s) return "0 字";
  const cjk = (s.match(/[\u3400-\u9fff\uf900-\ufaff]/g) || []).length;
  const words = (s.replace(/[\u3400-\u9fff\uf900-\ufaff]/g, " ").match(/[A-Za-z0-9_'’-]+/g) || []).length;
  const lines = s.split("\n").length;
  return `${cjk + words} 字 · ${lines} 行`;
});

/** 一句短提示，2.6 秒自己消失（这个窗口没有主界面那套 toast） */
function say(t: string) {
  note.value = t;
  const mine = t;
  setTimeout(() => {
    if (note.value === mine) note.value = "";
  }, 2600);
}

function msg(e: unknown) {
  return String(e instanceof Error ? e.message : e);
}

/* ---------------------------- 路径 / 相对图片 ---------------------------- */

/** 拼绝对路径并消掉 . / ..（md 里的相对图片、相对链接都按文件所在目录算） */
function joinPath(dir: string, rel: string) {
  const sep = dir.includes("\\") ? "\\" : "/";
  const parts = `${dir}${sep}${rel.replace(/^\.\//, "")}`.split(/[\\/]+/);
  const out: string[] = [];
  for (const p of parts) {
    if (!p || p === ".") continue;
    if (p === "..") {
      out.pop();
      continue;
    }
    out.push(p);
  }
  if (out.length && /^[A-Za-z]:$/.test(out[0])) return `${out[0]}\\${out.slice(1).join("\\")}`;
  return out.join(sep);
}

function safeDecode(s: string) {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/**
 * 正文里的相对图片在编辑器里显示不出来（webview 从虚拟域名起家），
 * 换成 asset 协议地址。只改 DOM 的 src，文档节点里还是原来的相对路径，
 * 所以序列化回 markdown 不受影响。
 */
function fixImages(root: HTMLElement | null = document.querySelector(".paper .ProseMirror")) {
  const d = doc.value;
  if (!root || !d) return;
  root.querySelectorAll("img").forEach((img) => {
    const src = img.getAttribute("src") || "";
    if (!src || /^[a-z]+:/i.test(src) || src.startsWith("//")) return;
    img.src = api.fileUrl(joinPath(d.dir, safeDecode(src)));
  });
}

/** 编辑器是异步挂载的，DOM 出现之后再盯住新增的图片节点 */
function bindImages() {
  clearTimeout(imgTimer);
  const tryBind = (left: number) => {
    const root = document.querySelector(".paper .ProseMirror") as HTMLElement | null;
    if (!root) {
      if (left > 0) imgTimer = window.setTimeout(() => tryBind(left - 1), 150);
      return;
    }
    fixImages(root);
    imgObserver?.disconnect();
    imgObserver = new MutationObserver(() => fixImages(root));
    imgObserver.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ["src"] });
  };
  tryBind(20);
}

/* ------------------------------- 读 / 存 ------------------------------- */

async function load() {
  loading.value = true;
  err.value = "";
  try {
    const d = await api.readMdWindow();
    doc.value = d;
    document.title = d.name || "Markdown";
    const t = toEditorMd(d.text);
    text.value = t;
    saved.value = t;
    savedAt.value = d.modified;
    // 只有能安全写回去的才让编辑（截断的文件写回去会毁掉原文）
    app.mode = d.missing || d.truncated ? "read" : "edit";
    loading.value = false;
    await nextTick();
    bindImages();
  } catch (e) {
    doc.value = null;
    loading.value = false;
    err.value = msg(e);
  }
}

/**
 * 落盘前擦一遍序列化的毛刺：
 * - 只有一个换行的空段落会被写成一行 `<br />`（Milkdown 的序列化习惯），
 *   在 markdown 里本来就只是一个空行，去掉；代码块里的内容不动
 * - 连续空行压成一段（markdown 渲染上没有区别），免得每次保存越攒越多
 */
function cleanForDisk(src: string) {
  const lines = src.replace(/\r\n/g, "\n").split("\n");
  const out: string[] = [];
  let fence = false;
  for (const line of lines) {
    if (/^\s*(```|~~~)/.test(line)) fence = !fence;
    if (!fence && /^<br\s*\/?>$/i.test(line.trim())) continue;
    out.push(line);
  }
  return out.join("\n").replace(/\n{3,}/g, "\n\n").replace(/\s+$/, "") + "\n";
}

/**
 * 现取编辑器里的 markdown。
 * 不能用 text：Milkdown 的 markdownUpdated 有 200ms 防抖，
 * 刚敲完就按 Ctrl+S 会读到上一版，白敲最后那几下。
 */
function currentMd(): string {
  const ed = el.editorRef.value;
  if (!ed) return text.value;
  try {
    const ctx = ed.ctx;
    const view = ctx.get(editorViewCtx);
    const serialize = ctx.get(serializerCtx);
    return serialize(view.state.doc);
  } catch {
    return text.value;
  }
}

/** 写回原文件。quiet = 自动保存，成功不弹提示 */
async function save(quiet = false) {
  if (readonly.value || saving.value) return;
  const sent = currentMd();
  if (sent === saved.value) {
    if (!quiet) say("没有需要保存的改动");
    return;
  }
  text.value = sent;
  saving.value = true;
  try {
    const r = await api.saveMdWindow(toStoreMd(cleanForDisk(sent)));
    saved.value = sent;
    savedAt.value = r.modified;
    if (doc.value) {
      doc.value.bytes = r.bytes;
      doc.value.modified = r.modified;
    }
    failed.value = false;
    if (!quiet) say("已保存");
  } catch (e) {
    failed.value = true;
    say("保存失败：" + msg(e));
  } finally {
    saving.value = false;
  }
}

function scheduleAuto() {
  clearTimeout(autoTimer);
  if (readonly.value) return;
  const secs = settings.value?.autosaveSeconds ?? 2;
  autoTimer = window.setTimeout(() => void save(true), Math.max(700, secs * 1000));
}

/** 编辑器每次改动都会走这儿 */
function onChange(md: string) {
  text.value = md;
  scheduleAuto();
}

function onReady() {
  ready.value = true;
  bindImages();
}

/* ------------------------------ 工具条 ------------------------------ */

const bs = ref<el.BlockState>({ heading: 0, list: null, quote: false, marks: {} });
let barRaf = 0;

function syncBar() {
  if (readonly.value || !ready.value) return;
  bs.value = el.blockState();
}

function queueBar() {
  if (barRaf) cancelAnimationFrame(barRaf);
  barRaf = requestAnimationFrame(syncBar);
}

function cmd(key: any, payload?: any) {
  if (!el.run(key, payload)) {
    say("命令没生效：编辑器还没就绪");
    return;
  }
  queueBar();
}

function taskList() {
  if (!el.setTaskList(false)) say("把光标放到正文段落里再点任务清单");
  queueBar();
}

/* 插入链接：贴按钮弹出的小面板 */
const linkPop = reactive({ open: false, href: "", label: "" });
const linkPos = reactive({ x: 0, y: 0 });
const linkInput = ref<HTMLInputElement | null>(null);

function openLinkPop(ev: MouseEvent) {
  linkPop.open = true;
  linkPop.href = "https://";
  linkPop.label = el.selectionInfo().text;
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  linkPos.x = Math.min(r.left, window.innerWidth - 330);
  linkPos.y = r.bottom + 4;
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
  if (el.insertLink(href, linkPop.label.trim())) {
    closeLinkPop();
    scheduleAuto();
  } else {
    say("插入链接失败");
  }
}

function onLinkOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".link-pop") || t?.closest("[data-link-btn]")) return;
  linkPop.open = false;
}

watch(
  () => linkPop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onLinkOutside, true);
    else document.removeEventListener("pointerdown", onLinkOutside, true);
  }
);

/* 插入图片：从本机选，存到 md 旁边的 <文件名>.assets/ 再写相对路径 */
async function insertImages() {
  const paths = await api.pickImages().catch(() => [] as string[]);
  if (!paths.length) return;
  try {
    const rels = await api.importMdImages(paths);
    let n = 0;
    for (const rel of rels) if (el.insertImage(rel, "")) n++;
    if (n) {
      say(`已插入 ${n} 张图片（存在 ${doc.value?.name.replace(/\.md$/i, "")}.assets 里）`);
      scheduleAuto();
    }
  } catch (e) {
    say("插入图片失败：" + msg(e));
  }
}

/**
 * 粘贴图片：拦在 Milkdown 自己的粘贴处理之前（它会把图存进加密附件库，
 * 那是主窗口的库，外部文件不该往里塞），改存到文件旁边。
 */
async function onPaste(ev: ClipboardEvent) {
  if (readonly.value || !ready.value) return;
  const items = Array.from(ev.clipboardData?.items ?? []).filter(
    (i) => i.kind === "file" && i.type.startsWith("image/")
  );
  if (!items.length) return;
  ev.preventDefault();
  ev.stopPropagation();

  let n = 0;
  for (let i = 0; i < items.length; i++) {
    const f = items[i].getAsFile();
    if (!f) continue;
    try {
      const bytes = Array.from(new Uint8Array(await f.arrayBuffer()));
      const rel = await api.saveMdImage(pasteName(f.type || "image/png", i), bytes);
      if (el.insertImage(rel, "")) n++;
    } catch (e) {
      say("图片存不下：" + msg(e));
    }
  }
  if (n) {
    say(`已插入 ${n} 张图片（存在旁边 .assets 目录）`);
    scheduleAuto();
  }
}

function pasteName(mime: string, i: number) {
  const map: Record<string, string> = {
    "image/jpeg": "jpg",
    "image/gif": "gif",
    "image/webp": "webp",
    "image/bmp": "bmp",
    "image/svg+xml": "svg",
    "image/avif": "avif",
  };
  const d = new Date();
  const p = (v: number) => String(v).padStart(2, "0");
  const ts = `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  return `image-${ts}${i ? `-${i + 1}` : ""}.${map[mime] || "png"}`;
}

/**
 * 正文里的链接：编辑态下点一下就跳走会把整个窗口导航成网页 / 404，
 * 所以一律拦住，改成 Ctrl + 点击才跟随（md 再开一个窗口，别的交给系统）。
 */
function onLinkClick(e: MouseEvent) {
  const a = (e.target as HTMLElement | null)?.closest("a[href]") as HTMLAnchorElement | null;
  if (!a) return;
  const href = a.getAttribute("href") || "";
  if (!href || href.startsWith("#")) return;
  e.preventDefault();
  e.stopPropagation();
  const withKey = e.ctrlKey || e.metaKey;
  if (/^(https?:|mailto:)/i.test(href)) {
    if (withKey) void api.openUrl(href);
    else say("按住 Ctrl 点击打开链接");
    return;
  }
  const d = doc.value;
  if (!d) return;
  const clean = safeDecode(href.split("#")[0]);
  if (!clean) return;
  const abs = joinPath(d.dir, clean);
  if (!withKey) {
    say("按住 Ctrl 点击打开所链接的文件");
    return;
  }
  if (/\.(md|markdown|mdown|mkdn|mdwn)$/i.test(clean)) {
    // 正文里指向别的 md：再开一个窗口，不占当前这个
    void api.openMdWindow(abs).catch((err) => say("打不开 " + clean + "：" + msg(err)));
  } else {
    void api.revealMdFile(abs).catch(() => say("找不到 " + clean));
  }
}

/* ------------------------------- 窗口 ------------------------------- */

async function toggleTheme() {
  theme.value = theme.value === "dark" ? "light" : "dark";
  applyTheme(theme.value);
  const s = settings.value;
  if (!s) return;
  s.theme = theme.value;
  await api.saveSettings(s).catch(() => {});
}

async function reveal() {
  const p = doc.value?.path;
  if (!p) return;
  await api.revealMdFile(p).catch((e) => say("定位失败：" + msg(e)));
}

async function openAnother() {
  if (dirty.value) await save(true);
  const picked = await api.pickMarkdown().catch(() => null);
  if (!picked) return;
  await api.openMdWindow(picked).catch((e) => say("打不开这个文件：" + msg(e)));
}

/** 重新读盘（外面把这个文件改过时用）；有没保存的改动就先存一次 */
async function reload() {
  if (!readonly.value) {
    await save(true);
    if (failed.value) {
      say("还没保存成功，先把这个问题解决再重读");
      return;
    }
  }
  await load();
  // 换 key 让编辑器按新内容重建（Milkdown 只在挂载时解析 markdown）
  seed.value++;
  await nextTick();
  bindImages();
  say("已重新读取");
}

async function winCtl(action: "min" | "max" | "close") {
  if (!api.isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  if (action === "min") await w.minimize();
  else if (action === "max") {
    await w.toggleMaximize();
    maxed.value = await w.isMaximized().catch(() => false);
  } else {
    // 保存交给 onCloseRequested：那儿是唯一的出口，不会漏掉
    clearTimeout(autoTimer);
    await w.close();
  }
}

/** 双击标题栏空白处 = 最大化 / 还原（和主窗口一致） */
function onTitleDblClick(e: MouseEvent) {
  if ((e.target as HTMLElement | null)?.closest("button")) return;
  void winCtl("max");
}

function onKey(e: KeyboardEvent) {
  const ctrl = e.ctrlKey || e.metaKey;
  const k = e.key.toLowerCase();
  if (ctrl && k === "s") {
    e.preventDefault();
    void save();
  } else if (ctrl && k === "o") {
    e.preventDefault();
    void openAnother();
  } else if (ctrl && (k === "r" || e.key === "F5")) {
    e.preventDefault();
    void reload();
  } else if (ctrl && k === "w") {
    e.preventDefault();
    void winCtl("close");
  } else if (e.key === "Escape" && linkPop.open) {
    closeLinkPop();
  }
}

async function boot() {
  try {
    const s = await api.loadSettings();
    settings.value = s;
    // 让 Milkdown 的公式 / 图表 / 拼写检查跟着设置走
    Object.assign(app.settings, s);
    await loadFonts().catch(() => []);
    theme.value = s.theme === "dark" ? "dark" : "light";
    applyTheme(theme.value);
    // 临时窗口底下没有背景图层，留着背景图设置只会把面板变半透明，这里撇掉
    applyLook({ ...s, bgImage: "" });
  } catch {
    /* 设置读不出来就用默认观感，不影响编辑 */
  }
  await load();
}

onMounted(async () => {
  await boot();
  window.addEventListener("keydown", onKey);
  // 捕获阶段抢在 Milkdown 的粘贴处理之前
  window.addEventListener("paste", onPaste, true);
  document.addEventListener("selectionchange", queueBar);
  if (api.isTauri) {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    maxed.value = await w.isMaximized().catch(() => false);
    stopResize = await w.onResized(async () => {
      maxed.value = await w.isMaximized().catch(() => false);
    });
    // 关窗前把没保存的落盘；存不下就不关，免得丢内容
    stopClose = await w.onCloseRequested(async (event) => {
      event.preventDefault();
      await save(true);
      if (failed.value) {
        say("保存失败，窗口先留着，别丢内容");
        return;
      }
      await w.destroy();
    });
  }
});

onBeforeUnmount(() => {
  clearTimeout(autoTimer);
  clearTimeout(imgTimer);
  window.removeEventListener("keydown", onKey);
  window.removeEventListener("paste", onPaste, true);
  document.removeEventListener("selectionchange", queueBar);
  document.removeEventListener("pointerdown", onLinkOutside, true);
  imgObserver?.disconnect();
  imgObserver = null;
  stopResize?.();
  stopClose?.();
  stopResize = null;
  stopClose = null;
  clearTimeout(autoTimer);
});

watch(
  () => el.editorVersion.value,
  () => queueBar()
);
</script>

<template>
  <div class="shell md-shell">
    <div class="titlebar solo" data-tauri-drag-region @dblclick="onTitleDblClick">
      <div class="tb-brand" data-tauri-drag-region>
        <div class="tb-logo md-logo">
          <Icon name="file" />
        </div>
        <span class="tb-name md-name" :title="doc?.path || ''">{{ title }}</span>
        <span v-if="doc" class="md-chip" :class="chipKind">{{ chip }}</span>
      </div>

      <div class="tb-right">
        <button class="icon-btn" :disabled="readonly" title="保存 (Ctrl S)" @click="save()">
          <Icon name="disk" />
        </button>
        <button class="icon-btn" title="重新读取 (Ctrl R)" @click="reload">
          <Icon name="refresh" />
        </button>
        <button class="icon-btn" title="在资源管理器中显示" @click="reveal">
          <Icon name="folder" />
        </button>
        <button class="icon-btn" :title="theme === 'dark' ? '切换浅色' : '切换深色'" @click="toggleTheme">
          <Icon :name="theme === 'dark' ? 'sun' : 'moon'" />
        </button>
        <div class="tb-sep"></div>
        <div class="win-ctl">
          <button title="最小化" @click="winCtl('min')"><Icon name="min" /></button>
          <button :title="maxed ? '还原' : '最大化'" @click="winCtl('max')">
            <Icon :name="maxed ? 'restore' : 'max'" />
          </button>
          <button class="close" title="关闭" @click="winCtl('close')"><Icon name="close" /></button>
        </div>
      </div>
    </div>

    <!-- 格式工具条：和主编辑器同一套 .fmt-bar 观感 -->
    <div v-if="!readonly && !loading && !err" class="fmt-wrap">
      <div class="fmt-bar">
        <div class="fmt-group">
          <button class="icon-btn" :class="{ on: bs.marks.strong }" title="加粗 (Ctrl B)" @click="cmd(toggleStrongCommand)">
            <Icon name="bold" />
          </button>
          <button class="icon-btn" :class="{ on: bs.marks.emphasis }" title="斜体 (Ctrl I)" @click="cmd(toggleEmphasisCommand)">
            <Icon name="italic" />
          </button>
          <button class="icon-btn" :class="{ on: bs.marks.strike_through }" title="删除线" @click="cmd(toggleStrikethroughCommand)">
            <Icon name="strike" />
          </button>
          <button class="icon-btn" :class="{ on: bs.marks.code_inline }" title="行内代码" @click="cmd(toggleInlineCodeCommand)">
            <Icon name="code" />
          </button>
        </div>

        <span class="bar-sep"></span>

        <div class="fmt-group">
          <button class="icon-btn fmt-h" :class="{ on: bs.heading === 0 }" title="正文" @click="cmd(wrapInHeadingCommand, 0)">
            ¶
          </button>
          <button class="icon-btn fmt-h" :class="{ on: bs.heading === 1 }" title="一级标题" @click="cmd(wrapInHeadingCommand, 1)">
            H1
          </button>
          <button class="icon-btn fmt-h" :class="{ on: bs.heading === 2 }" title="二级标题" @click="cmd(wrapInHeadingCommand, 2)">
            H2
          </button>
          <button class="icon-btn fmt-h" :class="{ on: bs.heading === 3 }" title="三级标题" @click="cmd(wrapInHeadingCommand, 3)">
            H3
          </button>
        </div>

        <span class="bar-sep"></span>

        <div class="fmt-group">
          <button class="icon-btn" :class="{ on: bs.list === 'bullet' }" title="无序列表" @click="cmd(wrapInBulletListCommand)">
            <Icon name="list" />
          </button>
          <button class="icon-btn" :class="{ on: bs.list === 'ordered' }" title="有序列表" @click="cmd(wrapInOrderedListCommand)">
            <Icon name="number" />
          </button>
          <button class="icon-btn" :class="{ on: bs.list === 'task' }" title="任务清单（勾选框）" @click="taskList()">
            <Icon name="todo" />
          </button>
          <button class="icon-btn" :class="{ on: bs.quote }" title="引用块" @click="cmd(wrapInBlockquoteCommand)">
            <Icon name="quote" size="sm" />
          </button>
          <button class="icon-btn" title="代码块" @click="cmd(createCodeBlockCommand)">
            <Icon name="codeBlock" />
          </button>
        </div>

        <span class="bar-sep"></span>

        <div class="fmt-group">
          <button class="icon-btn" data-link-btn :class="{ on: linkPop.open }" title="插入链接" @click="openLinkPop($event)">
            <Icon name="link" size="sm" />
          </button>
          <button class="icon-btn" title="插入图片（存到 md 旁边的 .assets 目录）" @click="insertImages">
            <Icon name="img" size="sm" />
          </button>
          <button class="icon-btn" title="插入表格（3 × 3）" @click="cmd(insertTableCommand, { row: 3, col: 3 })">
            <Icon name="grid" size="sm" />
          </button>
          <button class="icon-btn" title="插入分隔线" @click="cmd(insertHrCommand)">
            <Icon name="hr" size="sm" />
          </button>
        </div>

        <div class="fmt-right">
          <button class="fmt-save" :class="{ dirty }" :title="readonly ? '只读' : '保存 (Ctrl S)'" @click="save()">
            <Icon name="disk" size="sm" />
            <span>{{ saving ? "保存中…" : dirty ? "保存" : "已保存" }}</span>
          </button>
        </div>
      </div>

      <!-- 插入链接的小面板（和主编辑器同一套 .link-pop） -->
      <div
        v-if="linkPop.open"
        class="link-pop"
        :style="{ left: linkPos.x + 'px', top: linkPos.y + 'px' }"
      >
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
    </div>

    <div class="editor-scroll md-scroll" @click.capture="onLinkClick">
      <div v-if="loading" class="md-hint">正在读取文件…</div>
      <div v-else-if="err" class="md-hint bad">
        <Icon name="info" />
        <span>{{ err }}</span>
      </div>
      <div v-else-if="doc?.missing" class="md-hint bad">
        <Icon name="info" />
        <span>文件已经不在了：{{ doc.path }}</span>
        <button class="md-retry" @click="reload">再试一次</button>
      </div>
      <template v-else>
        <p v-if="doc?.truncated" class="md-cut">
          这个文件超过 8 MB，为免写坏原文，窗口里只读，也只显示前面一段。要改请用资源管理器打开。
        </p>
        <div class="paper">
          <MilkdownEditor
            :markdown="text"
            :doc-path="doc?.path || ''"
            :seed="seed"
            @change="onChange"
            @ready="onReady"
          />
        </div>
      </template>
    </div>

    <div class="statusbar md-foot">
      <span class="md-path" :title="doc?.path || ''">{{ doc?.path || "—" }}</span>
      <span class="spacer"></span>
      <span v-if="!readonly && !loading && !err">{{ countText }}</span>
      <span>{{ chip }}</span>
      <span v-if="sizeText">{{ sizeText }}</span>
      <span v-if="timeText">{{ timeText }}</span>
    </div>

    <Transition name="md-note">
      <div v-if="note" class="md-note">{{ note }}</div>
    </Transition>
  </div>
</template>

<style scoped>
.md-shell {
  height: 100%;
}

.md-logo {
  width: 22px;
  height: 22px;
  border-radius: 6px;
  background: var(--brand-soft);
  color: var(--brand);
}

.md-logo :deep(svg) {
  width: 13px;
  height: 13px;
}

.md-name {
  max-width: 46vw;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.md-chip {
  flex: none;
  height: 18px;
  padding: 0 6px;
  display: inline-flex;
  align-items: center;
  border-radius: 5px;
  background: var(--panel-2);
  color: var(--text-3);
  font-size: 10.5px;
  letter-spacing: 0.01em;
  transition: background 0.14s, color 0.14s;
}

.md-chip.ok {
  color: var(--text-3);
}

.md-chip.dirty {
  background: var(--brand-soft);
  color: var(--brand);
}

.md-chip.warn {
  background: var(--warn-soft, var(--panel-2));
  color: var(--warn, var(--text-2));
}

.md-scroll {
  flex: 1;
  min-height: 0;
}

/* 标题级别用文字按钮，比图标更好认 */
.fmt-bar .fmt-h {
  width: auto;
  min-width: 28px;
  padding: 0 7px;
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.02em;
  color: var(--text-2);
}

.fmt-bar .fmt-h.on {
  color: var(--brand);
}

.fmt-right {
  margin-left: auto;
  padding-left: 10px;
  flex: none;
}

.fmt-save {
  height: 26px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 11px 0 9px;
  border-radius: 7px;
  border: 1px solid var(--line);
  background: var(--panel);
  color: var(--text-2);
  font-size: 11.5px;
  white-space: nowrap;
}

.fmt-save :deep(svg) {
  width: 13px;
  height: 13px;
}

.fmt-save:hover {
  background: var(--panel-2);
  color: var(--text);
}

.fmt-save.dirty {
  border-color: transparent;
  background: var(--brand-soft);
  color: var(--brand);
}

.md-hint {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  height: 60vh;
  color: var(--text-3);
  font-size: 12.5px;
}

.md-hint.bad {
  color: var(--text-2);
}

.md-retry {
  height: 26px;
  padding: 0 12px;
  border-radius: 7px;
  border: 1px solid var(--line);
  background: var(--panel);
  color: var(--text-2);
  font-size: 12px;
}

.md-retry:hover {
  background: var(--panel-2);
  color: var(--text);
}

.md-cut {
  margin: 14px auto 0;
  max-width: var(--editor-width, 860px);
  padding: 8px 12px;
  border-radius: 8px;
  background: var(--panel-2);
  color: var(--text-3);
  font-size: 12px;
}

.md-foot {
  height: 26px;
  gap: 12px;
  font-size: 10.5px;
}

.md-path {
  max-width: 52%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.md-note {
  position: fixed;
  left: 50%;
  bottom: 44px;
  transform: translateX(-50%);
  max-width: 70vw;
  padding: 7px 13px;
  border-radius: 9px;
  background: var(--text);
  color: var(--win);
  font-size: 12px;
  line-height: 1.5;
  box-shadow: 0 8px 24px rgb(0 0 0 / 18%);
  pointer-events: none;
}

.md-note-enter-active,
.md-note-leave-active {
  transition:
    opacity 0.16s ease,
    transform 0.16s ease;
}

.md-note-enter-from,
.md-note-leave-to {
  opacity: 0;
  transform: translateX(-50%) translateY(4px);
}
</style>
