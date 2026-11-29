/**
 * 文内查找 / 替换：
 * - 排版视图走 ProseMirror 文档，命中用 CSS Custom Highlight 画，不动 DOM、不打断编辑器
 * - 源码视图直接操作 textarea 的 value 与选区
 */
import { reactive } from "vue";
import { getView } from "./editor";

export type Hit = { from: number; to: number };

export const findUi = reactive({ open: false, replace: false, query: "", replacement: "" });

const HL_ALL = "ddc-find";
const HL_ONE = "ddc-find-on";

function cssHighlights(): any | null {
  const c = (window as any).CSS;
  return c && c.highlights ? c : null;
}

export function openFind(withReplace: boolean) {
  findUi.replace = withReplace;
  findUi.open = true;
}

export function closeFind() {
  findUi.open = false;
  clearPaint();
}

/** 源码视图开着时，查找对象是那个 textarea */
function srcArea(): HTMLTextAreaElement | null {
  const t = document.querySelector(".src-body") as HTMLTextAreaElement | null;
  if (!t) return null;
  return t.offsetParent === null ? null : t;
}

export function inSourceMode(): boolean {
  return !!srcArea();
}

export function clearPaint() {
  const c = cssHighlights();
  if (!c) return;
  c.highlights.delete(HL_ALL);
  c.highlights.delete(HL_ONE);
}

/** 纯文本匹配：大小写不敏感，命中不重叠 */
function hitsInString(text: string, q: string, base = 0): Hit[] {
  const out: Hit[] = [];
  if (!q) return out;
  const lt = text.toLowerCase();
  const lq = q.toLowerCase();
  let i = lt.indexOf(lq);
  while (i !== -1) {
    out.push({ from: base + i, to: base + i + lq.length });
    i = lt.indexOf(lq, i + lq.length);
  }
  return out;
}

/** 把文档里每一段连续的文本拍平成「字符串 + 位置对照」，跨加粗/斜体也能命中 */
export function collectDocHits(q: string): Hit[] {
  const v = getView();
  if (!v || !q) return [];
  const lq = q.toLowerCase();
  const out: Hit[] = [];

  v.state.doc.descendants((node: any, pos: number) => {
    if (!node.isTextblock) return true;
    const segs: { s0: number; s1: number; pos: number }[] = [];
    let flat = "";
    node.descendants((child: any, cpos: number) => {
      if (!child.isText || !child.text) return true;
      const start = pos + 1 + cpos;
      segs.push({ s0: flat.length, s1: flat.length + child.text.length, pos: start });
      flat += child.text;
      return false;
    });
    if (!flat) return false;
    const lower = flat.toLowerCase();
    const posAt = (idx: number) => {
      for (const g of segs) if (idx >= g.s0 && idx < g.s1) return g.pos + (idx - g.s0);
      const last = segs[segs.length - 1];
      return last ? last.pos + (idx - last.s0) : pos + 1;
    };
    let i = lower.indexOf(lq);
    while (i !== -1) {
      const end = i + lq.length;
      out.push({ from: posAt(i), to: posAt(end - 1) + 1 });
      i = lower.indexOf(lq, end);
    }
    return false;
  });
  return out;
}

export function collectHits(q: string): Hit[] {
  const ta = srcArea();
  if (ta) return hitsInString(ta.value, q);
  return collectDocHits(q);
}

function rangesFor(hits: Hit[]): Range[] {
  const v = getView();
  if (!v) return [];
  const out: Range[] = [];
  for (const h of hits) {
    try {
      const s = v.domAtPos(h.from);
      const e = v.domAtPos(h.to);
      const r = document.createRange();
      r.setStart(s.node, s.offset);
      r.setEnd(e.node, e.offset);
      out.push(r);
    } catch {
      /* 位置越界就跳过这一条 */
    }
  }
  return out;
}

/** 把所有命中画出来，当前那一条用更重的底色 */
export function paint(hits: Hit[], current: number) {
  const ta = srcArea();
  if (ta) {
    const h = hits[current];
    clearPaint();
    // 只划选区，不抢焦点：焦点还在查找框里，用户可以接着打字
    if (h) ta.setSelectionRange(h.from, h.to);
    return;
  }
  const c = cssHighlights();
  if (!c) return;
  const ranges = rangesFor(hits);
  const H = (window as any).Highlight;
  if (!H) return;
  c.highlights.set(HL_ALL, new H(...ranges));
  if (ranges[current]) c.highlights.set(HL_ONE, new H(ranges[current]));
  else c.highlights.delete(HL_ONE);
}

/** 源码视图按行估算滚动，把命中拉到可视区中间偏上 */
function scrollAreaTo(ta: HTMLTextAreaElement, index: number) {
  const before = ta.value.slice(0, index).split("\n").length - 1;
  const lineH = parseFloat(getComputedStyle(ta).lineHeight || "20") || 20;
  const target = before * lineH - ta.clientHeight / 3;
  ta.scrollTop = Math.max(0, target);
}

/** 把当前命中滚进视野（排版视图按 Range 的实测位置算） */
export function scrollToHit(hit: Hit, scroller: HTMLElement | null) {
  const ta = srcArea();
  if (ta) {
    ta.focus();
    scrollAreaTo(ta, hit.from);
    return;
  }
  const v = getView();
  if (!v) return;
  const r = rangesFor([hit])[0];
  const box = scroller?.getBoundingClientRect();
  if (!r || !box || !scroller) return;
  const rect = r.getBoundingClientRect();
  if (rect.top >= box.top + 56 && rect.bottom <= box.bottom - 56) return;
  scroller.scrollTop += rect.top - box.top - box.height / 3;
}

/** 替换一条；返回是否有改动 */
export function replaceOne(hit: Hit, text: string): boolean {
  const ta = srcArea();
  if (ta) {
    ta.setRangeText(text, hit.from, hit.to, "end");
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    return true;
  }
  const v = getView();
  if (!v) return false;
  try {
    v.dispatch(v.state.tr.insertText(text, hit.from, hit.to));
    return true;
  } catch {
    return false;
  }
}

/** 全部替换（从后往前，位置不互相干扰） */
export function replaceAll(hits: Hit[], text: string): number {
  if (!hits.length) return 0;
  const ta = srcArea();
  if (ta) {
    let done = 0;
    for (const h of [...hits].sort((a, b) => b.from - a.from)) {
      ta.setRangeText(text, h.from, h.to, "end");
      done++;
    }
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    return done;
  }
  const v = getView();
  if (!v) return 0;
  let tr = v.state.tr;
  let n = 0;
  for (const h of [...hits].sort((a, b) => b.from - a.from)) {
    try {
      tr = tr.insertText(text, h.from, h.to);
      n++;
    } catch {
      /* 单条失败不影响其它 */
    }
  }
  if (n) v.dispatch(tr);
  return n;
}
