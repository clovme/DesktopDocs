/**
 * 当前活动编辑器的总线：把 Milkdown 实例交给外层组件使用。
 * 切换文档时 MilkdownInner 会重建，这里同步最新的实例。
 */
import { markRaw, shallowRef, toRaw } from "vue";
import { editorViewCtx } from "@milkdown/kit/core";
import { callCommand } from "@milkdown/kit/utils";
import { TextSelection } from "@milkdown/kit/prose/state";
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

export function selectionInfo(): { text: string; empty: boolean } {
  const v = view();
  if (!v) return { text: "", empty: true };
  const { from, to } = v.state.selection;
  if (from === to) return { text: "", empty: true };
  return { text: v.state.doc.textBetween(from, to, "\n", "\n"), empty: false };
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

/** 没有选区时插入一段带链接的文字；有选区时给选区套链接 */
export function insertLink(href: string, label = ""): boolean {
  const v = view();
  if (!v || !href) return false;
  if (!v.editable) return false;
  const mark = v.state.schema.marks.link;
  if (!mark) return false;
  try {
    if (v.state.selection.from !== v.state.selection.to) {
      return run(toggleLinkCommand, { href });
    }
    const text = v.state.schema.text(label || href, [mark.create({ href, title: "" })]);
    v.dispatch(v.state.tr.replaceSelectionWith(text));
    v.focus();
    return true;
  } catch (e) {
    console.warn("[editor] insert link failed", e);
    return false;
  }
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
