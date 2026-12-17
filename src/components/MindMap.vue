<script setup lang="ts">
/**
 * 脑图编辑器。
 *
 * 一份脑图 = 一棵节点树，正文里存 JSON，保存仍走 markDirty 那条自动保存。
 * 画布结构：canvas（吃掉所有指针/滚轮）→ world（整体平移缩放）→ svg 连线 + 节点 div。
 * 节点位置全部来自 lib/mindmap.ts 算好的世界坐标，这里只负责画和接手势。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { save } from "@tauri-apps/plugin-dialog";
import Icon from "./Icon.vue";
import * as api from "../lib/api";
import { titleOf, toast } from "../lib/store";
import {
  MIND_PALETTE,
  addMindChild,
  addMindSibling,
  collapseAll,
  countMindNodes,
  expandAll,
  findMindNode,
  findMindParent,
  isMindDescendant,
  layoutMind,
  parseMind,
  removeMindNode,
  reparentMindNode,
  serializeMind,
  visibleChildren,
  type LaidNode,
  type MindDoc,
  type MindLayout,
  type MindNode,
} from "../lib/mindmap";

const props = defineProps<{ path: string; content: string }>();
const emit = defineEmits<{ (e: "change", text: string): void }>();

const EXPO_FONT = `"Microsoft YaHei", "Segoe UI", "PingFang SC", sans-serif`;

const doc = ref<MindDoc>(parseMind(props.content, titleOf(props.path)));
const layout = computed(() => layoutMind(doc.value));
const nodeCount = computed(() => countMindNodes(doc.value.root));

const canvasEl = ref<HTMLDivElement | null>(null);
const editEl = ref<HTMLTextAreaElement | null>(null);

const zoom = ref(1);
const pan = ref({ x: 0, y: 0 });
const selectedId = ref(doc.value.root.id);
const editingId = ref("");
const editText = ref("");
const dragOverId = ref("");

const selectedNode = computed(() => findMindNode(doc.value.root, selectedId.value));

const worldStyle = computed(() => ({
  transform: `translate(${pan.value.x}px, ${pan.value.y}px) scale(${zoom.value})`,
}));

/* ------------------------------- 保存 / 同步 ------------------------------- */

/** 自己刚写回去的正文，避免 watch 回环把选中和编辑态冲掉 */
let lastEmit = "";

function emitChange() {
  const text = serializeMind(doc.value);
  lastEmit = text;
  emit("change", text);
}

watch(
  () => props.path,
  () => {
    doc.value = parseMind(props.content, titleOf(props.path));
    selectedId.value = doc.value.root.id;
    editingId.value = "";
    lastEmit = "";
    undoStack.length = 0;
    redoStack.length = 0;
    nextTick(fit);
  }
);

watch(
  () => props.content,
  (v) => {
    if (v === lastEmit) return;
    if (serializeMind(doc.value) === v) return;
    if (editingId.value) return;
    doc.value = parseMind(v, titleOf(props.path));
    if (!findMindNode(doc.value.root, selectedId.value)) selectedId.value = doc.value.root.id;
  }
);

/* ------------------------------- 撤销 / 重做 ------------------------------- */

const undoStack: string[] = [];
const redoStack: string[] = [];

function snapshot() {
  undoStack.push(serializeMind(doc.value));
  if (undoStack.length > 120) undoStack.shift();
  redoStack.length = 0;
}

function restore(text: string) {
  doc.value = parseMind(text, titleOf(props.path));
  if (!findMindNode(doc.value.root, selectedId.value)) selectedId.value = doc.value.root.id;
  emitChange();
}

/** 结构改动统一走这里：先存快照，改完立刻落一次正文 */
function commit(mutate: () => void) {
  snapshot();
  mutate();
  emitChange();
}

function undo() {
  const s = undoStack.pop();
  if (!s) return;
  redoStack.push(serializeMind(doc.value));
  restore(s);
}

function redo() {
  const s = redoStack.pop();
  if (!s) return;
  undoStack.push(serializeMind(doc.value));
  restore(s);
}

/* ------------------------------- 节点操作 ------------------------------- */

function current(): MindNode {
  return findMindNode(doc.value.root, selectedId.value) ?? doc.value.root;
}

function addChild() {
  const parent = current();
  let id = "";
  commit(() => {
    const c = addMindChild(parent);
    id = c.id;
  });
  selectedId.value = id;
  startEdit(id);
}

function addSibling() {
  if (!findMindParent(doc.value.root, selectedId.value)) {
    toast("中心主题没有同级，用 Tab 往下加子主题");
    return;
  }
  let id = "";
  const from = selectedId.value;
  commit(() => {
    const s = addMindSibling(doc.value.root, from);
    if (s) id = s.id;
  });
  if (!id) return;
  selectedId.value = id;
  startEdit(id);
}

function removeSelected() {
  if (selectedId.value === doc.value.root.id) {
    toast("中心主题不能删");
    return;
  }
  const parent = findMindParent(doc.value.root, selectedId.value);
  const gone = selectedId.value;
  commit(() => {
    removeMindNode(doc.value.root, gone);
  });
  selectedId.value = parent?.id ?? doc.value.root.id;
}

function toggleCollapse(id: string) {
  const n = findMindNode(doc.value.root, id);
  if (!n || !n.children.length) return;
  commit(() => {
    if (n.collapsed) delete n.collapsed;
    else n.collapsed = true;
  });
}

function setLayout(next: MindLayout) {
  if (doc.value.layout === next) return;
  commit(() => {
    doc.value.layout = next;
  });
  nextTick(fit);
}

function setColor(i: number) {
  const n = current();
  commit(() => {
    if (n.color === i) delete n.color;
    else n.color = i;
  });
}

function foldAll() {
  commit(() => collapseAll(doc.value));
  nextTick(fit);
}

function unfoldAll() {
  commit(() => expandAll(doc.value.root));
  nextTick(fit);
}

/* ------------------------------- 文字编辑 ------------------------------- */

function startEdit(id: string) {
  const n = findMindNode(doc.value.root, id);
  if (!n) return;
  selectedId.value = id;
  editingId.value = id;
  editText.value = n.text;
  nextTick(() => {
    const el = editEl.value;
    if (!el) return;
    el.focus();
    el.select();
    autoGrow();
  });
}

function commitEdit() {
  const id = editingId.value;
  if (!id) return;
  const n = findMindNode(doc.value.root, id);
  const text = editText.value.replace(/\s+$/, "");
  editingId.value = "";
  if (!n || !text.trim() || text === n.text) return;
  commit(() => {
    n.text = text;
  });
}

function cancelEdit() {
  editingId.value = "";
}

/** 把键盘焦点交回画布：编辑结束、点完工具条之后都得回来，否则 Tab / Enter 会跑出脑图 */
function focusCanvas() {
  if (editingId.value) return;
  canvasEl.value?.focus();
}

function autoGrow() {
  const el = editEl.value;
  if (!el) return;
  el.style.height = "auto";
  el.style.height = `${Math.max(28, el.scrollHeight)}px`;
}

const editingBox = computed(() => layout.value.nodes.find((n) => n.node.id === editingId.value) ?? null);

const editStyle = computed(() => {
  const n = editingBox.value;
  if (!n) return { display: "none" };
  return {
    left: `${n.x - 3}px`,
    top: `${n.y - 3}px`,
    width: `${Math.max(170, n.w + 6)}px`,
    minHeight: `${n.h + 6}px`,
    "font-size": n.depth === 0 ? "15px" : "14px",
  };
});

/* ------------------------------- 手势 ------------------------------- */

type Drag =
  | { kind: "pan"; sx: number; sy: number; px: number; py: number }
  | { kind: "node"; id: string; sx: number; sy: number; moved: boolean };

let drag: Drag | null = null;

/** 正在拖的节点 + 跟手位移（世界坐标），让被拖的节点真的跟着指针走 */
const dragId = ref("");
const dragOffset = ref({ x: 0, y: 0 });
/** 鼠标旁的落点提示 */
const dragTip = ref<{ x: number; y: number; label: string; bad: boolean } | null>(null);

function toWorld(clientX: number, clientY: number) {
  const rect = canvasEl.value?.getBoundingClientRect();
  if (!rect) return { x: 0, y: 0 };
  return {
    x: (clientX - rect.left - pan.value.x) / zoom.value,
    y: (clientY - rect.top - pan.value.y) / zoom.value,
  };
}

/** 指针下面是哪个节点（用来判断拖拽落点） */
function hitNode(clientX: number, clientY: number, ignoreId: string): LaidNode | null {
  const p = toWorld(clientX, clientY);
  for (const n of layout.value.nodes) {
    if (n.node.id === ignoreId) continue;
    if (p.x >= n.x && p.x <= n.x + n.w && p.y >= n.y && p.y <= n.y + n.h) return n;
  }
  return null;
}

function onCanvasPointerDown(e: PointerEvent) {
  canvasEl.value?.focus();
  if (e.button !== 0 && e.button !== 1) return;
  if ((e.target as HTMLElement).closest(".mind-node, .mn-input, .mn-fold")) return;
  if (editingId.value) commitEdit();
  drag = { kind: "pan", sx: e.clientX, sy: e.clientY, px: pan.value.x, py: pan.value.y };
  canvasEl.value?.classList.add("panning");
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", onPointerUp, { once: true });
}

function onNodeDown(e: PointerEvent, n: LaidNode) {
  if (e.button !== 0) return;
  e.stopPropagation();
  canvasEl.value?.focus();
  if (editingId.value && editingId.value !== n.node.id) commitEdit();
  selectedId.value = n.node.id;
  drag = { kind: "node", id: n.node.id, sx: e.clientX, sy: e.clientY, moved: false };
  dragOffset.value = { x: 0, y: 0 };
  dragTip.value = null;
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", onPointerUp, { once: true });
}

function onPointerMove(e: PointerEvent) {
  if (!drag) return;
  if (drag.kind === "pan") {
    pan.value = { x: drag.px + (e.clientX - drag.sx), y: drag.py + (e.clientY - drag.sy) };
    return;
  }
  const dx = e.clientX - drag.sx;
  const dy = e.clientY - drag.sy;
  if (!drag.moved && Math.hypot(dx, dy) < 5) return;
  drag.moved = true;
  dragId.value = drag.id;
  dragOffset.value = { x: dx / zoom.value, y: dy / zoom.value };

  const hit = hitNode(e.clientX, e.clientY, drag.id);
  const dragged = findMindNode(doc.value.root, drag.id);
  const bad = !!hit && !!dragged && isMindDescendant(dragged, hit.node.id);
  dragOverId.value = hit && !bad ? hit.node.id : "";

  const box = canvasEl.value?.getBoundingClientRect();
  if (!hit) {
    dragTip.value = null;
  } else if (box) {
    dragTip.value = {
      x: e.clientX - box.left + 14,
      y: e.clientY - box.top + 16,
      label: bad ? "不能放到自己的子主题里" : `放到「${hit.node.text.slice(0, 12)}」下`,
      bad,
    };
  }
}

function endDrag() {
  window.removeEventListener("pointermove", onPointerMove);
  canvasEl.value?.classList.remove("panning");
  dragId.value = "";
  dragOffset.value = { x: 0, y: 0 };
  dragTip.value = null;
}

function onPointerUp() {
  const d = drag;
  endDrag();
  drag = null;
  if (!d || d.kind !== "node" || !d.moved) {
    dragOverId.value = "";
    return;
  }
  const target = dragOverId.value;
  dragOverId.value = "";
  if (!target || target === d.id) return;
  const before = serializeMind(doc.value);
  if (reparentMindNode(doc.value.root, d.id, target)) {
    undoStack.push(before);
    if (undoStack.length > 120) undoStack.shift();
    redoStack.length = 0;
    selectedId.value = d.id;
    emitChange();
  } else {
    toast("不能拖到自己的子主题下面");
  }
}

/* ------------------------------- 缩放 / 视口 ------------------------------- */

function zoomAt(clientX: number, clientY: number, factor: number) {
  const rect = canvasEl.value?.getBoundingClientRect();
  if (!rect) return;
  const next = Math.min(2.2, Math.max(0.2, zoom.value * factor));
  if (Math.abs(next - zoom.value) < 0.0001) return;
  const wx = (clientX - rect.left - pan.value.x) / zoom.value;
  const wy = (clientY - rect.top - pan.value.y) / zoom.value;
  zoom.value = next;
  pan.value = { x: clientX - rect.left - wx * next, y: clientY - rect.top - wy * next };
}

function zoomBy(factor: number) {
  const rect = canvasEl.value?.getBoundingClientRect();
  if (!rect) return;
  zoomAt(rect.left + rect.width / 2, rect.top + rect.height / 2, factor);
}

function zoomReset() {
  const rect = canvasEl.value?.getBoundingClientRect();
  if (!rect) return;
  zoomAt(rect.left + rect.width / 2, rect.top + rect.height / 2, 1 / zoom.value);
}

function fit() {
  const rect = canvasEl.value?.getBoundingClientRect();
  if (!rect || !rect.width) return;
  const l = layout.value;
  const z = Math.min(1.05, Math.max(0.2, Math.min((rect.width - 80) / l.width, (rect.height - 80) / l.height)));
  zoom.value = z;
  pan.value = { x: (rect.width - l.width * z) / 2, y: (rect.height - l.height * z) / 2 };
}

function onWheel(e: WheelEvent) {
  if (e.ctrlKey || e.metaKey) {
    zoomAt(e.clientX, e.clientY, e.deltaY < 0 ? 1.1 : 1 / 1.1);
    return;
  }
  // 普通滚轮上下移，Shift + 滚轮左右移；触控板两轴都能用
  pan.value = {
    x: pan.value.x - (e.shiftKey ? e.deltaY : e.deltaX),
    y: pan.value.y - (e.shiftKey ? 0 : e.deltaY),
  };
}

/* ------------------------------- 键盘 ------------------------------- */

function moveSel(key: string) {
  const n = current();
  const parent = findMindParent(doc.value.root, n.id);
  if (key === "ArrowLeft" && parent) {
    selectedId.value = parent.id;
    return;
  }
  if (key === "ArrowRight") {
    const kids = visibleChildren(n);
    if (kids.length) selectedId.value = kids[0].id;
    return;
  }
  if ((key === "ArrowUp" || key === "ArrowDown") && parent) {
    const sibs = visibleChildren(parent);
    const i = sibs.findIndex((s) => s.id === n.id);
    const next = sibs[i + (key === "ArrowDown" ? 1 : -1)];
    if (next) selectedId.value = next.id;
  }
}

function onKeydown(e: KeyboardEvent) {
  if (editingId.value) return;
  const k = e.key;
  const ctrl = e.ctrlKey || e.metaKey;
  if (ctrl && (k === "z" || k === "Z")) {
    e.preventDefault();
    if (e.shiftKey) redo();
    else undo();
    return;
  }
  if (ctrl && (k === "y" || k === "Y")) {
    e.preventDefault();
    redo();
    return;
  }
  if (ctrl && k === "0") {
    e.preventDefault();
    fit();
    return;
  }
  if (ctrl && (k === "=" || k === "+")) {
    e.preventDefault();
    zoomBy(1.15);
    return;
  }
  if (ctrl && k === "-") {
    e.preventDefault();
    zoomBy(1 / 1.15);
    return;
  }
  if (k === "Tab") {
    e.preventDefault();
    addChild();
    return;
  }
  if (k === "Enter") {
    e.preventDefault();
    addSibling();
    return;
  }
  if (k === "F2") {
    e.preventDefault();
    startEdit(selectedId.value);
    return;
  }
  if (k === "Delete" || k === "Backspace") {
    e.preventDefault();
    removeSelected();
    return;
  }
  if (k === " ") {
    e.preventDefault();
    toggleCollapse(selectedId.value);
    return;
  }
  if (k.startsWith("Arrow")) {
    e.preventDefault();
    moveSel(k);
  }
}

function onEditKeydown(e: KeyboardEvent) {
  e.stopPropagation();
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    const id = editingId.value;
    commitEdit();
    selectedId.value = id;
    nextTick(focusCanvas);
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    cancelEdit();
    canvasEl.value?.focus();
    return;
  }
  if (e.key === "Tab") {
    e.preventDefault();
    const id = editingId.value;
    commitEdit();
    selectedId.value = id;
    addChild();
  }
}

/* ------------------------------- 右键菜单 ------------------------------- */

type MenuRow = {
  id: string;
  label?: string;
  icon?: string;
  hint?: string;
  note?: string;
  danger?: boolean;
  disabled?: boolean;
  on?: boolean;
  divider?: boolean;
  /** 主题色那一行 */
  colors?: boolean;
};

const menu = ref<{ x: number; y: number; onNode: boolean } | null>(null);
const menuEl = ref<HTMLElement | null>(null);
const wrapEl = ref<HTMLElement | null>(null);

/** 落在节点上和落在空白处给的不是同一份菜单 */
const menuItems = computed<MenuRow[]>(() => {
  if (!menu.value) return [];
  const rootId = doc.value.root.id;
  const isRoot = selectedId.value === rootId;

  if (!menu.value.onNode) {
    return [
      { id: "child", label: "添加子主题", icon: "plus", hint: "Tab", disabled: !selectedNode.value },
      { id: "sibling", label: "添加同级主题", icon: "arrowRight", hint: "Enter", disabled: !selectedNode.value || isRoot },
      { id: "sep1", divider: true },
      { id: "foldAll", label: "折叠全部", icon: "collapseAll" },
      { id: "unfoldAll", label: "全部展开", icon: "expandAll" },
      { id: "sep2", divider: true },
      { id: "layoutRight", label: "全部向右展开", icon: "arrowRight", on: doc.value.layout === "right" },
      { id: "layoutBoth", label: "中心主题左右分列", icon: "mindmap", on: doc.value.layout === "both" },
      { id: "sep3", divider: true },
      { id: "fit", label: "适应窗口", icon: "grid", hint: "Ctrl+0" },
      { id: "export", label: "导出为图片", icon: "export" },
    ];
  }

  const n = selectedNode.value;
  const rows: MenuRow[] = [
    { id: "edit", label: "编辑文字", icon: "pen", hint: "F2" },
    { id: "child", label: "添加子主题", icon: "plus", hint: "Tab" },
    {
      id: "sibling",
      label: "添加同级主题",
      icon: "arrowRight",
      hint: "Enter",
      disabled: isRoot,
      note: isRoot ? "中心主题没有同级" : "",
    },
    { id: "sep1", divider: true },
  ];
  if (n?.children.length) {
    rows.push({
      id: "fold",
      label: n.collapsed ? "展开子主题" : "折叠子主题",
      icon: n.collapsed ? "expandAll" : "collapseAll",
    });
  }
  rows.push({ id: "colors", colors: true });
  rows.push({ id: "sep2", divider: true });
  rows.push({
    id: "delete",
    label: "删除主题",
    icon: "trash",
    hint: "Delete",
    danger: true,
    disabled: isRoot,
    note: isRoot ? "中心主题不能删" : "",
  });
  return rows;
});

function openMenu(e: MouseEvent, id: string) {
  e.preventDefault();
  e.stopPropagation();
  const box = wrapEl.value?.getBoundingClientRect();
  if (!box) return;
  if (editingId.value) commitEdit();
  if (id) selectedId.value = id;
  canvasEl.value?.focus();
  menu.value = { x: e.clientX - box.left, y: e.clientY - box.top, onNode: !!id };
  nextTick(placeMenu);
}

/** 贴着鼠标弹，但不许出画布 */
function placeMenu() {
  const el = menuEl.value;
  const box = wrapEl.value;
  const m = menu.value;
  if (!el || !box || !m) return;
  const x = Math.min(Math.max(m.x, 8), Math.max(8, box.clientWidth - el.offsetWidth - 8));
  const y = Math.min(Math.max(m.y, 8), Math.max(8, box.clientHeight - el.offsetHeight - 8));
  if (x !== m.x || y !== m.y) menu.value = { ...m, x, y };
}

function closeMenu() {
  menu.value = null;
}

function onMenuAway(e: PointerEvent) {
  if (!menu.value) return;
  const t = e.target as Node | null;
  if (t && menuEl.value?.contains(t)) return;
  closeMenu();
}

function onMenuKey(e: KeyboardEvent) {
  if (!menu.value || e.key !== "Escape") return;
  e.stopPropagation();
  closeMenu();
}

function actMenu(id: string) {
  closeMenu();
  switch (id) {
    case "edit":
      startEdit(selectedId.value);
      break;
    case "child":
      addChild();
      break;
    case "sibling":
      addSibling();
      break;
    case "fold":
      toggleCollapse(selectedId.value);
      break;
    case "foldAll":
      foldAll();
      break;
    case "unfoldAll":
      unfoldAll();
      break;
    case "layoutRight":
      setLayout("right");
      break;
    case "layoutBoth":
      setLayout("both");
      break;
    case "fit":
      fit();
      break;
    case "export":
      void exportPng();
      break;
    case "delete":
      removeSelected();
      break;
  }
}

function pickColor(i: number) {
  closeMenu();
  setColor(i);
}

/* ------------------------------- 导出 PNG ------------------------------- */

function withAlpha(hex: string, a: number) {
  const h = hex.replace("#", "");
  const r = parseInt(h.slice(0, 2), 16);
  const g = parseInt(h.slice(2, 4), 16);
  const b = parseInt(h.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

function drawExportNode(ctx: CanvasRenderingContext2D, n: LaidNode) {
  ctx.beginPath();
  roundRect(ctx, n.x, n.y, n.w, n.h, n.depth === 0 ? 14 : 9);
  if (n.depth === 0) {
    const g = ctx.createLinearGradient(n.x, n.y, n.x + n.w, n.y + n.h);
    g.addColorStop(0, "#7a6bf0");
    g.addColorStop(1, "#5446d2");
    ctx.fillStyle = g;
    ctx.fill();
  } else if (n.depth === 1) {
    ctx.fillStyle = n.color;
    ctx.fill();
  } else {
    ctx.fillStyle = "#ffffff";
    ctx.fill();
    ctx.strokeStyle = withAlpha(n.color, 0.34);
    ctx.lineWidth = 1.4;
    ctx.stroke();
  }
  ctx.font = n.depth === 0 ? `600 15px ${EXPO_FONT}` : `500 14px ${EXPO_FONT}`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillStyle = n.depth <= 1 ? "#ffffff" : "#26232f";
  const lineH = n.depth === 0 ? 23 : 21;
  const startY = n.y + (n.h - n.lines.length * lineH) / 2 + lineH / 2;
  n.lines.forEach((line, i) => ctx.fillText(line, n.x + n.w / 2, startY + i * lineH));
}

async function exportPng() {
  const name = titleOf(props.path) || "脑图";
  let target: string | null = null;
  try {
    target = await save({
      title: "导出脑图",
      defaultPath: `${name}.png`,
      filters: [{ name: "PNG 图片", extensions: ["png"] }],
    });
  } catch (e) {
    toast(`导出失败：${e}`);
    return;
  }
  if (!target) return;

  const l = layout.value;
  const scale = 2;
  const pad = 30;
  const cv = document.createElement("canvas");
  cv.width = Math.ceil((l.width + pad * 2) * scale);
  cv.height = Math.ceil((l.height + pad * 2) * scale);
  const ctx = cv.getContext("2d");
  if (!ctx) return;
  ctx.scale(scale, scale);
  ctx.translate(pad, pad);
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(-pad, -pad, l.width + pad * 2, l.height + pad * 2);

  ctx.lineCap = "round";
  for (const link of l.links) {
    const { from, to } = link;
    const rightward = to.x >= from.x;
    const x1 = rightward ? from.x + from.w : from.x;
    const x2 = rightward ? to.x : to.x + to.w;
    const y1 = from.y + from.h / 2;
    const y2 = to.y + to.h / 2;
    const dx = Math.max(18, Math.abs(x2 - x1) * 0.45);
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.bezierCurveTo(rightward ? x1 + dx : x1 - dx, y1, rightward ? x2 - dx : x2 + dx, y2, x2, y2);
    ctx.strokeStyle = withAlpha(to.color, 0.55);
    ctx.lineWidth = to.depth <= 1 ? 2.4 : 1.8;
    ctx.stroke();
  }
  for (const n of l.nodes) drawExportNode(ctx, n);

  try {
    await api.writeBinaryFile(target, cv.toDataURL("image/png"));
    toast("脑图已导出为图片");
  } catch (e) {
    toast(`写入失败：${e}`);
  }
}

/* ------------------------------- 生命周期 ------------------------------- */

let ro: ResizeObserver | null = null;
let firstFit = true;

onMounted(() => {
  nextTick(fit);
  window.addEventListener("pointerdown", onMenuAway, true);
  window.addEventListener("keydown", onMenuKey, true);
  window.addEventListener("scroll", closeMenu, true);
  window.addEventListener("resize", closeMenu);
  window.addEventListener("blur", closeMenu);
  if (canvasEl.value) {
    ro = new ResizeObserver(() => {
      // 第一次进来按内容撑满；之后跟随面板宽度，但不打断用户自己的缩放
      if (firstFit) {
        firstFit = false;
        fit();
      }
    });
    ro.observe(canvasEl.value);
  }
});

onBeforeUnmount(() => {
  ro?.disconnect();
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerdown", onMenuAway, true);
  window.removeEventListener("keydown", onMenuKey, true);
  window.removeEventListener("scroll", closeMenu, true);
  window.removeEventListener("resize", closeMenu);
  window.removeEventListener("blur", closeMenu);
});
</script>

<template>
  <div ref="wrapEl" class="mind-wrap">
    <div class="mind-bar" @click="focusCanvas">
      <div class="mb-title">
        <Icon name="mindmap" size="sm" />
        <span>脑图</span>
        <i>{{ nodeCount }} 个主题</i>
      </div>
      <span class="mb-sep"></span>
      <button class="mb-btn" title="添加子主题（Tab）" @click="addChild">
        <Icon name="plus" size="sm" />子主题
      </button>
      <button class="mb-btn" title="添加同级主题（Enter）" @click="addSibling">
        <Icon name="arrowRight" size="sm" />同级
      </button>
      <button class="mb-btn danger" title="删除选中主题（Delete）" @click="removeSelected">
        <Icon name="trash" size="sm" />
      </button>
      <span class="mb-sep"></span>
      <div class="mb-seg">
        <button :class="{ on: doc.layout === 'right' }" title="全部向右展开" @click="setLayout('right')">右向</button>
        <button :class="{ on: doc.layout === 'both' }" title="中心主题居中，左右分列" @click="setLayout('both')">左右</button>
      </div>
      <span class="mb-sep"></span>
      <button class="mb-icon" title="折叠全部" @click="foldAll"><Icon name="collapseAll" size="sm" /></button>
      <button class="mb-icon" title="展开全部" @click="unfoldAll"><Icon name="expandAll" size="sm" /></button>
      <span class="mb-sep"></span>
      <div class="mb-colors">
        <button
          v-for="(c, i) in MIND_PALETTE"
          :key="c"
          class="mb-color"
          :class="{ on: selectedNode?.color === i }"
          :style="{ background: c }"
          :title="`第 ${i + 1} 号主题色`"
          @click="setColor(i)"
        ></button>
      </div>
      <div class="spacer"></div>
      <button class="mb-icon" title="缩小（Ctrl -）" @click="zoomBy(1 / 1.15)"><Icon name="min" size="sm" /></button>
      <button class="mb-zoom" title="回到 100%" @click="zoomReset">{{ Math.round(zoom * 100) }}%</button>
      <button class="mb-icon" title="放大（Ctrl +）" @click="zoomBy(1.15)"><Icon name="max" size="sm" /></button>
      <button class="mb-btn" title="适应窗口（Ctrl 0）" @click="fit"><Icon name="grid" size="sm" />适应</button>
      <span class="mb-sep"></span>
      <button class="mb-btn" title="导出为 PNG 图片" @click="exportPng">
        <Icon name="export" size="sm" />导出图片
      </button>
    </div>

    <div
      ref="canvasEl"
      class="mind-canvas"
      tabindex="0"
      @pointerdown="onCanvasPointerDown"
      @wheel.prevent="onWheel"
      @keydown="onKeydown"
      @contextmenu.prevent="openMenu($event, '')"
    >
      <div class="mind-world" :style="worldStyle">
        <svg
          class="mind-links"
          :width="layout.width"
          :height="layout.height"
          :viewBox="`0 0 ${layout.width} ${layout.height}`"
        >
          <path
            v-for="l in layout.links"
            :key="l.id"
            :d="l.path"
            :stroke="l.to.color"
            :stroke-width="l.to.depth <= 1 ? 2.4 : 1.8"
            fill="none"
            stroke-linecap="round"
            :opacity="0.55"
          />
        </svg>

        <div
          v-for="n in layout.nodes"
          :key="n.node.id"
          class="mind-node"
          :class="{
            root: n.depth === 0,
            lv1: n.depth === 1,
            sel: n.node.id === selectedId,
            over: n.node.id === dragOverId,
            dragging: n.node.id === dragId,
            editing: n.node.id === editingId,
            left: n.side === 'left',
          }"
          :style="{
            left: `${n.x}px`,
            top: `${n.y}px`,
            width: `${n.w}px`,
            height: `${n.h}px`,
            '--c': n.color,
            transform: n.node.id === dragId ? `translate(${dragOffset.x}px, ${dragOffset.y}px)` : undefined,
          }"
          @pointerdown="onNodeDown($event, n)"
          @contextmenu.prevent.stop="openMenu($event, n.node.id)"
          @dblclick.stop="startEdit(n.node.id)"
        >
          <span
            class="mn-text"
            :style="{ lineHeight: n.depth === 0 ? '23px' : '21px', fontSize: n.depth === 0 ? '15px' : '14px' }"
            >{{ n.node.text || " " }}</span
          >
          <button
            v-if="n.node.children.length"
            class="mn-fold"
            :title="n.node.collapsed ? `展开 ${n.node.children.length} 个子主题` : '折叠子主题'"
            @pointerdown.stop
            @click.stop="toggleCollapse(n.node.id)"
          >
            {{ n.node.collapsed ? n.node.children.length : "−" }}
          </button>
        </div>

        <textarea
          v-if="editingId"
          ref="editEl"
          v-model="editText"
          class="mn-input"
          :style="editStyle"
          spellcheck="false"
          rows="1"
          @keydown="onEditKeydown"
          @blur="commitEdit"
          @input="autoGrow"
        ></textarea>
      </div>

      <div v-if="nodeCount === 1" class="mind-hint">
        <b>从这里开始</b>
        <span>按 <kbd>Tab</kbd> 加子主题 · 双击中心主题改名 · 拖动主题换父级</span>
        <i>加上第一个子主题后这张提示就不再出现</i>
      </div>

      <div
        v-if="dragTip"
        class="mind-drag-tip"
        :class="{ bad: dragTip.bad }"
        :style="{ left: `${dragTip.x}px`, top: `${dragTip.y}px` }"
      >
        {{ dragTip.label }}
      </div>
    </div>

    <div
      v-if="menu"
      ref="menuEl"
      class="ctx-menu mn-menu"
      :style="{ left: `${menu.x}px`, top: `${menu.y}px` }"
      @contextmenu.prevent
      @pointerdown.stop
      >
        <template v-for="(it, i) in menuItems" :key="it.divider ? `sep-${i}` : it.id">
          <div v-if="it.divider" class="sep" />
          <div v-else-if="it.colors" class="mn-colors">
            <span class="cap">主题色</span>
            <button
              v-for="(c, ci) in MIND_PALETTE"
              :key="c"
              class="mn-dot"
              :class="{ on: selectedNode?.color === ci }"
              :style="{ background: c }"
              :title="`第 ${ci + 1} 号主题色`"
              @click="pickColor(ci)"
            ></button>
          </div>
          <button
            v-else
            class="mi"
            :class="{ danger: it.danger, on: it.on }"
            :disabled="it.disabled"
            @click="actMenu(it.id)"
          >
            <Icon :name="it.icon || 'file'" />
            <span class="lb">{{ it.label }}</span>
            <em v-if="it.hint">{{ it.hint }}</em>
            <em v-else-if="it.note">{{ it.note }}</em>
            <Icon v-if="it.on" name="check" class="ck" />
          </button>
        </template>
      </div>
  </div>
</template>
