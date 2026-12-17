/**
 * 脑图（独立脑图文档）：数据形状与自动布局。
 *
 * 一份脑图就是一棵节点树，整棵树序列化成 JSON 存在文档正文里，
 * 落盘仍然走加密文件那条路，读出来交给 MindMap.vue 画。
 *
 * 这里只放纯逻辑：解析、序列化、树操作、量字、算坐标。
 * 组件只管把算好的坐标贴到屏幕上，这样拖拽 / 缩放才不会带着布局一起抖。
 */

/** 脑图文档的扩展名：靠它把脑图从普通 Markdown 里分出来 */
export const MIND_EXT = ".mindmap";

export function isMindPath(path: string) {
  return /\.mindmap$/i.test(path);
}

/* ------------------------------- 数据形状 ------------------------------- */

export interface MindNode {
  id: string;
  text: string;
  /** 折叠了就不再摆子节点，省得图太长 */
  collapsed?: boolean;
  /** 主题色下标；不填就按层级取色 */
  color?: number;
  children: MindNode[];
}

export type MindLayout = "right" | "both";

export interface MindDoc {
  v: 1;
  /** right = 右向逻辑图；both = 根居中、左右分布 */
  layout: MindLayout;
  root: MindNode;
}

/** 节点配色：深浅主题下都够清楚，第一档就是品牌紫 */
export const MIND_PALETTE = [
  "#6e5fe8",
  "#2f6fed",
  "#0f9384",
  "#b4701b",
  "#cf3f68",
  "#5ab6d0",
  "#7c4dba",
  "#6b7280",
];

const ID_ALPH = "0123456789abcdefghijklmnopqrstuvwxyz";

export function newMindId() {
  let out = "";
  const buf = new Uint8Array(10);
  crypto.getRandomValues(buf);
  for (const b of buf) {
    // 256 不是 36 的整数倍，掐掉尾巴保证均匀
    if (b < 252) out += ID_ALPH[b % 36];
  }
  return out.length ? out : `n${Date.now().toString(36)}`;
}

export function mindNode(text = "新主题"): MindNode {
  return { id: newMindId(), text, children: [] };
}

/** 新建脑图：根节点直接用文档标题，子节点留空，画布上给提示 */
export function emptyMindDoc(title: string): MindDoc {
  return { v: 1, layout: "right", root: mindNode(title.trim() || "中心主题") };
}

/**
 * 读文档正文：空文件、坏 JSON、别的格式都当新脑图处理，
 * 不然一篇脑图坏了就打不开，比丢内容更难受。
 */
export function parseMind(raw: string, title: string): MindDoc {
  const text = (raw ?? "").trim();
  if (!text) return emptyMindDoc(title);
  try {
    const data = JSON.parse(text) as Partial<MindDoc> | null;
    const root = normalizeNode((data as any)?.root);
    if (!root) return emptyMindDoc(title);
    return {
      v: 1,
      layout: data?.layout === "both" ? "both" : "right",
      root,
    };
  } catch {
    return emptyMindDoc(title);
  }
}

function normalizeNode(raw: any): MindNode | null {
  if (!raw || typeof raw !== "object") return null;
  const text = typeof raw.text === "string" ? raw.text : "";
  const kids = Array.isArray(raw.children)
    ? raw.children.map(normalizeNode).filter((n: MindNode | null): n is MindNode => !!n)
    : [];
  return {
    id: typeof raw.id === "string" && raw.id ? raw.id : newMindId(),
    text,
    collapsed: raw.collapsed === true || undefined,
    color: Number.isInteger(raw.color) ? Number(raw.color) : undefined,
    children: kids,
  };
}

/** 落盘用：缩进两格，出问题还能直接看 */
export function serializeMind(doc: MindDoc) {
  const clean = (n: MindNode): MindNode => ({
    id: n.id,
    text: n.text,
    ...(n.collapsed ? { collapsed: true } : {}),
    ...(typeof n.color === "number" ? { color: n.color } : {}),
    children: n.children.map(clean),
  });
  return JSON.stringify({ v: 1, layout: doc.layout, root: clean(doc.root) }, null, 2);
}

/** 深拷贝：撤销栈里存的就是这个 */
export function cloneMindDoc(doc: MindDoc): MindDoc {
  return JSON.parse(JSON.stringify(doc)) as MindDoc;
}

/* ------------------------------- 树操作 ------------------------------- */

export function findMindNode(root: MindNode, id: string): MindNode | null {
  if (root.id === id) return root;
  for (const c of root.children) {
    const hit = findMindNode(c, id);
    if (hit) return hit;
  }
  return null;
}

export function findMindParent(root: MindNode, id: string): MindNode | null {
  for (const c of root.children) {
    if (c.id === id) return root;
    const hit = findMindParent(c, id);
    if (hit) return hit;
  }
  return null;
}

/** 这个节点是不是 ancestor 的后代（拖拽时防止把自己拖进自己的子树） */
export function isMindDescendant(ancestor: MindNode, id: string): boolean {
  for (const c of ancestor.children) {
    if (c.id === id || isMindDescendant(c, id)) return true;
  }
  return false;
}

export function removeMindNode(root: MindNode, id: string): MindNode | null {
  const parent = findMindParent(root, id);
  if (!parent) return null;
  const i = parent.children.findIndex((c) => c.id === id);
  if (i < 0) return null;
  const [gone] = parent.children.splice(i, 1);
  return gone;
}

/** 在 node 下面挂一个子节点，并顺手展开它 */
export function addMindChild(node: MindNode, text = "新主题"): MindNode {
  const child = mindNode(text);
  node.children.push(child);
  delete node.collapsed;
  return child;
}

/** 在 id 后面插一个同级节点（根节点没有同级，返回 null 交给调用方提示） */
export function addMindSibling(root: MindNode, id: string, text = "新主题"): MindNode | null {
  const parent = findMindParent(root, id);
  if (!parent) return null;
  const i = parent.children.findIndex((c) => c.id === id);
  const sib = mindNode(text);
  parent.children.splice(i + 1, 0, sib);
  return sib;
}

/**
 * 拖拽换位：把 id 挂到 targetId 下面。
 * 拖到自己身上 / 拖进自己的子树里都直接放弃，返回 false。
 */
export function reparentMindNode(root: MindNode, id: string, targetId: string): boolean {
  if (id === targetId) return false;
  const moving = findMindNode(root, id);
  const target = findMindNode(root, targetId);
  if (!moving || !target) return false;
  if (isMindDescendant(moving, targetId)) return false;
  const parent = findMindParent(root, id);
  if (!parent) return false;
  const i = parent.children.findIndex((c) => c.id === id);
  if (i < 0) return false;
  parent.children.splice(i, 1);
  target.children.push(moving);
  delete target.collapsed;
  return true;
}

export function countMindNodes(root: MindNode): number {
  return 1 + root.children.reduce((sum, c) => sum + countMindNodes(c), 0);
}

export function mindDepth(root: MindNode): number {
  if (!root.children.length) return 1;
  return 1 + Math.max(...root.children.map(mindDepth));
}

/** 折叠 / 展开整棵树（只留根展开） */
export function collapseAll(doc: MindDoc) {
  const walk = (n: MindNode, depth: number) => {
    if (depth > 0 && n.children.length) n.collapsed = true;
    n.children.forEach((c) => walk(c, depth + 1));
  };
  walk(doc.root, 0);
}

export function expandAll(root: MindNode) {
  delete root.collapsed;
  root.children.forEach(expandAll);
}

/** 把脑图导成 Markdown 大纲：根当标题，子节点逐级列表 */
export function mindToMarkdown(doc: MindDoc): string {
  const lines: string[] = [`# ${doc.root.text || "脑图"}`];
  const walk = (n: MindNode, level: number) => {
    for (const c of n.children) {
      lines.push(`${"  ".repeat(Math.max(0, level - 1))}- ${c.text || ""}`);
      walk(c, level + 1);
    }
  };
  walk(doc.root, 1);
  return lines.join("\n");
}

/* ------------------------------- 量字与布局 ------------------------------- */

const FONT = 14;
const ROOT_FONT = 15;
const LINE_H = 21;
const ROOT_LINE_H = 23;
const PAD_X = 13;
const PAD_Y = 8;
const MIN_W = 64;
const MAX_TEXT_W = 226;
const H_GAP = 56;
const V_GAP = 12;
const EDGE_PAD = 60;

/** 单字符宽度估算：中文全角、西文半角，够准了，不用去问 canvas */
function charWidth(ch: string, font: number) {
  const code = ch.codePointAt(0) ?? 0;
  if (code === 32) return font * 0.29;
  if (code < 128) {
    if (/[iIlj.,:;'!|]/.test(ch)) return font * 0.32;
    if (/[mwMW@]/.test(ch)) return font * 0.86;
    return font * 0.56;
  }
  if (
    (code >= 0x2e80 && code <= 0x9fff) ||
    (code >= 0xac00 && code <= 0xd7af) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xff00 && code <= 0xff60)
  ) {
    return font;
  }
  return font * 0.8;
}

export interface NodeBox {
  w: number;
  h: number;
  lines: string[];
}

/** 量一个节点：按最大宽度折行，返回外框尺寸 */
export function measureMindNode(text: string, depth = 0): NodeBox {
  const root = depth === 0;
  const font = root ? ROOT_FONT : FONT;
  const lineH = root ? ROOT_LINE_H : LINE_H;
  // 粗体比常规宽一点；节点还有 1px 边框，这里一并补上，免得刚好差一点就折行
  const bold = root ? 1.07 : depth === 1 ? 1.05 : 1.02;
  const lines: string[] = [];
  for (const para of (text || "").split("\n")) {
    if (!para) {
      lines.push("");
      continue;
    }
    let cur = "";
    let width = 0;
    for (const ch of para) {
      const w = charWidth(ch, font) * bold;
      if (width + w > MAX_TEXT_W && cur) {
        lines.push(cur);
        cur = ch;
        width = w;
      } else {
        cur += ch;
        width += w;
      }
    }
    if (cur) lines.push(cur);
  }
  if (!lines.length) lines.push("");
  const widest = Math.max(
    ...lines.map((l) => [...l].reduce((s, ch) => s + charWidth(ch, font) * bold, 0))
  );
  return {
    w: Math.min(MAX_TEXT_W + PAD_X * 2 + 2, Math.max(MIN_W, Math.ceil(widest) + PAD_X * 2 + 2)),
    h: lines.length * lineH + PAD_Y * 2,
    lines,
  };
}

export interface LaidNode {
  node: MindNode;
  depth: number;
  /** 世界坐标：左上角 */
  x: number;
  y: number;
  w: number;
  h: number;
  lines: string[];
  side: "left" | "right";
  color: string;
  parentId?: string;
}

export interface LaidLink {
  id: string;
  from: LaidNode;
  to: LaidNode;
  path: string;
}

export interface MindLayoutResult {
  nodes: LaidNode[];
  links: LaidLink[];
  width: number;
  height: number;
}

interface Placed extends LaidNode {
  subtreeH: number;
  kids: Placed[];
}

/** 可见子节点：折叠了就当作没有 */
export function visibleChildren(n: MindNode): MindNode[] {
  return n.collapsed ? [] : n.children;
}

/**
 * 算坐标。返回的是「世界坐标」，左上角从 (0,0) 起，四周留了 EDGE_PAD，
 * 组件直接把节点绝对定位到这些坐标上即可。
 */
export function layoutMind(doc: MindDoc): MindLayoutResult {
  const flat: Placed[] = [];

  const build = (
    node: MindNode,
    depth: number,
    side: "left" | "right",
    parentId?: string,
  ): Placed => {
    const box = measureMindNode(node.text, depth);
    const color = MIND_PALETTE[(node.color ?? Math.max(0, depth - 1)) % MIND_PALETTE.length];
    const item: Placed = {
      node,
      depth,
      x: 0,
      y: 0,
      w: box.w,
      h: box.h,
      lines: box.lines,
      side,
      color,
      parentId,
      subtreeH: box.h,
      kids: [],
    };
    flat.push(item);
    item.kids = visibleChildren(node).map((k) => build(k, depth + 1, side, node.id));
    const total = item.kids.reduce((s, k) => s + k.subtreeH, 0) + V_GAP * Math.max(0, item.kids.length - 1);
    item.subtreeH = Math.max(item.h, total);
    return item;
  };

  const root = build(doc.root, 0, "right");

  /**
   * 父节点垂直位置：对齐到「第一个子主题中心」和「最后一个子主题中心」的中点，
   * 也就是只看直接子主题，不按整棵子树的包围盒算（否则会被很高的那一支拽偏）
   */
  const centerOnKids = (item: Placed, top: number) => {
    const first = item.kids[0];
    const last = item.kids[item.kids.length - 1];
    if (!first || !last) {
      item.y = top;
      return;
    }
    const mid = (first.y + first.h / 2 + last.y + last.h / 2) / 2;
    item.y = mid - item.h / 2;
  };

  /** 右向：父节点在左，子节点往右排 */
  const placeRight = (item: Placed, x: number, top: number) => {
    item.x = x;
    if (!item.kids.length) {
      item.y = top;
      return;
    }
    // 子主题这一摞在自己这段高度里居中：父节点比子主题还高时也不会贴着顶
    const kidsH =
      item.kids.reduce((s, k) => s + k.subtreeH, 0) + V_GAP * Math.max(0, item.kids.length - 1);
    let cy = top + (item.subtreeH - kidsH) / 2;
    for (const k of item.kids) {
      k.side = "right";
      placeRight(k, x + item.w + H_GAP, cy);
      cy += k.subtreeH + V_GAP;
    }
    centerOnKids(item, top + (item.subtreeH - item.h) / 2);
  };

  /** 左向：父节点在右，子节点往左排 */
  const placeLeft = (item: Placed, right: number, top: number) => {
    item.x = right - item.w;
    if (!item.kids.length) {
      item.y = top;
      return;
    }
    const kidsH =
      item.kids.reduce((s, k) => s + k.subtreeH, 0) + V_GAP * Math.max(0, item.kids.length - 1);
    let cy = top + (item.subtreeH - kidsH) / 2;
    for (const k of item.kids) {
      k.side = "left";
      placeLeft(k, right - item.w - H_GAP, cy);
      cy += k.subtreeH + V_GAP;
    }
    centerOnKids(item, top + (item.subtreeH - item.h) / 2);
  };

  const kids = root.kids;

  if (doc.layout === "both" && kids.length > 1) {
    const half = Math.ceil(kids.length / 2);
    const rightKids = kids.slice(0, half);
    const leftKids = kids.slice(half);
    const rightH = rightKids.reduce((s, k) => s + k.subtreeH, 0) + V_GAP * Math.max(0, rightKids.length - 1);
    const leftH = leftKids.reduce((s, k) => s + k.subtreeH, 0) + V_GAP * Math.max(0, leftKids.length - 1);
    const centerY = Math.max(rightH, leftH) / 2;
    // 根节点放中间，两侧各按自己的总高垂直居中
    root.x = 0;
    root.y = centerY - root.h / 2;
    let cy = centerY - rightH / 2;
    for (const k of rightKids) {
      k.side = "right";
      placeRight(k, root.x + root.w + H_GAP, cy);
      cy += k.subtreeH + V_GAP;
    }
    cy = centerY - leftH / 2;
    for (const k of leftKids) {
      k.side = "left";
      placeLeft(k, root.x - H_GAP, cy);
      cy += k.subtreeH + V_GAP;
    }
  } else {
    // 全部向右：中心主题在自己的子树高度里垂直居中（子主题整体从顶部排）
    placeRight(root, 0, 0);
  }

  // 统一平移到左上角留 EDGE_PAD 的位置，组件直接按这些坐标绝对定位
  const minX = Math.min(...flat.map((p) => p.x));
  const minY = Math.min(...flat.map((p) => p.y));
  const shiftX = EDGE_PAD - minX;
  const shiftY = EDGE_PAD - minY;
  for (const p of flat) {
    p.x += shiftX;
    p.y += shiftY;
  }

  const width = Math.max(...flat.map((p) => p.x + p.w)) + EDGE_PAD;
  const height = Math.max(...flat.map((p) => p.y + p.h)) + EDGE_PAD;

  const nodes: LaidNode[] = flat.map((p) => ({
    node: p.node,
    depth: p.depth,
    x: p.x,
    y: p.y,
    w: p.w,
    h: p.h,
    lines: p.lines,
    side: p.side,
    color: p.color,
    parentId: p.parentId,
  }));

  const byId = new Map(nodes.map((n) => [n.node.id, n]));
  const links: LaidLink[] = [];
  for (const n of nodes) {
    if (!n.parentId) continue;
    const parent = byId.get(n.parentId);
    if (!parent) continue;
    links.push({ id: `${parent.node.id}-${n.node.id}`, from: parent, to: n, path: linkPath(parent, n) });
  }

  return { nodes, links, width, height };
}

/** 父子连线：一条平滑的横向三次贝塞尔 */
function linkPath(from: LaidNode, to: LaidNode) {
  const rightward = to.x >= from.x;
  const x1 = rightward ? from.x + from.w : from.x;
  const x2 = rightward ? to.x : to.x + to.w;
  const y1 = from.y + from.h / 2;
  const y2 = to.y + to.h / 2;
  const dx = Math.max(18, Math.abs(x2 - x1) * 0.45);
  const c1 = rightward ? x1 + dx : x1 - dx;
  const c2 = rightward ? x2 - dx : x2 + dx;
  return `M ${x1} ${y1} C ${c1} ${y1}, ${c2} ${y2}, ${x2} ${y2}`;
}
