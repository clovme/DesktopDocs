/**
 * 当前活动编辑器的总线：把 Milkdown 实例交给外层组件使用。
 * 切换文档时 MilkdownInner 会重建，这里同步最新的实例。
 */
import { markRaw, shallowRef, toRaw } from "vue";
import { editorViewCtx } from "@milkdown/kit/core";
import { callCommand } from "@milkdown/kit/utils";
import { TextSelection } from "@milkdown/kit/prose/state";
import { DOMParser } from "@milkdown/kit/prose/model";
import { sinkListItem, liftListItem } from "@milkdown/kit/prose/schema-list";
import {
  addColumnAfter,
  addColumnBefore,
  addRowAfter,
  addRowBefore,
  deleteColumn,
  deleteRow,
  deleteTable,
  goToNextCell,
} from "@milkdown/kit/prose/tables";
import { wrapInBulletListCommand, toggleLinkCommand } from "@milkdown/kit/preset/commonmark";

export const editorRef = shallowRef<any>(null);
export const editorVersion = shallowRef(0);

export function setEditor(ed: any) {
  // useEditor 内部的 ref 会把 Editor 包成 Vue 代理，代理后 #ctx 等私有字段会失效
  editorRef.value = markRaw(toRaw(ed));
  editorVersion.value++;
}

export function clearEditor(ed: any) {
  if (editorRef.value === ed) {
    editorRef.value = null;
    editorVersion.value++;
  }
}

function view(): any | null {
  const ed = editorRef.value;
  if (!ed) return null;
  try {
    return ed.ctx.get(editorViewCtx);
  } catch {
    return null;
  }
}

export function hasEditor() {
  return !!view();
}

/** 给文内查找用：拿当前的 ProseMirror 视图 */
export function getView() {
  return view();
}

let lastError = "";

export function debugState(): string {
  const ed = editorRef.value;
  if (!ed) return "no-editor";
  try {
    const v = ed.ctx.get(editorViewCtx);
    if (!v) return "no-view";
    return `ed=${v.editable}|dom=${v.dom?.contentEditable}|err=${lastError || "-"}`;
  } catch (e: any) {
    return "err:" + (e?.message ?? String(e));
  }
}

/** 阅读 / 编辑模式：同时改 ProseMirror 的 editable 与 DOM 的 contenteditable */
export function applyEditable(mode: "read" | "edit") {
  const v = view();
  if (!v) {
    lastError = "no-view";
    return;
  }
  const editable = mode === "edit";
  try {
    v.setProps({ editable: () => editable });
  } catch (e: any) {
    lastError = "setProps:" + (e?.message ?? String(e));
  }
  try {
    v.dom.contentEditable = editable ? "true" : "false";
  } catch (e: any) {
    lastError = lastError + " dom:" + (e?.message ?? String(e));
  }
  if (!editable) {
    try {
      v.dispatch(v.state.tr.setSelection(TextSelection.near(v.state.doc.resolve(0))));
    } catch {
      /* ignore */
    }
  }
  try {
    // 模式切换不改文档，ProseMirror 不会主动刷新节点视图；
    // 推一个空事务让代码块的装饰重新计算，顺带把 CodeMirror 的只读状态同步过来。
    v.dispatch(v.state.tr.setMeta("ddEditable", editable));
  } catch {
    /* ignore */
  }
}

/** 执行 Milkdown 命令（$Command 的 key 才是命令标识） */
export function run(cmd: any, payload?: any): boolean {
  const ed = editorRef.value;
  if (!ed) return false;
  try {
    return !!ed.action(callCommand(cmd?.key ?? cmd, payload));
  } catch (e) {
    console.warn("[editor] command failed", e);
    return false;
  }
}

export function focus() {
  view()?.focus();
}

/**
 * Tab / Shift+Tab 的编辑语义：
 * - 列表项里：Tab 降级成子项（sink），Shift+Tab 提回上一级（lift）；
 * - 表格里：Tab 去下一格，Shift+Tab 回上一格；
 * - 其余文本块：什么都不做，但调用方要吃掉这个键，别让焦点跑到右侧大纲上。
 * 返回 none 表示这里不该拦（比如阅读模式、代码块），交给原生行为。
 */
export function tabIndent(back: boolean): "handled" | "blocked" | "none" {
  const v = view();
  if (!v || !v.editable) return "none";
  const { state } = v;
  const $from = state.selection.$from;
  let inItem = false;
  let inCell = false;
  for (let d = $from.depth; d > 0; d--) {
    const name = $from.node(d).type.name;
    if (name === "list_item") {
      inItem = true;
      break;
    }
    if (name === "table_cell" || name === "table_header") {
      inCell = true;
      break;
    }
  }
  if (inCell) {
    return goToNextCell(back ? -1 : 1)(state, v.dispatch) ? "handled" : "blocked";
  }
  if (inItem) {
    const type = state.schema.nodes.list_item;
    if (!type) return "none";
    const cmd = back ? liftListItem(type) : sinkListItem(type);
    return cmd(state, v.dispatch) ? "handled" : "blocked";
  }
  // 普通段落 / 标题：属于编辑器内的文本块，但 Tab 没有缩进语义
  return $from.parent.isTextblock ? "blocked" : "none";
}

export function selectionInfo(): { text: string; empty: boolean } {
  const v = view();
  if (!v) return { text: "", empty: true };
  const { from, to } = v.state.selection;
  if (from === to) return { text: "", empty: true };
  return { text: v.state.doc.textBetween(from, to, "\n", "\n"), empty: false };
}

/** 右键时把光标落到点击位置；点在当前选区里就保留选区，方便剪切复制 */
export function placeCaretAt(clientX: number, clientY: number): boolean {
  const v = view();
  if (!v) return false;
  const at = v.posAtCoords({ left: clientX, top: clientY });
  if (!at) return false;
  const { from, to } = v.state.selection;
  if (at.pos >= from && at.pos <= to) return true;
  try {
    v.dispatch(v.state.tr.setSelection(TextSelection.create(v.state.doc, at.pos)));
    return true;
  } catch {
    // 点在公式 / 图片这类原子块上时，pos 不在文本块里，保持原选区即可
    return false;
  }
}

/** 光标是否在表格里；返回行列数，右键菜单据此决定「删除」能不能点 */
export function tableInfo(): { rows: number; cols: number } | null {
  const v = view();
  if (!v) return null;
  const { $from } = v.state.selection;
  for (let d = $from.depth; d > 0; d--) {
    const node = $from.node(d);
    if (node.type.name !== "table") continue;
    // $from 在表格里时，index(d) 就是当前行
    const row = node.child($from.index(d));
    return { rows: node.childCount, cols: row.childCount };
  }
  return null;
}

export type TableAction =
  | "rowBefore"
  | "rowAfter"
  | "colBefore"
  | "colAfter"
  | "rowDelete"
  | "colDelete"
  | "tableDelete";

/** 表格右键菜单的动作：插入 / 删除行列与整表 */
export function tableAction(kind: TableAction): boolean {
  const v = view();
  if (!v || !v.editable) return false;
  const actions = {
    rowBefore: addRowBefore,
    rowAfter: addRowAfter,
    colBefore: addColumnBefore,
    colAfter: addColumnAfter,
    rowDelete: deleteRow,
    colDelete: deleteColumn,
    tableDelete: deleteTable,
  } as const;
  const action = actions[kind];
  if (!action) return false;
  const ok = action(v.state, v.dispatch);
  if (ok) v.focus();
  return ok;
}

/** 光标所在的块级状态：标题级别（0=正文）、所在列表、引用块、行内 mark（工具栏高亮用） */
export type BlockState = {
  heading: number;
  list: "bullet" | "ordered" | "task" | null;
  quote: boolean;
  marks: Record<string, boolean>;
};

export function blockState(): BlockState {
  const v = view();
  const empty: BlockState = { heading: 0, list: null, quote: false, marks: {} };
  if (!v) return empty;
  const { state } = v;
  const $from = state.selection.$from;
  let heading = 0;
  let list: BlockState["list"] = null;
  let quote = false;
  for (let d = $from.depth; d > 0; d--) {
    const node = $from.node(d);
    const name = node.type.name;
    if (name === "heading" && !heading) heading = Number(node.attrs.level) || 1;
    else if (name === "bullet_list") list = "bullet";
    else if (name === "ordered_list") list = "ordered";
    else if (name === "blockquote") quote = true;
    else if ((name === "task_list" || name === "task_list_item") && !list) list = "task";
  }
  const marks: Record<string, boolean> = {};
  const set = state.storedMarks ?? $from.marks();
  for (const m of set) marks[m.type.name] = true;
  return { heading, list, quote, marks };
}

export function selectAll() {
  const v = view();
  if (!v) return;
  v.dispatch(
    v.state.tr.setSelection(
      new TextSelection(v.state.doc.resolve(0), v.state.doc.resolve(v.state.doc.content.size))
    )
  );
  v.focus();
}

/** 剪切选区，返回被剪掉的文本（阅读模式下只复制不删除） */
export function cutSelection(): string {
  const v = view();
  if (!v) return "";
  const { from, to } = v.state.selection;
  if (from === to) return "";
  const text = v.state.doc.textBetween(from, to, "\n", "\n");
  if (v.editable) {
    v.dispatch(v.state.tr.delete(from, to));
    v.focus();
  }
  return text;
}

/** 在光标处插入纯文本 */
export function insertText(text: string): boolean {
  const v = view();
  if (!v || !text) return false;
  if (!v.editable) return false;
  v.dispatch(v.state.tr.insertText(text));
  v.focus();
  return true;
}

/** 选中位置（用于图片、附件插入） */
export function cursorPos(): number | null {
  const v = view();
  if (!v) return null;
  return v.state.selection.from;
}

/** 在光标处插入一张图片（src 用 WebView 能加载的地址） */
export function insertImage(src: string, alt = ""): boolean {
  const v = view();
  if (!v || !src) return false;
  if (!v.editable) return false;
  const schema = v.state.schema;
  const type = schema.nodes.image;
  if (!type) return false;
  try {
    const node = type.create({ src, alt, title: "" });
    const { $from } = v.state.selection;
    let tr = v.state.tr;
    // 标题、引用等块里直接塞图片会破坏块结构：改为在块后面另起一段放图
    const parentName = $from.parent.type.name;
    const isPara = parentName === "paragraph";
    if (!isPara && $from.depth >= 1) {
      const after = $from.after($from.depth);
      tr = tr.insert(after, schema.nodes.paragraph.create(null, node));
    } else {
      tr = tr.replaceSelectionWith(node);
    }
    v.dispatch(tr);
    v.focus();
    return true;
  } catch (e) {
    console.warn("[editor] insert image failed", e);
    return false;
  }
}

/** 在当前块后面插入一个独立的块节点（当前块是空段落时直接把它换掉） */
export function insertBlockNode(name: string, attrs: Record<string, unknown> = {}): boolean {
  const v = view();
  if (!v || !v.editable) return false;
  const type = v.state.schema.nodes[name];
  if (!type) return false;
  try {
    const node = type.create(attrs);
    const { $from } = v.state.selection;
    let tr = v.state.tr;
    let pos = 0;
    if ($from.depth >= 1 && $from.parent.isTextblock && $from.parent.content.size === 0) {
      const start = $from.before($from.depth);
      tr = tr.replaceWith(start, $from.after($from.depth), node);
      pos = start + node.nodeSize;
    } else if ($from.depth >= 1) {
      const at = $from.after($from.depth);
      tr = tr.insert(at, node);
      pos = at + node.nodeSize;
    } else {
      tr = tr.replaceSelectionWith(node);
      pos = tr.selection.to;
    }
    // 卡片后面必须留一个能落光标的空段落：否则光标只能在卡片上下来回跳，
    // 想接着往下写还得先右键「追加换行」（参考 verse：块后自带空段落）
    const after = tr.doc.nodeAt(pos);
    if (!after || !after.isTextblock) {
      const p = v.state.schema.nodes.paragraph?.create();
      if (p) tr = tr.insert(pos, p);
    }
    tr = tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(pos, tr.doc.content.size))));
    v.dispatch(tr);
    v.focus();
    return true;
  } catch (e) {
    console.warn(`[editor] insert ${name} failed`, e);
    return false;
  }
}

export function insertMathBlock(latex = ""): boolean {
  return insertBlockNode("math_block", { value: latex });
}

/** 在光标处插入一个文件附件卡片（图片仍走 insertImage） */
export function insertAttachmentBlock(id: string, name: string): boolean {
  return insertBlockNode("attachment", { id, name });
}

type NodeDomHit = { pos: number; size: number };

/** 按 DOM 实例找到对应节点；NodeView 根节点和内部元素都能匹配 */
function findNodeByDom(dom: HTMLElement | null, nodeNames: readonly string[]): NodeDomHit | null {
  const v = view();
  if (!v || !dom) return null;
  let hit: NodeDomHit | null = null;
  v.state.doc.descendants((node: any, at: number) => {
    if (hit) return false;
    const nodeDom = v.nodeDOM(at) as HTMLElement | null;
    if (nodeNames.includes(node.type.name) && nodeDom && (nodeDom === dom || nodeDom.contains(dom))) {
      hit = { pos: at, size: node.nodeSize };
      return false;
    }
    return true;
  });
  return hit;
}

/** 按 DOM 实例匹配节点并删除；重复插入同一附件/图片时也只删右键点到的那一个 */
function deleteNodeByDom(dom: HTMLElement | null, nodeNames: readonly string[]): boolean {
  const v = view();
  if (!v || !v.editable || !dom) return false;
  const hit = findNodeByDom(dom, nodeNames);
  if (!hit) return false;
  const tr = v.state.tr.delete(hit.pos, hit.pos + hit.size);
  if (tr.doc.childCount === 0) {
    const p = v.state.schema.nodes.paragraph?.create();
    if (p) tr.insert(0, p);
  }
  tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(hit.pos, tr.doc.content.size))));
  v.dispatch(tr);
  v.focus();
  return true;
}

/** 在右键点到的块后面追加一个空行（图片等行内节点按所在的整个段落计算） */
export function appendBreakAfterDom(dom: HTMLElement | null, nodeNames: readonly string[]): boolean {
  const v = view();
  if (!v || !v.editable || !dom) return false;
  const hit = findNodeByDom(dom, nodeNames);
  if (!hit) return false;

  let at = hit.pos + hit.size;
  const node = v.state.doc.nodeAt(hit.pos);
  if (node?.isInline) {
    const $pos = v.state.doc.resolve(hit.pos);
    let depth = 0;
    for (let d = $pos.depth; d > 0; d--) {
      if ($pos.node(d).isTextblock) {
        depth = d;
        break;
      }
    }
    if (!depth) return false;
    at = $pos.after(depth);
  }

  const p = v.state.schema.nodes.paragraph?.create();
  if (!p) return false;
  try {
    const tr = v.state.tr.insert(at, p);
    tr.setSelection(TextSelection.create(tr.doc, at + 1));
    v.dispatch(tr.scrollIntoView());
    v.focus();
  } catch {
    return false;
  }
  return true;
}

/** 在当前光标所在的顶层块后面插入一个空段落，并聚焦过去（Ctrl+Enter 用） */
export function appendParagraphAfterSelection(): boolean {
  const v = view();
  if (!v || !v.editable) return false;
  const sel = v.state.selection;
  const $pos = sel.$to;
  let at: number;
  if ($pos.depth > 0) {
    // 段落、列表、引用、表格等：落到最外层块之后
    at = $pos.after(1);
  } else {
    // 顶层原子节点（公式 / 图表 / 图片）后、或文档末尾
    at = $pos.pos + (sel.empty ? ($pos.nodeAfter?.nodeSize ?? 0) : 0);
  }
  const p = v.state.schema.nodes.paragraph?.create();
  if (!p) return false;
  try {
    const tr = v.state.tr.insert(at, p);
    tr.setSelection(TextSelection.create(tr.doc, at + 1));
    v.dispatch(tr.scrollIntoView());
    v.focus();
  } catch {
    return false;
  }
  return true;
}

/** 在 pos 所在块后面新建一个空段落，并把光标放进去（Ctrl+Enter 从卡片源码区出来时用） */
export function insertParagraphAfterBlock(pos: number): boolean {
  const v = view();
  if (!v) return false;
  const node = v.state.doc.nodeAt(pos);
  if (!node) return false;
  const doc = v.state.doc;
  const at = pos + node.nodeSize;
  // 后面已经有一行空段落（卡片补位用的）就直接落进去，别再多插一行
  const next = doc.nodeAt(at);
  if (next && next.type.name === "paragraph" && next.content.size === 0) {
    v.dispatch(v.state.tr.setSelection(TextSelection.create(doc, at + 1)).scrollIntoView());
    v.focus();
    return true;
  }
  const para = v.state.schema.nodes.paragraph?.create();
  if (!para) return false;
  const tr = v.state.tr.insert(at, para);
  tr.setSelection(TextSelection.create(tr.doc, at + 1));
  v.dispatch(tr.scrollIntoView());
  v.focus();
  return true;
}

/**
 * 删除 pos 处的块节点，光标落到附近的文本块。
 * 删完如果整篇一个块都不剩，补一个空段落；否则 ProseMirror 会停在一个空文档上，
 * 既没有落光标的地方，看起来也不像「空文档」。
 */
export function deleteBlockAt(pos: number): boolean {
  const v = view();
  if (!v) return false;
  const node = v.state.doc.nodeAt(pos);
  if (!node) return false;
  let tr = v.state.tr.delete(pos, pos + node.nodeSize);
  if (tr.doc.childCount === 0) {
    const p = v.state.schema.nodes.paragraph?.create();
    if (p) tr = tr.insert(0, p);
  }
  tr = tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(pos, tr.doc.content.size))));
  v.dispatch(tr.scrollIntoView());
  v.focus();
  return true;
}

/** 从正文删除右键点到的这张附件卡（按 DOM 实例匹配，重复插入同一附件也不会删错） */
export function deleteAttachmentDom(dom: HTMLElement | null): boolean {
  return deleteNodeByDom(dom, ["attachment"]);
}

/** 从正文删除右键点到的图片（按 DOM 实例匹配，附件库原文件仍保留） */
export function deleteImageDom(dom: HTMLElement | null): boolean {
  return deleteNodeByDom(dom, ["image"]);
}

/** 从正文删除右键点到的公式、Mermaid 图或统计图 */
export function deleteContentNodeDom(dom: HTMLElement | null): boolean {
  return deleteNodeByDom(dom, ["math_block", "math_inline", "mermaid_block", "chart_block"]);
}

/** 从正文删除右键点到的代码块（按 DOM 实例匹配） */
export function deleteCodeBlockDom(dom: HTMLElement | null): boolean {
  return deleteNodeByDom(dom, ["code_block"]);
}

/** 从正文删除附件卡（只删文档节点，附件库文件保留）
 *  knownPos 来自右键时 posAtDOM，能精确删掉重复插入的同一附件中的那一张。 */
export function deleteAttachmentNode(id: string, knownPos = -1): boolean {
  const v = view();
  if (!v || !v.editable || !id) return false;
  let pos = -1;
  let size = 1;
  if (knownPos >= 0) {
    const node = v.state.doc.nodeAt(knownPos);
    if (node?.type.name === "attachment" && String(node.attrs.id ?? "") === id) {
      pos = knownPos;
      size = node.nodeSize;
    }
  }
  if (pos < 0) {
    v.state.doc.descendants((node: any, at: number) => {
      if (pos >= 0) return false;
      if (node.type.name === "attachment" && String(node.attrs.id ?? "") === id) {
        pos = at;
        size = node.nodeSize;
        return false;
      }
      return true;
    });
  }
  if (pos < 0) return false;
  const tr = v.state.tr.delete(pos, pos + size);
  if (tr.doc.childCount === 0) {
    const p = v.state.schema.nodes.paragraph?.create();
    if (p) tr.insert(0, p);
  }
  tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(pos, tr.doc.content.size))));
  v.dispatch(tr);
  v.focus();
  return true;
}

export function insertMermaidBlock(code = ""): boolean {
  return insertBlockNode("mermaid_block", { value: code });
}

export function insertChartBlock(spec = ""): boolean {
  return insertBlockNode("chart_block", { value: spec });
}

/** 没有选区时插入一段带链接的文字；有选区时给选区套链接 */
export function insertLink(href: string, label = ""): boolean {
  const v = view();
  if (!v || !href) return false;
  if (!v.editable) return false;
  const linkType = v.state.schema.marks.link;
  if (!linkType) return false;

  // 有选区：直接给选区套链接标记
  if (v.state.selection.from !== v.state.selection.to) {
    return run(toggleLinkCommand, { href });
  }

  const text = (label || href).trim() || href;
  const { from } = v.state.selection;

  // ① 先插纯文本，再对这段范围 addMark：比「带 marks 的 text 节点」稳，
  //    也避开 replaceSelectionWith 会丢标记的边角情况
  try {
    let tr = v.state.tr.insertText(text, from, from);
    tr = tr.addMark(from, from + text.length, linkType.create({ href, title: "" }));
    v.dispatch(tr);
    v.focus();
    if (markHasLink(v.state.doc, from, from + text.length)) return true;
  } catch (e) {
    console.warn("[editor] insert link (mark) failed", e);
  }

  // ② 兜底：把 <a> 丢给 ProseMirror 的 DOM 解析器，走 schema 的 parseDOM 规则
  try {
    const dom = document.createElement("a");
    dom.setAttribute("href", href);
    dom.textContent = text;
    const parser = DOMParser.fromSchema(v.state.schema);
    const parsed = parser.parse(dom);
    const slice = parsed.slice(0, parsed.content.size);
    const pos = v.state.selection.from;
    const tr = v.state.tr.replaceSelection(slice);
    tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(pos + text.length, tr.doc.content.size))));
    v.dispatch(tr);
    v.focus();
    return markHasLink(v.state.doc, pos, pos + text.length);
  } catch (e) {
    console.warn("[editor] insert link (dom) failed", e);
    return false;
  }
}

/** 检查 [from, to) 这段文字上真挂上了 link 标记 */
function markHasLink(doc: any, from: number, to: number): boolean {
  let ok = false;
  doc.nodesBetween(Math.max(0, from), Math.min(doc.content.size, to), (node: any) => {
    if (node.isText && node.marks.some((m: any) => m.type.name === "link")) ok = true;
    return true;
  });
  return ok;
}

/**
 * 把当前段落 / 选区变成任务清单：
 * 先按普通无序列表包一层，再给每个列表项打上 checked 标记（gfm 的勾选框）
 */
export function setTaskList(checked = false): boolean {
  const v0 = view();
  if (!v0 || !v0.editable) return false;
  // 不在列表里就先包成列表
  const startRes = v0.state.selection.$from;
  let inList = false;
  for (let d = startRes.depth; d > 0; d--) {
    const n = startRes.node(d).type.name;
    if (n === "bullet_list" || n === "ordered_list") {
      inList = true;
      break;
    }
  }
  if (!inList) run(wrapInBulletListCommand);

  const v = view();
  if (!v) return false;
  const { $from, $to } = v.state.selection;
  let tr = v.state.tr;
  let n = 0;
  const applyItem = (pos: number, node: any) => {
    if (node.type.name !== "list_item") return;
    if (node.attrs.checked === checked) return;
    tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, checked });
    n++;
  };
  if ($from.pos === $to.pos) {
    // 光标在列表里：只改当前这一项
    for (let d = $from.depth; d > 0; d--) {
      if ($from.node(d).type.name === "list_item") {
        applyItem($from.before(d), $from.node(d));
        break;
      }
    }
  } else {
    v.state.doc.nodesBetween($from.pos, $to.pos, (node: any, pos: number) => {
      applyItem(pos, node);
      return true;
    });
  }
  if (n) v.dispatch(tr);
  v.focus();
  return n > 0;
}

/* ------------------------------ 语音朗读 ------------------------------ */

/** 朗读单元：一段（标题 / 段落 / 列表项 / 引用…）以及它在文档里的位置 */
export type SpeechBlock = { pos: number; text: string };

/** 代码块、表格、纯图片这些不朗读，其余文本块按顺序收集成段 */
export function speechBlocks(): SpeechBlock[] {
  const v = view();
  if (!v) return [];
  const out: SpeechBlock[] = [];
  try {
    v.state.doc.descendants((node: any, pos: number) => {
      const name = node.type.name;
      if (name === "code_block" || name === "table" || name === "math_block") return false;
      if (!node.isTextblock) return true;
      if (node.childCount === 0) return false;
      const text = String(node.textBetween(0, node.content.size, " ", " "))
        .replace(/\s+/g, " ")
        .trim();
      if (text) out.push({ pos, text });
      return false;
    });
  } catch {
    return out;
  }
  return out;
}

let speakingEl: HTMLElement | null = null;

/** 高亮正在朗读的那一段；传 null 清掉。返回该段 DOM，方便调用方滚动 */
export function highlightSpeech(pos: number | null): HTMLElement | null {
  if (speakingEl) {
    speakingEl.classList.remove("tts-speaking");
    speakingEl = null;
  }
  if (pos == null) return null;
  const v = view();
  if (!v) return null;
  let dom: HTMLElement | null = null;
  try {
    dom = v.nodeDOM(pos) as HTMLElement | null;
  } catch {
    dom = null;
  }
  if (!dom || !dom.classList) return null;
  dom.classList.add("tts-speaking");
  speakingEl = dom;
  return dom;
}

