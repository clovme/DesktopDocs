<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import Icon from "./Icon.vue";
import TreeItem from "./TreeItem.vue";
import type { ApiClient, TreeNode } from "../lib/types";
import {
  app,
  askConfirm,
  cancelRename,
  commitRename,
  currentFolder,
  exportDoc,
  exportDocAsHtml,
  exportDocAsPdf,
  exportFolder,
  importDocs,
  move,
  newDoc,
  newFolder,
  newMindDoc,
  openDoc,
  parentOf,
  rememberTree,
  remove,
  removeMany,
  rename,
  toast,
  toggleDocApi,
  toggleDocApiCopy,
  toggleDocApiDownload,
  togglePanel,
} from "../lib/store";
import { absPathOf, deleteApiClient, fsExists, listApiClients, newApiClient, renameApiClient, revealPath } from "../lib/api";
import { copyText } from "../lib/clipboard";

const openPaths = ref<string[]>([]);
const selected = ref<string[]>([]);
/** Shift 连选的锚点：最近一次普通点击（含 Ctrl 点击）的那一行 */
let pickAnchor = "";
/** 最后一次按下鼠标是不是在侧栏里：Delete 删文档只在这种时候生效，避免误删 */
let sideActive = false;
const ctx = reactive<{ node: TreeNode | null; x: number; y: number; reveal: boolean }>({
  node: null,
  x: 0,
  y: 0,
  reveal: false,
});
const moving = ref<string[] | null>(null);
const target = ref("");
const ctxBox = ref<HTMLElement | null>(null);
/** 右键空白处的「顶层新建」菜单 */
const rootMenu = ref(false);
const root = reactive({ x: 0, y: 0 });
/** 拖到树末尾的空白处时，显示一条末尾插入线 */
const endDrop = ref(false);
/** 拖动时跟着指针走的落点提示，告诉用户松手后会发生什么 */
const dragHint = ref("");
const dragHintPos = reactive({ x: 0, y: 0 });
/** 指针拖拽排序：不依赖浏览器原生 HTML5 drag，WebView 里更稳 */
const ptrDrag = reactive({
  src: "",
  startX: 0,
  startY: 0,
  x: 0,
  y: 0,
  active: false,
  mode: "" as "" | "before" | "after" | "move" | "end",
  target: "",
});
let dragScrollTimer = 0;
let suppressClick = false;
/** 移动等耗时操作的状态，显示在侧栏底部 */
const opBusy = ref("");

/** 跑一个可能较慢的操作；至少亮 0.5 秒，避免一闪而过看不清 */
async function withBusy<T>(label: string, fn: () => Promise<T>): Promise<T> {
  const started = performance.now();
  opBusy.value = label;
  try {
    return await fn();
  } finally {
    const left = 500 - (performance.now() - started);
    if (left > 0) await new Promise((r) => setTimeout(r, left));
    opBusy.value = "";
  }
}

onMounted(() => {
  window.addEventListener("pointerdown", onRowPointerDown, true);
  window.addEventListener("pointermove", onRowPointerMove, true);
  window.addEventListener("pointerup", onRowPointerUp, true);
  window.addEventListener("pointercancel", onPtrCancel, true);
  window.addEventListener("click", onDragClick, true);
  window.addEventListener("blur", onPtrCancel);
  window.addEventListener("pointerdown", onAway, true);
  window.addEventListener("contextmenu", onAway, true);
  window.addEventListener("keydown", onKey, true);
});
onBeforeUnmount(() => {
  window.removeEventListener("pointerdown", onRowPointerDown, true);
  window.removeEventListener("pointermove", onRowPointerMove, true);
  window.removeEventListener("pointerup", onRowPointerUp, true);
  window.removeEventListener("pointercancel", onPtrCancel, true);
  window.removeEventListener("click", onDragClick, true);
  window.removeEventListener("blur", onPtrCancel);
  window.removeEventListener("pointerdown", onAway, true);
  window.removeEventListener("contextmenu", onAway, true);
  window.removeEventListener("keydown", onKey, true);
  stopDragScroll();
});

/** 点到菜单以外的任何地方（左键、右键、滚轮按下）都收起菜单 */
function onAway(ev: Event) {
  const t = ev.target as HTMLElement | null;
  sideActive = !!t?.closest(".side");
  if (rootMenu.value && !t?.closest(".dropdown")) rootMenu.value = false;
  if (!ctx.node) return;
  if (t?.closest(".dropdown")) return;
  ctx.node = null;
}

function onKey(ev: KeyboardEvent) {
  // F2 = 给选中项就地改名（在输入框里按 F2 不拦）
  if (ev.key === "F2") {
    const t = ev.target as HTMLElement | null;
    if (t?.closest("input,textarea,[contenteditable]")) return;
    const p = selected.value[0] || app.selected;
    if (!p) return;
    ev.preventDefault();
    ctx.node = null;
    rename(p);
    return;
  }
  if (!ctx.node) {
    // 列表里按 Delete / Backspace：批量删除选中项（正文、输入框里不拦）
    if (ev.key === "Delete" || ev.key === "Backspace") {
      if (app.dialog || moving.value || !sideActive || !selected.value.length) return;
      const t = ev.target as HTMLElement | null;
      if (t?.closest("input,textarea,select,[contenteditable],.ProseMirror,.cm-content")) return;
      ev.preventDefault();
      const list = [...selected.value];
      selected.value = [];
      pickAnchor = "";
      if (list.length > 1) void removeMany(list);
      else void remove(list[0]);
      return;
    }
    if (ev.key === "Escape" && selected.value.length) {
      ev.preventDefault();
      clearSel();
      return;
    }
    return;
  }
  if (ev.key === "Escape") {
    ctx.node = null;
    ev.stopPropagation();
    return;
  }
  // 开始打字（快捷键也算）就收起，避免菜单一直挂在屏幕上
  if (["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(ev.key)) return;
  ctx.node = null;
}

function findNode(n: TreeNode, path: string): TreeNode | null {
  if (n.path === path) return n;
  for (const c of n.children) {
    const hit = findNode(c, path);
    if (hit) return hit;
  }
  return null;
}

// 树加载后：有记过展开状态就照原样恢复（全都折叠也是一种状态），没记过就默认展开第一层
let openInit = false;
watch(
  () => app.tree,
  (t) => {
    if (!t || openInit) return;
    openInit = true;
    const saved = app.settings.openDirs;
    if (Array.isArray(saved)) {
      // 文件夹可能已经被删掉，只留还在的，免得记一堆无效路径
      openPaths.value = saved.filter((p) => findNode(t, p)?.isDir);
    } else {
      openPaths.value = t.children.filter((c) => c.isDir).map((c) => c.path);
    }
  },
  { immediate: true }
);

// 展开 / 折叠一变就落盘，下次启动沿用
watch(
  openPaths,
  (v) => {
    rememberTree({ openDirs: [...v] });
  },
  { deep: true }
);

// 新建后自动进入改名状态：把它的上级目录都展开，行内输入框才看得见
watch(
  () => app.renaming,
  (p) => {
    if (!p) return;
    revealInTree(p);
  }
);

/** 展开某一项的上级目录，并把侧栏选中项切到它 */
function revealInTree(p: string) {
  const parts = parentOf(p).split("/").filter(Boolean);
  let cur = "";
  for (const part of parts) {
    cur = cur ? `${cur}/${part}` : part;
    if (!openPaths.value.includes(cur)) openPaths.value.push(cur);
  }
  selected.value = [p];
  pickAnchor = p;
  // 展开后这一行可能被挤到看不见的地方，滚一下让它露出来
  nextTick(() => {
    const row = document.querySelector(".side .tree .tree-row.selected") as HTMLElement | null;
    row?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });
}

// 切标签时导航树跟着走：该展开的展开，该选中的选中
// 但启动时恢复上次打开的文档不算「用户切标签」，否则用户折叠好的目录每次启动都被撑开
let bootRestore = true;
watch(
  () => app.active,
  (p) => {
    if (!p) {
      selected.value = [];
      return;
    }
    if (bootRestore) {
      bootRestore = false;
      selected.value = [p];
      return;
    }
    revealInTree(p);
  }
);

function closeCtx() {
  ctx.node = null;
  rootMenu.value = false;
}

/** 脑图文档不做 Markdown / HTML / PDF 导出，菜单里直接不显示那几项 */
function isMindName(name: string) {
  return /\.mindmap$/i.test(name);
}

/* ---------- 空白处：清选中 + 顶层新建 ---------- */

/** 点空白处清掉选中，之后表头的「新建」就落到顶层，而不是选中的那个文件夹里 */
function clearSel() {
  selected.value = [];
  pickAnchor = "";
  app.selected = "";
}

function openRootCtx(ev: MouseEvent) {
  ev.preventDefault();
  ctx.node = null;
  // 贴边时把菜单夹回窗口里
  root.x = Math.min(ev.clientX, window.innerWidth - 190);
  root.y = Math.min(ev.clientY, window.innerHeight - 150);
  rootMenu.value = true;
}

/** 表头「新建」按钮的实际落点：选中了文件夹就在它里面，否则顶层 */
const targetName = computed(() => {
  const f = currentFolder();
  return f ? f.split("/").pop() || "顶层" : "顶层";
});

function importInto(folder: string) {
  closeCtx();
  importDocs(folder);
}

function toggle(path: string) {
  const i = openPaths.value.indexOf(path);
  if (i >= 0) openPaths.value.splice(i, 1);
  else openPaths.value.push(path);
}

/** 当前视图里按显示顺序排列的行（树里折叠的分支不算）——Shift 连选按这个顺序取区间 */
function visibleNodes(): TreeNode[] {
  if (todayOnly.value) return todayDocs.value;
  if (starOnly.value) return starredDocs.value;
  if (apiOnly.value) return apiTab.value === "docs" ? apiDocs.value : [];
  if (tagOnly.value) {
    const out: TreeNode[] = [];
    for (const g of tagGroups.value) if (openTags.value.includes(g.tag)) out.push(...g.docs);
    return out;
  }
  const out: TreeNode[] = [];
  const walk = (n: TreeNode) => {
    out.push(n);
    if (n.isDir && openPaths.value.includes(n.path)) n.children.forEach(walk);
  };
  for (const n of treeSorted.value?.children ?? []) walk(n);
  return out;
}

function pick(node: TreeNode, ev: MouseEvent) {
  // Shift 连选：从锚点选到当前行（区间两端都包含），并保留锚点，方便继续拉大/缩小
  if (ev.shiftKey) {
    const list = visibleNodes().map((n) => n.path);
    const anchor = pickAnchor || app.selected;
    const a = list.indexOf(anchor);
    const b = list.indexOf(node.path);
    if (a >= 0 && b >= 0) {
      selected.value = list.slice(Math.min(a, b), Math.max(a, b) + 1);
      app.selected = node.path;
      return;
    }
    // 找不到锚点（刚切过视图）：当作普通点击，只选这一行
    pickAnchor = node.path;
    selected.value = [node.path];
    app.selected = node.path;
    return;
  }

  pickAnchor = node.path;
  if (ev.ctrlKey || ev.metaKey) {
    const i = selected.value.indexOf(node.path);
    if (i >= 0) selected.value.splice(i, 1);
    else selected.value.push(node.path);
  } else {
    selected.value = [node.path];
    if (!node.isDir) openDoc(node.path);
  }
  app.selected = selected.value[0] ?? "";
}

async function openCtx(node: TreeNode, x: number, y: number) {
  ctx.node = node;
  ctx.x = x;
  ctx.y = y;
  ctx.reveal = false;
  await nextTick();
  clampCtx();
  if (!selected.value.includes(node.path)) {
    selected.value = [node.path];
    app.selected = node.path;
  }
  // 文档有正文文件（documents/<文件夹>/<id>.dd），文件夹目录也可能还在，先探一下再给「在资源管理器中显示」
  try {
    const abs = await absPathOf(node.path);
    const hit = abs ? await fsExists(abs) : false;
    if (ctx.node === node) {
      ctx.reveal = hit;
      await nextTick();
      clampCtx();
    }
  } catch {
    /* 拿不到路径就当没有 */
  }
}

/** 菜单按 fixed 定位，用实际尺寸把右下角夹回视口，避免贴着窗口边缘被切 */
function clampCtx() {
  const m = ctxBox.value;
  if (!m) return;
  const w = m.offsetWidth;
  const h = m.offsetHeight;
  ctx.x = Math.max(8, Math.min(ctx.x, window.innerWidth - w - 8));
  ctx.y = Math.max(8, Math.min(ctx.y, window.innerHeight - h - 8));
}

function startMove(paths: string[]) {
  moving.value = paths;
  target.value = "";
  ctx.node = null;
}

/** 底部批量条：删掉当前选中的整批 */
function removeBulk() {
  const list = [...selected.value];
  selected.value = [];
  pickAnchor = "";
  void removeMany(list);
}

/** 右键菜单里删除：多选时删整批，单选时走单项确认 */
function removeSelectedNow() {
  const list = [...selected.value];
  closeCtx();
  selected.value = [];
  pickAnchor = "";
  if (list.length > 1) void removeMany(list);
  else if (list.length) void remove(list[0]);
}

function doMove(dir: string) {
  if (!moving.value) return;
  const list = [...moving.value];
  // 自己搬到自己身上，或者搬进自己的子目录，都会把整棵树弄坏，直接拦掉
  if (list.some((p) => dir === p || dir.startsWith(`${p}/`))) {
    toast("不能移动到自己或自己的子文件夹里");
    return;
  }
  moving.value = null;
  withBusy(list.length > 1 ? `正在移动 ${list.length} 项…` : "正在移动…", () => Promise.all(list.map((p) => move(p, dir))))
    .then(() => {
      selected.value = [];
      toast(list.length > 1 ? `已移动 ${list.length} 项` : "已移动");
    })
    .catch((e) => toast(String(e).replace(/^Error: /, "")));
}

function dropMove(src: string, dest: string) {
  if (src === dest || dest.startsWith(`${src}/`)) return;
  withBusy("正在移动…", () => move(src, dest)).catch((e) => toast(String(e).replace(/^Error: /, "")));
}

/* ---------- 指针拖动排序 ---------- */
/* WebView 里原生 HTML5 drag 有时起不来，这里直接用 pointer 事件做拖拽：
   pointerdown 记源，移动超过 5px 进入拖拽，pointerup 按落点排序或移动。 */

function treeEl(): HTMLElement | null {
  return document.querySelector(".tree") as HTMLElement | null;
}

function rowByPath(path: string): HTMLElement | null {
  return (
    (Array.from(document.querySelectorAll(".tree-row")) as HTMLElement[]).find((r) => r.dataset.path === path) ?? null
  );
}

function clearTargetVisuals() {
  document
    .querySelectorAll(".tree-row.dragover, .tree-row.drop-before, .tree-row.drop-after")
    .forEach((r) => r.classList.remove("dragover", "drop-before", "drop-after"));
  endDrop.value = false;
  ptrDrag.mode = "";
  ptrDrag.target = "";
  dragHint.value = "";
}

function nameOfPath(path: string): string {
  const n = findNode(treeSorted.value ?? app.tree!, path);
  return n?.name.replace(/\.md$/i, "") || "这一项";
}

function dropEdgeAt(row: HTMLElement, y: number): "" | "before" | "after" | "move" {
  const rect = row.getBoundingClientRect();
  const ratio = (y - rect.top) / Math.max(1, rect.height);
  if (row.classList.contains("folder")) {
    if (ratio < 0.34) return "before";
    if (ratio > 0.66) return "after";
    return "move";
  }
  return ratio < 0.5 ? "before" : "after";
}

function updateDropTarget() {
  clearTargetVisuals();
  const tree = treeEl();
  if (!tree) return;
  const el = document.elementFromPoint(ptrDrag.x, ptrDrag.y) as HTMLElement | null;
  if (!el) return;
  const row = el.closest(".tree-row") as HTMLElement | null;
  if (row && tree.contains(row) && row.dataset.path) {
    const p = row.dataset.path;
    if (p === ptrDrag.src || p.startsWith(`${ptrDrag.src}/`)) {
      dragHint.value = "";
      return;
    }
    const name = row.querySelector(".name")?.textContent?.trim() || nameOfPath(p);
    const srcIsDir = isDirPath(ptrDrag.src);
    const dstIsDir = isDirPath(p);
    let mode = dropEdgeAt(row, ptrDrag.y);
    if (!mode) return;
    if (dstIsDir && !srcIsDir) {
      // 文件拖到文件夹上：整行都是「移入」，别为了排序把落点判定弄窄
      mode = "move";
    } else if (!dstIsDir && srcIsDir) {
      // 文件夹插到文件前后没有意义（分组是固定的），这里不给落点
      dragHint.value = "文件夹固定排在文件前面，换个位置放下";
      return;
    }
    ptrDrag.mode = mode;
    ptrDrag.target = p;
    if (mode === "move") {
      row.classList.add("dragover");
      dragHint.value = `松手移入「${name}」`;
    } else {
      row.classList.add(mode === "before" ? "drop-before" : "drop-after");
      dragHint.value = mode === "before" ? `松手插到「${name}」前面` : `松手插到「${name}」后面`;
    }
    return;
  }
  const rect = tree.getBoundingClientRect();
  if (ptrDrag.x >= rect.left && ptrDrag.x <= rect.right && ptrDrag.y >= rect.top && ptrDrag.y <= rect.bottom) {
    ptrDrag.mode = "end";
    endDrop.value = true;
    const parent = parentOf(ptrDrag.src);
    dragHint.value = `松手排到「${parent ? nameOfPath(parent) : "文档库根目录"}」末尾`;
  }
}

function startDragScroll() {
  stopDragScroll();
  dragScrollTimer = window.setInterval(() => {
    if (!ptrDrag.active) return;
    const tree = treeEl();
    if (!tree) return;
    const r = tree.getBoundingClientRect();
    if (ptrDrag.x < r.left || ptrDrag.x > r.right) return;
    let d = 0;
    if (ptrDrag.y < r.top + 26) d = -10;
    else if (ptrDrag.y > r.bottom - 26) d = 10;
    if (d) {
      tree.scrollTop += d;
      updateDropTarget();
    }
  }, 40);
}

function stopDragScroll() {
  if (dragScrollTimer) {
    window.clearInterval(dragScrollTimer);
    dragScrollTimer = 0;
  }
}

function finishPointerDrag() {
  stopDragScroll();
  clearTargetVisuals();
  const row = rowByPath(ptrDrag.src);
  row?.classList.remove("dragging");
  document.body.classList.remove("tree-dragging");
  ptrDrag.active = false;
  ptrDrag.src = "";
  ptrDrag.mode = "";
  ptrDrag.target = "";
}

function onRowPointerDown(ev: PointerEvent) {
  if (ev.button !== 0) return;
  const t = ev.target as HTMLElement | null;
  if (!t || t.closest("button, input, textarea, select, .row-more")) return;
  const row = t.closest(".tree-row") as HTMLElement | null;
  if (!row || !row.closest(".tree") || !row.dataset.path) return;
  ptrDrag.src = row.dataset.path;
  ptrDrag.startX = ev.clientX;
  ptrDrag.startY = ev.clientY;
  ptrDrag.x = ev.clientX;
  ptrDrag.y = ev.clientY;
  ptrDrag.active = false;
  ptrDrag.mode = "";
  ptrDrag.target = "";
  suppressClick = false;
  try {
    row.setPointerCapture(ev.pointerId);
  } catch {
    // 某些 WebView 不支持指针捕获，窗口级监听仍然能收到移动
  }
}

function onRowPointerMove(ev: PointerEvent) {
  if (!ptrDrag.src) return;
  if (!ptrDrag.active) {
    if (ev.buttons !== 1) {
      finishPointerDrag();
      return;
    }
    if (Math.hypot(ev.clientX - ptrDrag.startX, ev.clientY - ptrDrag.startY) < 5) return;
    ptrDrag.active = true;
    suppressClick = true;
    dragHint.value = "拖动中…";
    rowByPath(ptrDrag.src)?.classList.add("dragging");
    document.body.classList.add("tree-dragging");
    startDragScroll();
  }
  ev.preventDefault();
  ptrDrag.x = ev.clientX;
  ptrDrag.y = ev.clientY;
  dragHintPos.x = Math.min(ev.clientX + 16, Math.max(16, window.innerWidth - 250));
  dragHintPos.y = Math.min(ev.clientY + 18, Math.max(16, window.innerHeight - 44));
  updateDropTarget();
}

function onRowPointerUp() {
  if (!ptrDrag.src) return;
  if (!ptrDrag.active) {
    finishPointerDrag();
    return;
  }
  const src = ptrDrag.src;
  const mode = ptrDrag.mode;
  const target = ptrDrag.target;
  finishPointerDrag();
  window.setTimeout(() => {
    suppressClick = false;
  }, 0);
  if (mode === "before" || mode === "after") reorder(src, target, mode === "before");
  else if (mode === "move") dropMove(src, target);
  else if (mode === "end") appendToParent(src);
}

function onPtrCancel() {
  if (ptrDrag.src) finishPointerDrag();
}

function onDragClick(ev: MouseEvent) {
  if (!suppressClick) return;
  ev.preventDefault();
  ev.stopPropagation();
  suppressClick = false;
}

/** 拖到树尾空白：排到当前这一层「同一组」的最后，而不是移出文件夹 */
function appendToParent(src: string) {
  const parent = parentOf(src);
  const parentNode = parent ? findNode(treeSorted.value ?? app.tree!, parent) : treeSorted.value ?? app.tree;
  if (!parentNode) return;
  const self = findNode(parentNode, src);
  const group = (parentNode.children ?? []).filter((c) => c.path !== src && c.isDir === !!self?.isDir);
  const last = group[group.length - 1];
  if (last) reorder(src, last.path, false);
}

function collapseAll() {
  openPaths.value = [];
}

function expandAll() {
  const out: string[] = [];
  const walk = (n: TreeNode) => {
    if (n.isDir) {
      if (n.path) out.push(n.path);
      n.children.forEach(walk);
    }
  };
  if (app.tree) app.tree.children.forEach(walk);
  openPaths.value = out;
}

/* ---------- 排序：文件夹优先 + sort 值 ---------- */
/* 菜单整个去掉了，规则只剩一条：文件夹永远在文件前面，
   组内按 path 记的 sort 值从小到大排；没记过 sort 的（新建的、从外部放进来的）
   按最大值处理，落在同组末尾并按名称排。拖动后整层重算 sort 值。 */

const SORT_GAP = 1000;

function sortOf(path: string): number {
  const v = app.settings.treeSortIndex?.[path];
  return typeof v === "number" && Number.isFinite(v) ? v : Number.MAX_SAFE_INTEGER;
}

function isDirPath(path: string): boolean {
  return !!findNode(treeSorted.value ?? app.tree!, path)?.isDir;
}

/** 排一层：文件夹优先 → sort 升序 → 名称 */
function sortLayer(kids: TreeNode[]): TreeNode[] {
  return [...kids].sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    const d = sortOf(a.path) - sortOf(b.path);
    if (d) return d;
    return a.name.localeCompare(b.name, "zh");
  });
}

const treeSorted = computed<TreeNode | null>(() => {
  const root = app.tree;
  if (!root) return null;
  const walk = (n: TreeNode): TreeNode => ({ ...n, children: sortLayer(n.children.map(walk)) });
  return walk(root);
});

/** 拖动排序：把 src 插到同层 target 前 / 后，再按新顺序整层重编 sort 值 */
function reorder(src: string, target: string, before: boolean) {
  if (src === target) return;
  if (parentOf(src) !== parentOf(target)) {
    toast("同一层里的条目才能拖动排序");
    return;
  }
  const parent = parentOf(src);
  const parentNode = parent ? findNode(treeSorted.value ?? app.tree!, parent) : treeSorted.value;
  if (!parentNode) return;
  const moving = parentNode.children.find((c) => c.path === src);
  const anchor = parentNode.children.find((c) => c.path === target);
  if (!moving || !anchor) return;
  if (moving.isDir !== anchor.isDir) {
    toast("文件夹固定排在文件前面");
    return;
  }
  const ids = parentNode.children.map((c) => c.path).filter((p) => p !== src);
  const to = ids.indexOf(target);
  if (to < 0) return;
  const group = new Map(parentNode.children.map((c) => [c.path, c.isDir] as const));
  group.set(src, moving.isDir);
  ids.splice(before ? to : to + 1, 0, src);

  // 整层重编：文件夹、文件各自从 1 开始，间隔 1000，以后插中间也有余量
  const index = { ...(app.settings.treeSortIndex ?? {}) };
  let dirSeq = 0;
  let fileSeq = 0;
  for (const p of ids) {
    index[p] = (group.get(p) ? ++dirSeq : ++fileSeq) * SORT_GAP;
  }
  rememberTree({ treeSortIndex: index });
}

/** 移动到… 的候选目录：跟导航树一个顺序（文件夹优先 + sort 值）；正在移动的项及其子目录不列出来 */
const flatDirs = computed(() => {
  const out: { path: string; name: string; depth: number }[] = [
    { path: "", name: "文档库根目录", depth: 0 },
  ];
  const movingPaths = moving.value ?? [];
  const blocked = (p: string) => movingPaths.some((m) => p === m || p.startsWith(`${m}/`));
  const walk = (n: TreeNode, depth: number) => {
    for (const c of n.children) {
      if (!c.isDir || blocked(c.path)) continue;
      out.push({ path: c.path, name: c.name, depth });
      walk(c, depth + 1);
    }
  };
  const root = treeSorted.value ?? app.tree;
  if (root) walk(root, 1);
  return out;
});

const docCount = computed(() => {
  let n = 0;
  const walk = (node: TreeNode) => {
    if (!node.isDir) n++;
    node.children.forEach(walk);
  };
  if (app.tree) walk(app.tree);
  return n;
});

/* ---------- 星标视图 ---------- */

const starOnly = ref(false);
/** 接口视图：只列标记成「可被 API 调用」的文档 */
const apiOnly = ref(false);
/** 设置里是否开了接口 —— 没开时第五个入口和右键标记都不出现 */
const apiOn = computed(() => !!app.settings.apiEnabled);

/** 每篇接口文档现在放到哪一档：只读 / 拷贝 / 下载 */
function permText(d: TreeNode) {
  if (!d.apiCopy) return "只读";
  if (!d.apiDownload) return "可拷贝";
  return "可下载";
}
function permOf(d: TreeNode) {
  if (!d.apiCopy) return "ro";
  if (!d.apiDownload) return "copy";
  return "dl";
}

/** 接口文档行只显示父目录名，完整路径放 title，侧栏太窄放不下整条 */
function folderTail(path: string) {
  const parts = path.split("/").slice(0, -1);
  return parts.length ? parts[parts.length - 1] : "顶层";
}
function folderFull(path: string) {
  const parts = path.split("/").slice(0, -1);
  return parts.length ? parts.join(" / ") : "顶层";
}

/** 点放行档位按「只读 → 可拷贝 → 可下载 → 只读」转一圈 */
async function cyclePerm(d: TreeNode) {
  if (!d.apiCopy) {
    await toggleDocApiCopy(d.path, true);
  } else if (!d.apiDownload) {
    await toggleDocApiDownload(d.path, true);
  } else {
    await toggleDocApiDownload(d.path, false);
    await toggleDocApiCopy(d.path, false);
  }
}

/** 最近 5 分钟有请求就当在线 */
function isLive(c: ApiClient) {
  return !!c.lastSeen && Date.now() / 1000 - c.lastSeen < 300;
}

// 在设置里把接口关掉时，如果正停在接口视图，顺手退回目录树
watch(apiOn, (on) => {
  if (!on) apiOnly.value = false;
});

/** 全库星标文档（扁平列出，按名字排） */
const starredDocs = computed(() => {
  const out: TreeNode[] = [];
  const walk = (n: TreeNode) => {
    for (const c of n.children) {
      if (c.isDir) walk(c);
      else if (c.starred) out.push(c);
    }
  };
  if (app.tree) walk(app.tree);
  return out.sort((a, b) => a.name.localeCompare(b.name, "zh"));
});

function toggleStarView() {
  starOnly.value = !starOnly.value;
  if (starOnly.value) {
    todayOnly.value = false;
    tagOnly.value = false;
    apiOnly.value = false;
    app.view = "workspace";
    ctx.node = null;
  }
}

/* ---------- 标签视图 ---------- */

const tagOnly = ref(false);

/** 全库标签分组：每个标签带上用到它的文档，按标签名排 */
const tagGroups = computed<{ tag: string; docs: TreeNode[] }[]>(() => {
  const map = new Map<string, TreeNode[]>();
  const walk = (n: TreeNode) => {
    for (const c of n.children) {
      if (c.isDir) walk(c);
      else
        for (const t of c.tags ?? []) {
          if (!map.has(t)) map.set(t, []);
          map.get(t)!.push(c);
        }
    }
  };
  if (app.tree) walk(app.tree);
  return [...map.entries()]
    .map(([tag, docs]) => ({ tag, docs: docs.sort((a, b) => a.name.localeCompare(b.name, "zh")) }))
    .sort((a, b) => a.tag.localeCompare(b.tag, "zh"));
});

const openTags = ref<string[]>([]);

function toggleTag(t: string) {
  openTags.value = openTags.value.includes(t) ? openTags.value.filter((x) => x !== t) : [...openTags.value, t];
}

function toggleTagView() {
  tagOnly.value = !tagOnly.value;
  if (tagOnly.value) {
    todayOnly.value = false;
    starOnly.value = false;
    apiOnly.value = false;
    app.view = "workspace";
    ctx.node = null;
    openTags.value = tagGroups.value.map((g) => g.tag).slice(0, 1);
  }
}

/* ---------- 今日视图 ---------- */

const todayOnly = ref(false);

/** 当前是不是「筛选视图」（今日 / 星标 / 标签 / 接口）——列表是扁平的，树操作要收起来 */
const filtered = computed(() => todayOnly.value || starOnly.value || tagOnly.value || apiOnly.value);

/** 今天动过的文档（按修改时间倒序） */
const todayDocs = computed(() => {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const from = start.getTime() / 1000;
  const out: TreeNode[] = [];
  const walk = (node: TreeNode) => {
    for (const c of node.children) {
      if (c.isDir) walk(c);
      else if (c.mtime >= from) out.push(c);
    }
  };
  if (app.tree) walk(app.tree);
  return out.sort((a, b) => b.mtime - a.mtime);
});

function fmtTime(t: number) {
  return new Date(t * 1000).toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
}

function toggleTodayView() {
  todayOnly.value = !todayOnly.value;
  if (todayOnly.value) {
    starOnly.value = false;
    tagOnly.value = false;
    apiOnly.value = false;
    app.view = "workspace";
    ctx.node = null;
  }
}

/* ---------- 接口视图 ---------- */

/** 标记成「可被 API 调用」的文档，全库扁平列出 */
const apiDocs = computed(() => {
  const out: TreeNode[] = [];
  const walk = (n: TreeNode) => {
    for (const c of n.children) {
      if (c.isDir) walk(c);
      else if (c.api) out.push(c);
    }
  };
  if (app.tree) walk(app.tree);
  return out.sort((a, b) => a.name.localeCompare(b.name, "zh"));
});

function toggleApiView() {
  apiOnly.value = !apiOnly.value;
  if (apiOnly.value) {
    todayOnly.value = false;
    starOnly.value = false;
    tagOnly.value = false;
    app.view = "workspace";
    ctx.node = null;
    loadClients();
  }
}

/* ---------- 接口连接（每个外部调用方一条） ---------- */

/** 「接口」视图里的小页签：文档 / 连接 */
const apiTab = ref<"docs" | "clients">("docs");
const clients = ref<ApiClient[]>([]);
const editingClient = ref("");
const clientDraft = ref("");

async function loadClients() {
  try {
    clients.value = await listApiClients();
  } catch (e) {
    console.error(e);
  }
}

async function addClient() {
  try {
    const c = await newApiClient("");
    clients.value = [c, ...clients.value];
    apiTab.value = "clients";
    // 生成即复制，省得再点一次；令牌只在这一行和复制的剪贴板里出现
    const ok = await copyText(c.token);
    toast(ok ? `已生成连接「${c.name}」，令牌已复制` : "已生成连接，可点右侧按钮复制令牌");
    startRenameClient(c);
  } catch (e) {
    console.error(e);
    toast("新建连接失败");
  }
}

async function copyToken(c: ApiClient) {
  const ok = await copyText(c.token);
  toast(ok ? "令牌已复制" : "复制失败，请手动选中令牌");
}

function startRenameClient(c: ApiClient) {
  editingClient.value = c.id;
  clientDraft.value = c.name;
  nextTick(() => {
    const el = document.querySelector(".side .api-row input.rename-in") as HTMLInputElement | null;
    el?.focus();
    el?.select();
  });
}

async function commitRenameClient(c: ApiClient) {
  if (editingClient.value !== c.id) return;
  const name = clientDraft.value.trim();
  editingClient.value = "";
  if (!name || name === c.name) return;
  try {
    await renameApiClient(c.id, name);
    c.name = name;
  } catch (e) {
    console.error(e);
    toast(String(e).replace(/^Error: /, ""));
  }
}

function cancelRenameClient() {
  editingClient.value = "";
}

async function removeClient(c: ApiClient) {
  const ok = await askConfirm({
    title: `删除连接「${c.name}」？`,
    message: "这条连接的令牌会立刻作废，外部脚本再调用会失效。它导入过的文档不会跟着删。",
    ok: "删除连接",
    danger: true,
  });
  if (!ok) return;
  try {
    await deleteApiClient(c.id);
    clients.value = clients.value.filter((x) => x.id !== c.id);
    toast("连接已删除，令牌已作废");
  } catch (e) {
    console.error(e);
    toast("删除连接失败");
  }
}

function fmtSeen(t: number) {
  if (!t) return "还没连上";
  return new Date(t * 1000).toLocaleString("zh-CN", { hour12: false });
}

</script>

<template>
  <aside class="side">
    <div class="side-top">
      <div class="view-tile" :class="{ on: todayOnly }" title="今日修改过的文档" @click="toggleTodayView">
        <Icon name="calendar" />
        <div class="lb"><span>今日</span><span class="cnt">{{ todayDocs.length }}</span></div>
      </div>
      <div class="view-tile" :class="{ on: starOnly }" title="星标文档" @click="toggleStarView">
        <Icon name="star" />
        <div class="lb"><span>星标</span><span class="cnt">{{ starredDocs.length }}</span></div>
      </div>
      <div class="view-tile" :class="{ on: tagOnly }" title="按标签汇总" @click="toggleTagView">
        <Icon name="tags" />
        <div class="lb"><span>标签</span><span class="cnt">{{ tagGroups.length }}</span></div>
      </div>
      <div class="view-tile" :class="{ on: app.view === 'attachments' }" title="附件库" @click="app.view = 'attachments'">
        <Icon name="clip" />
        <div class="lb"><span>附件</span><span class="cnt">{{ app.attachments.length }}</span></div>
      </div>
      <div v-if="apiOn" class="view-tile" :class="{ on: apiOnly }" title="开放给 API 调用的文档" @click="toggleApiView">
        <Icon name="api" />
        <div class="lb"><span>接口</span><span class="cnt">{{ apiDocs.length }}</span></div>
      </div>
    </div>

    <div class="side-head">
      <span>文档库</span>
      <span style="color: var(--text-3); font-family: var(--mono)">{{ docCount }}</span>
      <div class="acts">
        <!-- 筛选视图（今日 / 星标 / 标签）下列表是扁平的，树相关的新建、展开、折叠都不适用，只留收起侧栏 -->
        <button v-if="!filtered" class="icon-btn" :title="`新建文档（${targetName}）`" @click="newDoc()"><Icon name="fileAdd" /></button>
        <button v-if="!filtered" class="icon-btn" :title="`新建脑图（${targetName}）`" @click="newMindDoc()"><Icon name="mindmap" /></button>
        <button v-if="!filtered" class="icon-btn" :title="`新建文件夹（${targetName}）`" @click="newFolder()"><Icon name="folderAdd" /></button>
        <button v-if="!filtered" class="icon-btn" title="全部展开" @click="expandAll"><Icon name="expandAll" /></button>
        <button v-if="!filtered" class="icon-btn" title="全部折叠" @click="collapseAll"><Icon name="collapseAll" /></button>
        <button class="icon-btn" title="收起导航树" @click="togglePanel('sidebar')"><Icon name="panel" /></button>
      </div>
    </div>

    <div
      class="tree"
      @click.self="clearSel"
      @contextmenu.self.prevent="openRootCtx"
    >
      <div v-if="todayOnly" class="star-list">
        <div
          v-for="d in todayDocs"
          :key="d.path"
          class="star-row today-row"
          :class="{ selected: selected.includes(d.path) }"
          @click="pick(d, $event)"
        >
          <span class="nm">{{ d.name.replace(/\.md$/i, "") }}</span>
          <span class="tm">{{ fmtTime(d.mtime) }}</span>
        </div>
        <div v-if="!todayDocs.length" class="tree-empty">
          今天还没有动过的文档。写过或改过的文档会按时间排在这里。
        </div>
      </div>
      <div v-else-if="starOnly" class="star-list">
        <div
          v-for="d in starredDocs"
          :key="d.path"
          class="star-row"
          :class="{ selected: selected.includes(d.path) }"
          @click="pick(d, $event)"
        >
          <Icon name="star" size="sm" class="star-mark" />
          <span class="nm">{{ d.name.replace(/\.md$/i, "") }}</span>
        </div>
        <div v-if="!starredDocs.length" class="tree-empty">
          还没有星标文档。点开一篇文档，在右侧「属性」里点上星标按钮，它就会出现在这里。
        </div>
      </div>

      <div v-else-if="apiOnly" class="api-view">
        <div class="api-tabs">
          <button class="api-tab" :class="{ on: apiTab === 'docs' }" @click="apiTab = 'docs'">
            文档 <span class="n">{{ apiDocs.length }}</span>
          </button>
          <button class="api-tab" :class="{ on: apiTab === 'clients' }" @click="apiTab = 'clients'; loadClients()">
            连接 <span class="n">{{ clients.length }}</span>
          </button>
          <button v-if="apiTab === 'clients'" class="icon-btn" title="新增连接（生成令牌）" @click="addClient">
            <Icon name="fileAdd" size="sm" />
          </button>
        </div>

        <div v-if="apiTab === 'docs'" class="star-list">
          <div
            v-for="d in apiDocs"
            :key="d.path"
            class="star-row"
            :class="{ selected: selected.includes(d.path) }"
            @click="pick(d, $event)"
            @contextmenu.prevent="openCtx(d, $event.clientX, $event.clientY)"
          >
            <Icon name="api" size="sm" class="star-mark" />
            <span class="nm">{{ d.name.replace(/\.md$/i, "") }}</span>
            <span class="tm" :title="'目录：' + folderFull(d.path)">· {{ folderTail(d.path) }}</span>
            <span
              class="perm"
              :class="permOf(d)"
              title="点击切换放行级别：只读 → 可拷贝 → 可下载"
              @click.stop="cyclePerm(d)"
            >{{ permText(d) }}</span>
          </div>
          <div v-if="!apiDocs.length" class="tree-empty">
            还没有开放给 API 的文档。在左侧树里右键一篇文档，选「开放接口调用」，它就会出现在这里。
          </div>
        </div>

        <div v-else class="star-list">
          <div v-for="c in clients" :key="c.id" class="star-row api-row">
            <Icon name="api" size="sm" class="star-mark" />
            <span
              class="live-dot"
              :class="{ live: isLive(c) }"
              :title="isLive(c) ? '最近 5 分钟有请求' : '最近没有请求'"
            ></span>
            <div class="api-meta">
              <input
                v-if="editingClient === c.id"
                v-model="clientDraft"
                class="rename-in"
                @keydown.enter.prevent="commitRenameClient(c)"
                @keydown.esc.prevent="cancelRenameClient()"
                @blur="commitRenameClient(c)"
              />
              <span v-else class="nm" @dblclick="startRenameClient(c)">{{ c.name }}</span>
              <span class="tm">
                <template v-if="c.lastSeen">{{ c.host || "未知主机" }} · {{ fmtSeen(c.lastSeen) }} · 导入 {{ c.imports }} 篇</template>
                <template v-else>还没连上 · 令牌 {{ c.token.slice(0, 14) }}…</template>
              </span>
            </div>
            <div class="row-acts">
              <button class="icon-btn" title="复制令牌" @click.stop="copyToken(c)"><Icon name="copy" size="sm" /></button>
              <button class="icon-btn" title="重命名" @click.stop="startRenameClient(c)"><Icon name="pen" size="sm" /></button>
              <button class="icon-btn danger" title="删除连接" @click.stop="removeClient(c)"><Icon name="trash" size="sm" /></button>
            </div>
          </div>
          <div v-if="!clients.length" class="tree-empty">
            还没有连接。点上面的「+」生成一条令牌，把令牌交给外部脚本；它第一次连上来时会自报主机名，这里就会出现一条以主机名为默认名字的连接，可以随时改名或删除。
          </div>
        </div>
      </div>

      <div v-else-if="tagOnly" class="star-list">
        <div v-for="g in tagGroups" :key="g.tag" class="tag-group">
          <div class="star-row tag-head" @click="toggleTag(g.tag)">
            <Icon name="tag" size="sm" />
            <span class="nm">{{ g.tag }}</span>
            <span class="cnt">{{ g.docs.length }}</span>
          </div>
          <div v-if="openTags.includes(g.tag)">
            <div
              v-for="d in g.docs"
              :key="d.path"
              class="star-row sub"
              :class="{ selected: selected.includes(d.path) }"
              @click="pick(d, $event)"
            >
              <span class="nm">{{ d.name.replace(/\.md$/i, "") }}</span>
            </div>
          </div>
        </div>
        <div v-if="!tagGroups.length" class="tree-empty">
          还没有标签。打开文档，在右侧「属性」的标签框里输入后回车就能加上。
        </div>
      </div>
      <template v-else-if="treeSorted && treeSorted.children.length">
        <TreeItem
          v-for="node in treeSorted.children"
          :key="node.path"
          :node="node"
          :depth="0"
          :open-paths="openPaths"
          :selected="selected"
          :renaming="app.renaming"
          @toggle="toggle"
          @ctx="openCtx"
          @pick="pick"
          @renamecommit="(p, v) => commitRename(p, v)"
          @renamecancel="cancelRename"
        />
        <div v-if="endDrop" class="drop-end-line"></div>
      </template>
      <div v-else class="tree-empty">
        还没有文档。点上方「+」新建文档，文件会以 Markdown 形式保存在你的数据文件夹里。
      </div>
    </div>

    <div v-if="opBusy" class="side-busy" role="status" aria-live="polite">
      <span class="side-spin" aria-hidden="true"></span>
      <span>{{ opBusy }}</span>
    </div>

    <div v-if="selected.length > 1" class="bulk">
      <span>已选 {{ selected.length }} 项</span>
      <button class="btn sm" @click="startMove([...selected])">移动到…</button>
      <button class="btn sm danger" @click="removeBulk">删除</button>
      <button class="icon-btn" title="取消选择" @click="clearSel"><Icon name="close" size="sm" /></button>
    </div>

    <!-- 拖动时跟着指针的落点提示 -->
    <Teleport to="body">
      <div
        v-if="ptrDrag.active && dragHint"
        class="drag-hint"
        :style="{ left: `${dragHintPos.x}px`, top: `${dragHintPos.y}px` }"
      >
        {{ dragHint }}
      </div>
    </Teleport>

    <!-- 右键菜单 -->
    <Teleport to="body">
    <div
      v-if="ctx.node"
      ref="ctxBox"
      class="dropdown ctx-tree"
      :style="{ left: `${ctx.x}px`, top: `${ctx.y}px` }"
      @click.stop
    >
      <div class="lbl">{{ ctx.node.name }}</div>
      <button v-if="ctx.node.isDir" class="it" @click="newDoc(ctx.node!.path); closeCtx()">
        <Icon name="fileAdd" size="sm" />新建文档
      </button>
      <button v-if="ctx.node.isDir" class="it" @click="newMindDoc(ctx.node!.path); closeCtx()">
        <Icon name="mindmap" size="sm" />新建脑图
      </button>
      <button v-if="ctx.node.isDir" class="it" @click="newFolder(ctx.node!.path); closeCtx()">
        <Icon name="folderAdd" size="sm" />新建文件夹
      </button>
      <button v-if="ctx.node.isDir" class="it" @click="importInto(ctx.node!.path)">
        <Icon name="inbox" size="sm" />导入 Markdown…
      </button>
      <button v-if="ctx.node.isDir" class="it" @click="exportFolder(ctx.node!.path); closeCtx()">
        <Icon name="export" size="sm" />导出文件夹…
      </button>
      <button v-else class="it" @click="openDoc(ctx.node!.path); closeCtx()">
        <Icon name="file" size="sm" />打开
      </button>
      <button v-if="!ctx.node.isDir && !isMindName(ctx.node.name)" class="it" @click="exportDoc(ctx.node!.path); closeCtx()">
        <!-- TODO: Markdown 专属图标未到，先沿用 export，设计给了再换 -->
        <Icon name="export" size="sm" />导出 Markdown
      </button>
      <button v-if="!ctx.node.isDir && !isMindName(ctx.node.name)" class="it" @click="exportDocAsHtml(ctx.node!.path); closeCtx()">
        <Icon name="fileCode" />导出 HTML（图片内联）
      </button>
      <button v-if="!ctx.node.isDir && !isMindName(ctx.node.name)" class="it" @click="exportDocAsPdf(ctx.node!.path); closeCtx()">
        <Icon name="filePdf" />导出 PDF
      </button>
      <button v-if="!ctx.node.isDir && apiOn" class="it" @click="toggleDocApi(ctx.node!.path); closeCtx()">
        <Icon name="api" size="sm" />{{ ctx.node.api ? "关闭接口调用" : "开放接口调用" }}
      </button>
      <button
        v-if="!ctx.node.isDir && apiOn && ctx.node.api"
        class="it"
        @click="toggleDocApiCopy(ctx.node!.path); closeCtx()"
      >
        <Icon name="copy" size="sm" />{{ ctx.node.apiCopy ? "关闭正文拷贝" : "允许正文拷贝" }}
      </button>
      <button
        v-if="!ctx.node.isDir && apiOn && ctx.node.api"
        class="it"
        @click="toggleDocApiDownload(ctx.node!.path); closeCtx()"
      >
        <Icon name="export" size="sm" />{{ ctx.node.apiDownload ? "关闭文件下载" : "允许文件下载" }}
      </button>
      <button class="it" @click="rename(ctx.node!.path, ctx.node!.name); closeCtx()">
        <Icon name="pen" size="sm" />重命名
      </button>
      <button class="it" @click="startMove(selected.length > 1 && selected.includes(ctx.node!.path) ? [...selected] : [ctx.node!.path])">
        <Icon name="move" size="sm" />{{ selected.length > 1 && selected.includes(ctx.node!.path) ? `移动选中的 ${selected.length} 项…` : "移动到…" }}
      </button>
      <button v-if="ctx.reveal" class="it" @click="revealPath(ctx.node!.path); closeCtx()">
        <Icon name="folder" size="sm" />在资源管理器中显示
      </button>
      <div class="hr"></div>
      <button v-if="selected.length > 1" class="it danger" @click="removeSelectedNow">
        <Icon name="trash" size="sm" />删除选中的 {{ selected.length }} 项
      </button>
      <button v-else class="it danger" @click="remove(ctx.node!.path); closeCtx()">
        <Icon name="trash" size="sm" />删除
      </button>
    </div>
    </Teleport>

    <!-- 空白处右键：顶层新建（不用先取消选中也能建在根上） -->
    <Teleport to="body">
      <div
        v-if="rootMenu"
        class="dropdown ctx-tree root-ctx"
        :style="{ left: `${root.x}px`, top: `${root.y}px` }"
        @click.stop
      >
        <div class="lbl">文档库顶层</div>
        <button class="it" @click="newFolder(''); rootMenu = false">
          <Icon name="folderAdd" size="sm" />新建文件夹
        </button>
        <button class="it" @click="newDoc(''); rootMenu = false">
          <Icon name="fileAdd" size="sm" />新建文档
        </button>
        <button class="it" @click="newMindDoc(''); rootMenu = false">
          <Icon name="mindmap" size="sm" />新建脑图
        </button>
        <button class="it" @click="importInto('')">
          <Icon name="inbox" size="sm" />导入 Markdown…
        </button>
      </div>
    </Teleport>

    <!-- 移动对话框 -->
    <Teleport to="body">
      <div v-if="moving" class="overlay" @click.self="moving = null">
        <div class="dialog" style="width: 460px">
          <h3>移动到 · {{ moving.length > 1 ? `${moving.length} 项` : moving[0].split('/').pop() }}</h3>
          <div class="dialog-body">
            <div class="move-list">
              <button
                v-for="d in flatDirs"
                :key="d.path"
                class="move-item"
                :class="{ on: target === d.path }"
                :style="{ paddingLeft: `${10 + d.depth * 16}px` }"
                @click="target = d.path"
              >
                <Icon :name="d.path ? 'folder' : 'inbox'" size="sm" />
                <span>{{ d.name }}</span>
              </button>
            </div>
          </div>
          <div class="dialog-foot">
            <button class="btn" @click="moving = null">取消</button>
            <button class="btn primary" @click="doMove(target)">移动到此处</button>
          </div>
        </div>
      </div>
    </Teleport>
  </aside>
</template>
