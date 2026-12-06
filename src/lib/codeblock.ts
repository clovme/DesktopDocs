import type { LanguageDescription } from "@codemirror/language";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { EditorView, keymap, lineNumbers } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { $prose } from "@milkdown/kit/utils";
import { Plugin, PluginKey } from "@milkdown/kit/prose/state";
import { Decoration, DecorationSet } from "@milkdown/kit/prose/view";
import { app } from "./store";

/** design/svg/向下.svg：代码块语言按钮的展开箭头 */
const DOWN_ICON =
  '<svg version="1.1" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" aria-hidden="true"><path d="M17.418 6.109c0.272-0.268 0.709-0.268 0.979 0s0.271 0.701 0 0.969l-7.908 7.83c-0.27 0.268-0.707 0.268-0.979 0l-7.908-7.83c-0.27-0.268-0.27-0.701 0-0.969s0.709-0.268 0.979 0l7.419 7.141 7.418-7.141z"></path></svg>';

/**
 * 代码块配色：整体沿用应用自带的深色代码卡，只把语法色提亮。
 * 目标不是复刻某个编辑器主题，而是让 Rust / TS / Python 这类常见代码
 * 在读和写的时候都能一眼分清关键字、函数、字符串、注释和数字。
 */
export const codeHighlight = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier, tags.controlKeyword, tags.operatorKeyword], color: "var(--blk-syn-keyword)" },
  {
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName), tags.function(tags.definition(tags.variableName))],
    color: "var(--blk-syn-fn)",
  },
  { tag: [tags.string, tags.special(tags.string)], color: "var(--blk-syn-string)" },
  { tag: [tags.comment], color: "var(--blk-syn-comment)", fontStyle: "italic" },
  { tag: [tags.number, tags.bool, tags.null], color: "var(--blk-syn-number)" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--blk-syn-type)" },
  { tag: [tags.macroName, tags.annotation], color: "var(--blk-syn-number)" },
  { tag: [tags.propertyName, tags.variableName], color: "var(--blk-syn-var)" },
  { tag: [tags.operator, tags.punctuation, tags.bracket], color: "var(--blk-syn-op)" },
  { tag: [tags.meta], color: "var(--blk-syn-meta)" },
  { tag: [tags.invalid], color: "var(--blk-syn-invalid)" },
]);

export const codeTheme = EditorView.theme(
  {
    "&": {
      backgroundColor: "transparent",
      color: "var(--blk-code-fg)",
      fontSize: "12.5px",
    },
    ".cm-scroller": {
      fontFamily: "var(--mono)",
      lineHeight: "1.72",
      overflow: "auto",
    },
    ".cm-content": {
      padding: "10px 0 12px",
      caretColor: "var(--blk-caret)",
    },
    ".cm-line": {
      padding: "0 18px 0 6px",
    },
    ".cm-gutters": {
      backgroundColor: "transparent",
      color: "var(--blk-code-gutter)",
      border: "none",
      paddingLeft: "12px",
      userSelect: "none",
    },
    ".cm-lineNumbers .cm-gutterElement": {
      minWidth: "22px",
      padding: "0 8px 0 0",
      textAlign: "right",
    },
    ".cm-activeLine": {
      backgroundColor: "var(--blk-code-active)",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "transparent",
      color: "var(--blk-muted)",
    },
    ".cm-selectionBackground, .cm-content ::selection": {
      backgroundColor: "var(--blk-sel) !important",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "var(--blk-caret)",
    },
  },
  { dark: true }
);

/**
 * Ctrl/Cmd+A：先选中当前代码块的全部内容，再按一次才交给 ProseMirror 去全选整篇。
 * 不拦的话第一次按就把整篇文档选走了，想复制一段代码反而要手动拖。
 */
const selectBlockFirst = keymap.of([
  {
    key: "Mod-a",
    run: (v) => {
      const len = v.state.doc.length;
      const { from, to } = v.state.selection.main;
      if (from === 0 && to === len) return false;
      v.dispatch({ selection: { anchor: 0, head: len }, scrollIntoView: true });
      return true;
    },
  },
]);

export const codeBlockOptions = {
  languages: languages as LanguageDescription[],
  extensions: [
    lineNumbers(),
    syntaxHighlighting(codeHighlight),
    codeTheme,
    selectBlockFirst,
    EditorView.contentAttributes.of({ spellcheck: "false", autocapitalize: "off", autocomplete: "off" }),
  ],
  copyText: "复制",
  copyIcon: "",
  expandIcon: DOWN_ICON,
  searchPlaceholder: "搜索或输入语言，回车使用",
  noResultText: "没有匹配项，回车直接使用输入值",
};

/**
 * 阅读模式里初始化的代码块，CodeMirror 会一直保持只读；
 * 切到编辑模式时 ProseMirror 不会重新调用节点视图的 update，
 * 于是一整块代码既不能输入也不能 Ctrl+X。
 *
 * 这里给每个 code_block 挂一个随模式变化的装饰：模式一变，
 * 装饰集合就变了，节点视图会收到一次 update，借机把 CodeMirror
 * 的 readOnly 重新同步到当前编辑状态。
 */
export const codeBlockEditablePlugin = $prose(
  () =>
    new Plugin({
      key: new PluginKey("dd-code-block-editable"),
      props: {
        decorations(state) {
          const list: Decoration[] = [];
          state.doc.descendants((node, pos) => {
            if (node.type.name !== "code_block") return;
            list.push(
              Decoration.node(pos, pos + node.nodeSize, {
                class: `dd-cb-mode-${app.mode}`,
              })
            );
          });
          return DecorationSet.create(state.doc, list);
        },
      },
    })
);
