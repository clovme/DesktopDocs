<script setup lang="ts">
// 截图覆盖层：一块屏一个窗口，背景是抓好的冻结帧。
// 两个阶段：select（框选 / 单击窗口）→ annotate（标注 + 交付）。
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { save } from "@tauri-apps/plugin-dialog";
import {
  shotCancel,
  shotCommit,
  shotInfo,
  shotReady,
  shotWindowAt,
  type ShotMonitor,
} from "./api";

type ToolId = "rect" | "ellipse" | "arrow" | "pen" | "highlight" | "mosaic" | "text" | "number" | "note";
type Stage = "select" | "annotate";

interface Pt {
  x: number;
  y: number;
}
interface Op {
  tool: ToolId;
  color: string;
  width: number;
  /** 画布物理像素坐标（相对选区左上角） */
  pts: Pt[];
  text?: string;
  n?: number;
}

const label = getCurrentWindow().label;

const mon = shallowRef<ShotMonitor | null>(null);
const stage = ref<Stage>("select");
const bgUrl = ref("");
const bgImg = shallowRef<HTMLImageElement | null>(null);
const defaultAction = ref("copy");
const errMsg = ref("");
const busy = ref(false);

const scale = computed(() => mon.value?.scale ?? 1);
const viewW = ref(window.innerWidth);
const viewH = ref(window.innerHeight);

/* ------------------------------ 选区 ------------------------------ */

const sel = reactive({ x: 0, y: 0, w: 0, h: 0 });
const hasSel = computed(() => sel.w >= 8 && sel.h >= 8);
const hover = ref<{ x: number; y: number; w: number; h: number; title: string } | null>(null);
// 按下鼠标那一刻光标下的窗口，用来实现「单击整窗选中」
let hoverAtDown: { x: number; y: number; w: number; h: number; title: string } | null = null;
const dragging = ref(false);

type Drag =
  | { kind: "new"; start: Pt; origin: { x: number; y: number; w: number; h: number } }
  | { kind: "move"; start: Pt; origin: { x: number; y: number; w: number; h: number } }
  | { kind: "resize"; corner: string; origin: { x: number; y: number; w: number; h: number } };
let drag: Drag | null = null;

const HANDLE = 9;

function clamp(v: number, min: number, max: number) {
  return Math.min(max, Math.max(min, v));
}

function localPt(e: PointerEvent): Pt {
  return { x: clamp(e.clientX, 0, viewW.value), y: clamp(e.clientY, 0, viewH.value) };
}

function insideSel(p: Pt) {
  return p.x >= sel.x && p.x <= sel.x + sel.w && p.y >= sel.y && p.y <= sel.y + sel.h;
}

function hitHandle(p: Pt): string | null {
  if (!hasSel.value) return null;
  const { x, y, w, h } = sel;
  // 先判四角，保证角点优先于边中点
  const corners: Array<[string, number, number]> = [
    ["nw", x, y],
    ["ne", x + w, y],
    ["sw", x, y + h],
    ["se", x + w, y + h],
  ];
  for (const [id, cx, cy] of corners) {
    if (Math.abs(p.x - cx) <= HANDLE && Math.abs(p.y - cy) <= HANDLE) return id;
  }
  const sides: Array<[string, number, number]> = [
    ["n", x + w / 2, y],
    ["e", x + w, y + h / 2],
    ["s", x + w / 2, y + h],
    ["w", x, y + h / 2],
  ];
  for (const [id, sx, sy] of sides) {
    if (Math.abs(p.x - sx) <= HANDLE && Math.abs(p.y - sy) <= HANDLE) return id;
  }
  return null;
}

function onRootDown(e: PointerEvent) {
  if (e.button !== 0) return;
  // 框选阶段，或标注阶段还没落笔（还能调整选区）时才处理
  if (stage.value !== "select" && !canAdjust.value) return;
  const p = localPt(e);
  const corner = hitHandle(p);
  if (corner) {
    drag = { kind: "resize", corner, origin: { ...sel } };
  } else if (stage.value === "annotate") {
    // 还没落笔：在选区外按下 = 重新框选，直接回到框选阶段
    stage.value = "select";
    drag = { kind: "new", start: p, origin: { ...sel } };
    sel.x = p.x;
    sel.y = p.y;
    sel.w = 0;
    sel.h = 0;
    hoverAtDown = hover.value;
    hover.value = null;
  } else if (hasSel.value && insideSel(p)) {
    drag = { kind: "move", start: p, origin: { ...sel } };
  } else {
    drag = { kind: "new", start: p, origin: { ...sel } };
    sel.x = p.x;
    sel.y = p.y;
    sel.w = 0;
    sel.h = 0;
    // 记下按下这一刻的悬停窗口：拖拽过程中要把高亮收起来，
    // 但「只点一下 = 选中整个窗口」还得靠它
    hoverAtDown = hover.value;
    hover.value = null;
  }
  dragging.value = true;
  (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
}

let lastProbe = 0;
let probeSeq = 0;

async function probe(p: Pt) {
  const m = mon.value;
  if (!m) return;
  const now = performance.now();
  if (now - lastProbe < 45) return;
  lastProbe = now;
  const seq = ++probeSeq;
  try {
    const hit = await shotWindowAt(
      Math.round(m.x + p.x * scale.value),
      Math.round(m.y + p.y * scale.value),
    );
    if (seq !== probeSeq) return; // 慢响应别覆盖新的
    const s = scale.value;
    hover.value = hit
      ? {
          x: (hit.x - m.x) / s,
          y: (hit.y - m.y) / s,
          w: hit.w / s,
          h: hit.h / s,
          title: hit.title,
        }
      : null;
  } catch {
    hover.value = null;
  }
}

function onRootMove(e: PointerEvent) {
  if (stage.value !== "select" && !canAdjust.value) return;
  const p = localPt(e);
  if (!drag) {
    if (stage.value === "select") void probe(p);
    return;
  }
  if (drag.kind === "new") {
    const s = drag.start;
    sel.x = Math.min(s.x, p.x);
    sel.y = Math.min(s.y, p.y);
    sel.w = Math.abs(p.x - s.x);
    sel.h = Math.abs(p.y - s.y);
  } else if (drag.kind === "move") {
    const o = drag.origin;
    sel.x = clamp(o.x + (p.x - drag.start.x), 0, viewW.value - o.w);
    sel.y = clamp(o.y + (p.y - drag.start.y), 0, viewH.value - o.h);
  } else {
    const o = drag.origin;
    let left = o.x;
    let top = o.y;
    let right = o.x + o.w;
    let bottom = o.y + o.h;
    if (drag.corner.includes("w")) left = p.x;
    if (drag.corner.includes("e")) right = p.x;
    if (drag.corner.includes("n")) top = p.y;
    if (drag.corner.includes("s")) bottom = p.y;
    left = clamp(left, 0, viewW.value);
    right = clamp(right, 0, viewW.value);
    top = clamp(top, 0, viewH.value);
    bottom = clamp(bottom, 0, viewH.value);
    sel.x = Math.min(left, right);
    sel.y = Math.min(top, bottom);
    sel.w = Math.abs(right - left);
    sel.h = Math.abs(bottom - top);
  }
}

function onRootUp(e: PointerEvent) {
  if (stage.value !== "select" && !canAdjust.value) return;
  (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
  const wasNew = drag?.kind === "new";
  const adjusted = !!drag;
  drag = null;
  dragging.value = false;
  if (wasNew && !hasSel.value) {
    // 只是点了一下：有窗口就整窗选中，否则当取消这一笔
    const h = hoverAtDown;
    if (h) {
      sel.x = h.x;
      sel.y = h.y;
      sel.w = h.w;
      sel.h = h.h;
    } else {
      sel.w = 0;
      sel.h = 0;
    }
  }
  hoverAtDown = null;
  // 标注阶段调过选区大小，画布要按新尺寸重开
  if (adjusted && stage.value === "annotate") void initCanvas();
}

/**
 * 双击 = 收工。和微信截图一致：框完（或点中整窗）再双击选区内部，
 * 就按默认去向直接交付，不用再去够 Enter 或底部按钮。
 * 工具条、输入框上的双击是在操作控件，不能当成收工。
 */
function onRootDblClick(e: MouseEvent) {
  if (busy.value || editing.open) return;
  const el = e.target as HTMLElement | null;
  if (el?.closest("button, input, textarea, .bar")) return;
  // 编号是「点一下就落一个」，双击本来就是要连放两个号，别抢它的活
  if (stage.value === "annotate" && tool.value === "number") return;
  if (!hasSel.value) return;
  if (!insideSel({ x: e.clientX, y: e.clientY })) return;
  void done();
}

/* ------------------------------ 标注 ------------------------------ */

const TOOLS: Array<{ id: ToolId; name: string; svg: string }> = [
  { id: "rect", name: "矩形", svg: '<rect x="4.2" y="5.6" width="15.6" height="12.8" rx="2.2"/>' },
  { id: "ellipse", name: "椭圆", svg: '<ellipse cx="12" cy="12" rx="8" ry="6.4"/>' },
  { id: "arrow", name: "箭头", svg: '<path d="M4.5 18.5 19 6"/><path d="M12.6 5.6H19.4v6.8"/>' },
  { id: "pen", name: "画笔", svg: '<path d="M4 19.6c3.6-.6 4.6-6.2 7.6-9s5.4-4.6 8.4-5.4"/>' },
  {
    id: "highlight",
    name: "高亮",
    svg: '<path d="M4.4 20h6.2"/><path d="M9.2 16.2 16.6 5.4l4 3.2-7.4 10.8z" fill="currentColor" fill-opacity=".28"/>',
  },
  {
    id: "mosaic",
    name: "马赛克",
    // 九宫格里深浅交错的小方块，看起来像被像素化的一块区域
    svg: '<g stroke="none" fill="currentColor"><rect x="4" y="4" width="4.6" height="4.6" rx="1" fill-opacity=".92"/><rect x="9.7" y="4" width="4.6" height="4.6" rx="1" fill-opacity=".34"/><rect x="15.4" y="4" width="4.6" height="4.6" rx="1" fill-opacity=".92"/><rect x="4" y="9.7" width="4.6" height="4.6" rx="1" fill-opacity=".34"/><rect x="9.7" y="9.7" width="4.6" height="4.6" rx="1" fill-opacity=".92"/><rect x="15.4" y="9.7" width="4.6" height="4.6" rx="1" fill-opacity=".34"/><rect x="4" y="15.4" width="4.6" height="4.6" rx="1" fill-opacity=".92"/><rect x="9.7" y="15.4" width="4.6" height="4.6" rx="1" fill-opacity=".34"/><rect x="15.4" y="15.4" width="4.6" height="4.6" rx="1" fill-opacity=".92"/></g>',
  },
  { id: "text", name: "文字", svg: '<path d="M5 6.4h14"/><path d="M12 6.4v13.2"/>' },
  { id: "number", name: "编号", svg: '<circle cx="12" cy="12" r="7.6"/><path d="M10.4 10.2 12 9v6.4"/>' },
  { id: "note", name: "便签", svg: '<path d="M5 4.6h14v10.6l-4.4 4.4H5z"/><path d="M14.6 19.6v-4.4h4.4"/>' },
];

const COLORS = [
  { name: "红", value: "#e5484d" },
  { name: "橙", value: "#f76b15" },
  { name: "黄", value: "#f2c81f" },
  { name: "绿", value: "#2fa36b" },
  { name: "蓝", value: "#3b82f6" },
  { name: "白", value: "#ffffff" },
  { name: "黑", value: "#16161c" },
];

/** 画笔 / 图形线条粗细：dot 是按钮里示意圆点的大小 */
const WIDTHS = [
  { name: "细", value: 2, dot: 5 },
  { name: "中", value: 3, dot: 7 },
  { name: "粗", value: 5, dot: 10 },
  { name: "特粗", value: 8, dot: 14 },
];

const tool = ref<ToolId | null>(null);
const toolColor = ref(COLORS[0].value);
const lineWidth = ref(3);

/* ---------- 工具分组：形状 / 线条放进下拉，其余工具直接显示 ---------- */

const SHAPE_TOOLS = TOOLS.filter((t) => t.id === "rect" || t.id === "ellipse");
const STROKE_TOOLS = TOOLS.filter((t) => t.id === "arrow" || t.id === "pen" || t.id === "highlight");
const PLAIN_TOOLS = TOOLS.filter((t) => !SHAPE_TOOLS.includes(t) && !STROKE_TOOLS.includes(t));

type MenuId = "shape" | "stroke";
const openMenu = ref<MenuId | "">("");

const isShape = computed(() => SHAPE_TOOLS.some((t) => t.id === tool.value));
const isStroke = computed(() => STROKE_TOOLS.some((t) => t.id === tool.value));
/** 左侧图标按钮当前代表的工具：没选中本组工具时默认取第一个 */
const shapePickTool = computed(() => SHAPE_TOOLS.find((t) => t.id === tool.value) ?? SHAPE_TOOLS[0]);
const strokePickTool = computed(() => STROKE_TOOLS.find((t) => t.id === tool.value) ?? STROKE_TOOLS[0]);

/** 哪些工具需要显示大小 / 颜色 */
const WIDTH_TOOLS: ToolId[] = ["rect", "ellipse", "arrow", "pen", "highlight"];
const COLOR_TOOLS: ToolId[] = [...WIDTH_TOOLS, "text", "number", "note"];
const showWidth = computed(() => !!tool.value && WIDTH_TOOLS.includes(tool.value));
const showColor = computed(() => !!tool.value && COLOR_TOOLS.includes(tool.value));
const hasProps = computed(() => showWidth.value || showColor.value);

function toggleMenu(m: MenuId) {
  openMenu.value = openMenu.value === m ? "" : m;
}

function closeMenus() {
  openMenu.value = "";
}

function commitTool(next: ToolId | null) {
  tool.value = next;
  openMenu.value = "";
  // 还在框选阶段就直接展开标注层，不用再点一次「标注」
  if (next && stage.value === "select") void toAnnotate();
}

/** 左侧图标按钮：点一次选中，再点一次取消 */
function toggleTool(id: ToolId) {
  if (tool.value === id) {
    // 已经选中但选区还没落笔（例如刚重选过）：再点一次是进入标注，而不是取消
    if (stage.value === "select") {
      commitTool(id);
      return;
    }
    commitTool(null);
    return;
  }
  commitTool(id);
}

/** 下拉里的选项：只负责选择，点已经选中的也保持选中 */
function selectTool(id: ToolId) {
  commitTool(id);
}

function setColor(v: string) {
  toolColor.value = v;
}

function setWidth(v: number) {
  lineWidth.value = v;
}

const cv = ref<HTMLCanvasElement | null>(null);
let ctx: CanvasRenderingContext2D | null = null;
const ops = reactive<Op[]>([]);
const redoStack: Op[] = [];
let draft: Op | null = null;
let drawing = ref(false);
let raf = 0;

const editing = reactive({ open: false, x: 0, y: 0, text: "", kind: "text" as "text" | "note" });

/** 选区还没真正落笔时可以继续调大小、移动或重选；落笔后就固定 */
const canAdjust = computed(
  () => stage.value === "annotate" && ops.length === 0 && !drawing.value && !editing.open,
);
const editorEl = ref<HTMLTextAreaElement | null>(null);
let editorFocusRetry = 0;

function rr(c: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rad = Math.max(0, Math.min(r, Math.min(w, h) / 2));
  c.beginPath();
  c.moveTo(x + rad, y);
  c.lineTo(x + w - rad, y);
  c.arcTo(x + w, y, x + w, y + rad, rad);
  c.lineTo(x + w, y + h - rad);
  c.arcTo(x + w, y + h, x + w - rad, y + h, rad);
  c.lineTo(x + rad, y + h);
  c.arcTo(x, y + h, x, y + h - rad, rad);
  c.lineTo(x, y + rad);
  c.arcTo(x, y, x + rad, y, rad);
  c.closePath();
}

function norm(a: Pt, b: Pt) {
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    w: Math.abs(a.x - b.x),
    h: Math.abs(a.y - b.y),
  };
}

function wrapText(c: CanvasRenderingContext2D, text: string, maxW: number): string[] {
  const lines: string[] = [];
  for (const raw of text.split("\n")) {
    let line = "";
    for (const ch of raw) {
      if (line && c.measureText(line + ch).width > maxW) {
        lines.push(line);
        line = ch;
      } else {
        line += ch;
      }
    }
    lines.push(line);
  }
  return lines;
}

function drawOp(
  c: CanvasRenderingContext2D,
  op: Op,
  img: HTMLImageElement | null,
  ox: number,
  oy: number,
) {
  const s = scale.value;
  const p0 = op.pts[0];
  const p1 = op.pts[op.pts.length - 1];
  if (!p0 || !p1) return;
  c.save();
  c.lineCap = "round";
  c.lineJoin = "round";
  c.lineWidth = Math.max(1, op.width * s);
  c.strokeStyle = op.color;
  c.fillStyle = op.color;

  switch (op.tool) {
    case "rect": {
      const r = norm(p0, p1);
      rr(c, r.x, r.y, r.w, r.h, 4 * s);
      c.stroke();
      break;
    }
    case "ellipse": {
      const r = norm(p0, p1);
      c.beginPath();
      c.ellipse(r.x + r.w / 2, r.y + r.h / 2, r.w / 2, r.h / 2, 0, 0, Math.PI * 2);
      c.stroke();
      break;
    }
    case "arrow": {
      const ang = Math.atan2(p1.y - p0.y, p1.x - p0.x);
      const len = Math.hypot(p1.x - p0.x, p1.y - p0.y);
      const head = Math.max(9 * s, op.width * s * 3.6);
      // 箭头比整条线还长时按线长收一收，避免只剩一个头
      const h = Math.min(head, len);
      const baseX = p1.x - h * Math.cos(ang);
      const baseY = p1.y - h * Math.sin(ang);
      // 线只画到箭头根部：圆头笔帽会自然补进三角里，
      // 但不会一路怼到箭尖、从箭头前面冒出来
      c.beginPath();
      c.moveTo(p0.x, p0.y);
      c.lineTo(baseX, baseY);
      c.stroke();
      const half = h * Math.sin(0.42);
      const nx = -Math.sin(ang) * half;
      const ny = Math.cos(ang) * half;
      c.beginPath();
      c.moveTo(p1.x, p1.y);
      c.lineTo(baseX + nx, baseY + ny);
      c.lineTo(baseX - nx, baseY - ny);
      c.closePath();
      c.fill();
      break;
    }
    case "pen": {
      c.beginPath();
      c.moveTo(op.pts[0].x, op.pts[0].y);
      for (let i = 1; i < op.pts.length; i++) c.lineTo(op.pts[i].x, op.pts[i].y);
      c.stroke();
      break;
    }
    case "highlight": {
      c.save();
      c.globalAlpha = 0.34;
      c.lineWidth = Math.max(6 * s, op.width * s * 4);
      c.beginPath();
      c.moveTo(op.pts[0].x, op.pts[0].y);
      for (let i = 1; i < op.pts.length; i++) c.lineTo(op.pts[i].x, op.pts[i].y);
      c.stroke();
      c.restore();
      break;
    }
    case "mosaic": {
      if (!img) break;
      const r = norm(p0, p1);
      if (r.w < 2 || r.h < 2) break;
      const block = Math.max(4, 9 * s);
      const tw = Math.max(1, Math.round(r.w / block));
      const th = Math.max(1, Math.round(r.h / block));
      const tmp = document.createElement("canvas");
      tmp.width = tw;
      tmp.height = th;
      const tc = tmp.getContext("2d");
      if (!tc) break;
      tc.imageSmoothingEnabled = true;
      tc.drawImage(img, ox + r.x, oy + r.y, r.w, r.h, 0, 0, tw, th);
      c.imageSmoothingEnabled = false;
      c.drawImage(tmp, 0, 0, tw, th, r.x, r.y, r.w, r.h);
      c.imageSmoothingEnabled = true;
      break;
    }
    case "text": {
      const size = 17 * s;
      c.font = `600 ${size}px "Microsoft YaHei UI", "Microsoft YaHei", sans-serif`;
      c.textBaseline = "top";
      c.lineWidth = Math.max(2, 3.4 * s);
      c.strokeStyle = "rgba(0,0,0,.62)";
      c.strokeText(op.text ?? "", p0.x, p0.y);
      c.fillStyle = op.color;
      c.fillText(op.text ?? "", p0.x, p0.y);
      break;
    }
    case "note": {
      const pad = 9 * s;
      const size = 14.5 * s;
      const lineH = size * 1.5;
      c.font = `500 ${size}px "Microsoft YaHei UI", "Microsoft YaHei", sans-serif`;
      c.textBaseline = "top";
      const maxW = 230 * s;
      const lines = wrapText(c, op.text ?? "", maxW);
      const textW = Math.max(...lines.map((l) => c.measureText(l).width), 40 * s);
      const w = textW + pad * 2;
      const h = lines.length * lineH + pad * 2;
      rr(c, p0.x, p0.y, w, h, 5 * s);
      c.fillStyle = "rgba(18,18,24,.9)";
      c.fill();
      c.strokeStyle = "rgba(255,255,255,.18)";
      c.lineWidth = Math.max(1, s);
      c.stroke();
      c.fillStyle = "#ffffff";
      lines.forEach((line, i) => c.fillText(line, p0.x + pad, p0.y + pad + i * lineH));
      break;
    }
    case "number": {
      const r = 13 * s;
      c.beginPath();
      c.arc(p0.x, p0.y, r, 0, Math.PI * 2);
      c.fillStyle = op.color;
      c.fill();
      c.strokeStyle = "rgba(255,255,255,.7)";
      c.lineWidth = Math.max(1, 1.5 * s);
      c.stroke();
      c.fillStyle = "#ffffff";
      c.font = `700 ${15 * s}px "Microsoft YaHei UI", "Microsoft YaHei", sans-serif`;
      c.textAlign = "center";
      c.textBaseline = "middle";
      c.fillText(String(op.n ?? 1), p0.x, p0.y + 0.5 * s);
      c.textAlign = "start";
      break;
    }
  }
  c.restore();
}

function paint() {
  const el = cv.value;
  if (!el || !ctx) return;
  ctx.clearRect(0, 0, el.width, el.height);
  const img = bgImg.value;
  const ox = Math.round(sel.x * scale.value);
  const oy = Math.round(sel.y * scale.value);
  for (const op of ops) drawOp(ctx, op, img, ox, oy);
  if (draft) drawOp(ctx, draft, img, ox, oy);
}

function redraw() {
  if (raf) return;
  raf = requestAnimationFrame(() => {
    raf = 0;
    paint();
  });
}

async function initCanvas() {
  await nextTick();
  const el = cv.value;
  if (!el) return;
  el.width = Math.max(1, Math.round(sel.w * scale.value));
  el.height = Math.max(1, Math.round(sel.h * scale.value));
  el.style.width = `${sel.w}px`;
  el.style.height = `${sel.h}px`;
  ctx = el.getContext("2d");
  paint();
}

function canvasPt(e: PointerEvent): Pt {
  const el = cv.value!;
  const r = el.getBoundingClientRect();
  const k = r.width ? el.width / r.width : 1;
  return { x: (e.clientX - r.left) * k, y: (e.clientY - r.top) * k };
}

function nextNumber(): number {
  return ops.reduce((m, o) => Math.max(m, o.n ?? 0), 0) + 1;
}

function openEditor(p: Pt, kind: "text" | "note") {
  editing.open = true;
  editing.kind = kind;
  editing.x = p.x;
  editing.y = p.y;
  editing.text = "";
  editorFocusRetry = 0;
  nextTick(() => editorEl.value?.focus());
}

function onCanvasDown(e: PointerEvent) {
  if (stage.value !== "annotate" || e.button !== 0) return;
  // 画布内部按下自己处理，别冒泡到根层被当成「选区外重选」
  e.stopPropagation();
  // 下拉菜单开着时，先在画布上点一下只负责收起菜单，不要顺手画一笔
  if (openMenu.value) {
    closeMenus();
    return;
  }
  (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
  const p = canvasPt(e);
  const t = tool.value;
  if (!t) {
    // 还没落笔、也没选工具：拖动画布就是移动选区
    if (canAdjust.value) {
      drag = { kind: "move", start: localPt(e), origin: { ...sel } };
      dragging.value = true;
    }
    return;
  }
  if (t === "text" || t === "note") {
    openEditor(p, t);
    return;
  }
  if (t === "number") {
    ops.push({ tool: "number", color: toolColor.value, width: lineWidth.value, pts: [p], n: nextNumber() });
    redoStack.length = 0;
    redraw();
    return;
  }
  draft = { tool: t, color: toolColor.value, width: lineWidth.value, pts: [p, p] };
  drawing.value = true;
  redraw();
}

function onCanvasMove(e: PointerEvent) {
  if (!drawing.value || !draft) return;
  const p = canvasPt(e);
  if (draft.tool === "pen" || draft.tool === "highlight") {
    const last = draft.pts[draft.pts.length - 1];
    if (Math.hypot(p.x - last.x, p.y - last.y) < 2) return;
    draft.pts.push(p);
  } else {
    draft.pts[1] = p;
  }
  redraw();
}

function onCanvasUp(e: PointerEvent) {
  (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
  if (!drawing.value || !draft) return;
  drawing.value = false;
  const op = draft;
  draft = null;
  const a = op.pts[0];
  const b = op.pts[op.pts.length - 1];
  const tiny = Math.hypot(b.x - a.x, b.y - a.y) < 6;
  if (!tiny || op.tool === "pen" || op.tool === "highlight") {
    if (op.tool === "pen" || op.tool === "highlight") {
      if (op.pts.length > 1) ops.push(op);
    } else if (!tiny) {
      ops.push(op);
    }
    redoStack.length = 0;
  }
  redraw();
}

function onEditorBlur() {
  // 刚弹出来就被系统把焦点抢走（WebView2 在窗口刚显示时会做一次 MoveFocus，
  // 抢完 activeElement 落到 body 上），这种情况不能当成「用户点别处了」，
  // 把焦点抢回来继续编辑；真点别处时 activeElement 不会是 body。
  const ae = document.activeElement as HTMLElement | null;
  if (editing.open && editorFocusRetry < 3 && (!ae || ae === document.body)) {
    editorFocusRetry++;
    nextTick(() => editorEl.value?.focus());
    return;
  }
  commitEditor();
}

function commitEditor() {
  // 关掉之后可能还会来一次 blur，重复提交会在同一位置叠两条一样的字
  if (!editing.open) return;
  const text = editing.text.trim();
  if (text) {
    if (editing.kind === "text") {
      ops.push({ tool: "text", color: toolColor.value, width: 3, pts: [{ x: editing.x, y: editing.y }], text });
    } else {
      ops.push({ tool: "note", color: "#ffffff", width: 2, pts: [{ x: editing.x, y: editing.y }], text });
    }
    redoStack.length = 0;
  }
  editing.open = false;
  redraw();
}

function onEditorKey(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    editing.open = false;
    return;
  }
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    commitEditor();
  }
}

function undo() {
  const op = ops.pop();
  if (op) redoStack.push(op);
  redraw();
}

function redo() {
  const op = redoStack.pop();
  if (op) ops.push(op);
  redraw();
}

/* ------------------------------ 交付 ------------------------------ */

function suggestedName() {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `截图 ${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}-${p(
    d.getMinutes(),
  )}-${p(d.getSeconds())}.png`;
}

async function compose(): Promise<string> {
  const img = bgImg.value;
  if (!img) throw new Error("画面还没准备好");
  const s = scale.value;
  const w = Math.max(1, Math.round(sel.w * s));
  const h = Math.max(1, Math.round(sel.h * s));
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const cc = c.getContext("2d");
  if (!cc) throw new Error("画布不可用");
  const ox = Math.round(sel.x * s);
  const oy = Math.round(sel.y * s);
  cc.drawImage(img, ox, oy, w, h, 0, 0, w, h);
  for (const op of ops) drawOp(cc, op, img, ox, oy);
  return c.toDataURL("image/png").split(",")[1] ?? "";
}

function fail(e: unknown) {
  errMsg.value = String((e as Error)?.message ?? e);
  window.setTimeout(() => (errMsg.value = ""), 3600);
}

async function doCopy() {
  if (busy.value || !hasSel.value) return;
  busy.value = true;
  try {
    await shotCommit(await compose(), "copy");
  } catch (e) {
    fail(e);
  } finally {
    busy.value = false;
  }
}

async function doSave() {
  if (busy.value || !hasSel.value) return;
  const path = await save({
    defaultPath: suggestedName(),
    filters: [{ name: "PNG 图片", extensions: ["png"] }],
  });
  if (!path) return;
  busy.value = true;
  try {
    await shotCommit(await compose(), "save", path, null);
  } catch (e) {
    fail(e);
  } finally {
    busy.value = false;
  }
}

async function doInsert() {
  if (busy.value || !hasSel.value) return;
  busy.value = true;
  try {
    await shotCommit(await compose(), "insert", null, suggestedName().replace(/\.png$/, ""));
  } catch (e) {
    fail(e);
  } finally {
    busy.value = false;
  }
}

async function done() {
  if (defaultAction.value === "save") await doSave();
  else if (defaultAction.value === "insert") await doInsert();
  else await doCopy();
}

async function cancel() {
  if (editing.open) {
    editing.open = false;
    return;
  }
  await shotCancel().catch(() => {});
}

/* ------------------------------ 阶段 ------------------------------ */

async function toAnnotate() {
  if (!hasSel.value) return;
  stage.value = "annotate";
  hover.value = null;
  ops.splice(0, ops.length);
  redoStack.length = 0;
  await initCanvas();
}

const DIGIT_TOOL: Record<string, ToolId> = {
  "1": "rect",
  "2": "ellipse",
  "3": "arrow",
  "4": "pen",
  "5": "highlight",
  "6": "mosaic",
  "7": "text",
  "8": "number",
  "9": "note",
};

function onKey(e: KeyboardEvent) {
  if (editing.open) return; // textarea 自己处理
  const ctrl = e.ctrlKey || e.metaKey;
  if (!ctrl && !e.altKey && stage.value === "annotate" && DIGIT_TOOL[e.key]) {
    e.preventDefault();
    tool.value = DIGIT_TOOL[e.key];
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    void cancel();
    return;
  }
  if (ctrl && e.key.toLowerCase() === "z") {
    e.preventDefault();
    if (e.shiftKey) redo();
    else undo();
    return;
  }
  if (ctrl && e.key.toLowerCase() === "y") {
    e.preventDefault();
    redo();
    return;
  }
  if (ctrl && e.key.toLowerCase() === "c") {
    e.preventDefault();
    void doCopy();
    return;
  }
  if (ctrl && e.key.toLowerCase() === "s") {
    e.preventDefault();
    void doSave();
    return;
  }
  if (e.key === "Enter") {
    e.preventDefault();
    if (stage.value === "select") void toAnnotate();
    else void done();
  }
}

function onResize() {
  viewW.value = window.innerWidth;
  viewH.value = window.innerHeight;
}

/* ------------------------------ 样式 ------------------------------ */

const cutStyle = computed(() => ({
  left: `${sel.x}px`,
  top: `${sel.y}px`,
  width: `${Math.max(0, sel.w)}px`,
  height: `${Math.max(0, sel.h)}px`,
}));

const hoverStyle = computed(() => {
  const h = hover.value;
  if (!h) return {};
  return { left: `${h.x}px`, top: `${h.y}px`, width: `${h.w}px`, height: `${h.h}px` };
});

const annoStyle = computed(() => ({
  left: `${sel.x}px`,
  top: `${sel.y}px`,
  width: `${sel.w}px`,
  height: `${sel.h}px`,
}));

const badgeStyle = computed(() => {
  const above = sel.y > 30;
  return {
    left: `${sel.x}px`,
    top: `${above ? sel.y - 26 : sel.y + 6}px`,
  };
});

/** 工具条高度与间距（单行按钮的近似值） */
const BAR_H = 44;
const BAR_GAP = 10;
/** 工具下拉展开后的近似高度，用来判断要不要翻到上方 */
const MENU_H = 160;

/** 工具条实际宽度：选区比它窄时居中，比它宽时贴选区右侧 */
const barEl = ref<HTMLElement | null>(null);
const barW = ref(0);
let barRo: ResizeObserver | null = null;

watch(
  hasSel,
  async (v) => {
    barRo?.disconnect();
    barRo = null;
    if (!v) {
      barW.value = 0;
      return;
    }
    await nextTick();
    const el = barEl.value;
    if (!el) return;
    barW.value = el.offsetWidth;
    barRo = new ResizeObserver(() => {
      barW.value = el.offsetWidth;
    });
    barRo.observe(el);
  },
  { flush: "post" },
);

/** 工具条贴着选区下沿走；下方放不下就翻到选区上方 */
const barTop = computed(() => {
  const below = sel.y + sel.h + BAR_GAP;
  return below + BAR_H <= viewH.value - 6
    ? below
    : Math.max(6, sel.y - BAR_H - BAR_GAP - 24);
});

/** 工具面板默认向下展开；工具条已经在选区上方或底部空间不够时，翻到工具条上方 */
const barAboveSel = computed(() => barTop.value + BAR_H < sel.y);
const menuUp = computed(
  () => barAboveSel.value || barTop.value + BAR_H + 8 + MENU_H > viewH.value - 8,
);

/** 大小 / 颜色那一行比工具面板矮，单独判断 */
const PROPS_H = 50;
const propsUp = computed(
  () => barAboveSel.value || barTop.value + BAR_H + 8 + PROPS_H > viewH.value - 8,
);

/** 水平始终和选区右侧对齐 */
const barStyle = computed(() => {
  const w = barW.value;
  let center = sel.x + sel.w - w / 2;
  if (w > 0) {
    // 只做屏幕边界兜底，正常情况下工具条右边缘贴住选区右边缘
    const half = w / 2;
    const min = half + 8;
    const max = viewW.value - half - 8;
    center = max >= min ? Math.min(Math.max(center, min), max) : viewW.value / 2;
  }
  return { top: `${barTop.value}px`, left: `${center}px` };
});

const cursorForTool = computed(() => {
  if (stage.value === "select") return "crosshair";
  if (tool.value === "text" || tool.value === "note") return "text";
  return "crosshair";
});

/* ------------------------------ 生命周期 ------------------------------ */

let objectUrl = "";

onMounted(async () => {
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("resize", onResize);
  document.addEventListener("pointerdown", closeMenus);
  try {
    const page = await shotInfo(label);
    const m = page.monitors.find((x) => x.index === page.monitor) ?? page.monitors[0];
    if (!m) throw new Error("没有显示器信息");
    mon.value = m;
    defaultAction.value = page.defaultAction || "copy";

    const res = await fetch(m.url);
    if (!res.ok) throw new Error("冻结帧读取失败");
    objectUrl = URL.createObjectURL(await res.blob());
    bgUrl.value = objectUrl;

    await new Promise<void>((resolve, reject) => {
      const img = new Image();
      img.onload = () => {
        bgImg.value = img;
        resolve();
      };
      img.onerror = () => reject(new Error("冻结帧解码失败"));
      img.src = objectUrl;
    });

    if (page.preselect) {
      const s = m.scale || 1;
      sel.x = page.preselect.x / s;
      sel.y = page.preselect.y / s;
      sel.w = page.preselect.w / s;
      sel.h = page.preselect.h / s;
      stage.value = "annotate";
      await initCanvas();
    }
    await shotReady(label);
  } catch (e) {
    fail(e);
    window.setTimeout(() => void shotCancel().catch(() => {}), 900);
  }
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey, true);
  window.removeEventListener("resize", onResize);
  document.removeEventListener("pointerdown", closeMenus);
  barRo?.disconnect();
  barRo = null;
  if (objectUrl) URL.revokeObjectURL(objectUrl);
});
</script>

<template>
  <div
    class="shot"
    :class="stage"
    :style="{ cursor: cursorForTool }"
    @pointerdown="onRootDown"
    @pointermove="onRootMove"
    @pointerup="onRootUp"
    @pointercancel="onRootUp"
    @dblclick="onRootDblClick"
    @contextmenu.prevent
  >
    <img v-if="bgUrl" class="bg" :src="bgUrl" alt="" draggable="false" />

    <!-- 蒙层 + 选区的洞：box-shadow 一圈铺满，比四块遮罩稳。
         标注阶段也留着，让视线始终锁在选区里 -->
    <div class="cut" :style="cutStyle"></div>

    <template v-if="stage === 'select'">
      <div
        v-if="hover && !dragging"
        class="win"
        :class="{ 'tag-inside': hover.y < 28 }"
        :style="hoverStyle"
      >
        <span class="win-tag">{{ hover.title || "未命名窗口" }}</span>
      </div>

      <div v-if="!hasSel" class="hint">
        <b>拖动框选</b><span>单击高亮的窗口可直接选中 · 双击直接完成 · Esc 退出</span>
      </div>
    </template>

    <div v-if="hasSel" class="size" :style="badgeStyle">
      {{ Math.round(sel.w) }} × {{ Math.round(sel.h) }}
    </div>

    <!-- 标注层 -->
    <div v-if="stage === 'annotate'" class="anno" :style="annoStyle">
      <canvas
        ref="cv"
        :style="{ cursor: canAdjust && !tool ? 'move' : 'crosshair' }"
        @pointerdown="onCanvasDown"
        @pointermove="onCanvasMove"
        @pointerup="onCanvasUp"
        @pointercancel="onCanvasUp"
      ></canvas>
      <textarea
        v-if="editing.open"
        ref="editorEl"
        v-model="editing.text"
        class="editor"
        :class="editing.kind"
        :style="{ left: `${editing.x / (scale || 1)}px`, top: `${editing.y / (scale || 1)}px` }"
        :placeholder="editing.kind === 'note' ? '写点备注…（Shift+Enter 换行）' : '输入文字…'"
        spellcheck="false"
        @keydown="onEditorKey"
        @blur="onEditorBlur"
      ></textarea>
    </div>

    <!-- 选区边框和八个控制点：框选阶段，以及标注阶段还没落笔时 -->
    <div v-if="hasSel && (stage === 'select' || canAdjust)" class="handles" :style="cutStyle">
      <div class="cut-line"></div>
      <div class="handle nw"></div>
      <div class="handle n"></div>
      <div class="handle ne"></div>
      <div class="handle e"></div>
      <div class="handle se"></div>
      <div class="handle s"></div>
      <div class="handle sw"></div>
      <div class="handle w"></div>
    </div>

    <Transition name="pop">
      <div v-if="hasSel" ref="barEl" class="bar" :style="barStyle" @pointerdown.stop @pointerup.stop>
          <div class="group">
            <div class="menu-wrap">
              <button
                class="tbtn menu-btn"
                :class="{ on: isShape }"
                :title="`形状：${shapePickTool.name}`"
                @click="toggleTool(shapePickTool.id)"
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" v-html="shapePickTool.svg"></svg>
              </button>
              <button
                class="tbtn caret-btn"
                :class="{ on: openMenu === 'shape' }"
                title="选择形状"
                @click="toggleMenu('shape')"
              >
                <i class="caret"></i>
              </button>
              <div v-if="openMenu === 'shape'" class="menu tool-options" :class="{ up: menuUp }">
                <button
                  v-for="t in SHAPE_TOOLS"
                  :key="t.id"
                  class="opt"
                  :class="{ on: tool === t.id }"
                  @click="selectTool(t.id)"
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" v-html="t.svg"></svg>
                  <span>{{ t.name }}</span>
                </button>
              </div>
            </div>

            <div class="menu-wrap">
              <button
                class="tbtn menu-btn"
                :class="{ on: isStroke }"
                :title="`线条：${strokePickTool.name}`"
                @click="toggleTool(strokePickTool.id)"
              >
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" v-html="strokePickTool.svg"></svg>
              </button>
              <button
                class="tbtn caret-btn"
                :class="{ on: openMenu === 'stroke' }"
                title="选择线条"
                @click="toggleMenu('stroke')"
              >
                <i class="caret"></i>
              </button>
              <div v-if="openMenu === 'stroke'" class="menu tool-options" :class="{ up: menuUp }">
                <button
                  v-for="t in STROKE_TOOLS"
                  :key="t.id"
                  class="opt"
                  :class="{ on: tool === t.id }"
                  @click="selectTool(t.id)"
                >
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" v-html="t.svg"></svg>
                  <span>{{ t.name }}</span>
                </button>
              </div>
            </div>

            <button
              v-for="t in PLAIN_TOOLS"
              :key="t.id"
              class="tbtn"
              :class="{ on: tool === t.id }"
              :title="t.name"
              @click="toggleTool(t.id)"
            >
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" v-html="t.svg"></svg>
            </button>
          </div>

          <span class="sep"></span>

          <div class="group">
            <button class="tbtn" title="撤销（Ctrl+Z）" @click="undo">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
                <path d="M9 7 4.5 11.5 9 16" />
                <path d="M4.5 11.5H14a5 5 0 0 1 0 10h-3" />
              </svg>
            </button>
            <button class="tbtn" title="重做（Ctrl+Shift+Z）" @click="redo">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8">
                <path d="M15 7l4.5 4.5L15 16" />
                <path d="M19.5 11.5H10a5 5 0 0 0 0 10h3" />
              </svg>
            </button>
          </div>

          <span class="sep"></span>

          <div class="group">
            <button class="tbtn" title="复制到剪贴板（Ctrl+C）" @click="doCopy">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
                <rect x="8.5" y="8.5" width="10.5" height="10.5" rx="2" />
                <path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2" />
              </svg>
            </button>
            <button class="tbtn" title="另存为（Ctrl+S）" @click="doSave">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
                <path d="M12 4v10" />
                <path d="m8 10.5 4 4 4-4" />
                <path d="M5 18.5h14" />
              </svg>
            </button>
            <button class="tbtn close-btn" title="取消（Esc）" @click="cancel">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round">
                <path d="M6.5 6.5l11 11M17.5 6.5l-11 11" />
              </svg>
            </button>
            <button class="tbtn done-btn" title="完成（Enter 或双击）" @click="done">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
                <path d="m5.5 12.5 4.3 4.3L18.6 7.6" />
              </svg>
            </button>
          </div>

          <!-- 选中工具后，在工具条下方展开大小和颜色 -->
          <div v-if="hasProps" class="props" :class="{ up: propsUp }">
            <template v-if="showWidth">
              <button
                v-for="w in WIDTHS"
                :key="w.value"
                class="sbtn"
                :class="{ on: lineWidth === w.value }"
                :title="`${w.name}（${w.value}px）`"
                @click="setWidth(w.value)"
              >
                <i :style="{ width: `${w.dot}px`, height: `${w.dot}px` }"></i>
              </button>
            </template>
            <span v-if="showWidth && showColor" class="sep"></span>
            <template v-if="showColor">
              <button
                v-for="c in COLORS"
                :key="c.value"
                class="dot"
                :class="{ on: toolColor === c.value }"
                :style="{ background: c.value }"
                :title="c.name"
                @click="setColor(c.value)"
              ></button>
            </template>
          </div>
      </div>
    </Transition>

    <div v-if="errMsg" class="err">{{ errMsg }}</div>
  </div>
</template>