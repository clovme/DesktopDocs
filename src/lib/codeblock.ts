import type { LanguageDescription } from "@codemirror/language";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { EditorView, keymap, lineNumbers } from "@codemirror/view";
import { tags } from "@lezer/highlight";

/** design/svg/向下.svg：代码块语言按钮的展开箭头 */
const DOWN_ICON =
  '<svg version="1.1" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" aria-hidden="true"><path d="M17.418 6.109c0.272-0.268 0.709-0.268 0.979 0s0.271 0.701 0 0.969l-7.908 7.83c-0.27 0.268-0.707 0.268-0.979 0l-7.908-7.83c-0.27-0.268-0.27-0.701 0-0.969s0.709-0.268 0.979 0l7.419 7.141 7.418-7.141z"></path></svg>';

/**
 * 代码块配色：整体沿用应用自带的深色代码卡，只把语法色提亮。
 * 目标不是复刻某个编辑器主题，而是让 Rust / TS / Python 这类常见代码
 * 在读和写的时候都能一眼分清关键字、函数、字符串、注释和数字。
 */
export const codeHighlight = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier, tags.controlKeyword, tags.operatorKeyword], color: "#ff9d76" },
  {
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName), tags.function(tags.definition(tags.variableName))],
    color: "#82aaff",
  },
  { tag: [tags.string, tags.special(tags.string)], color: "#a8e6a1" },
  { tag: [tags.comment], color: "#6f7082", fontStyle: "italic" },
  { tag: [tags.number, tags.bool, tags.null], color: "#f5c76b" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "#7dd3fc" },
  { tag: [tags.macroName, tags.annotation], color: "#f5c76b" },
  { tag: [tags.propertyName, tags.variableName], color: "#d8d6e3" },
  { tag: [tags.operator, tags.punctuation, tags.bracket], color: "#a6a3b6" },
  { tag: [tags.meta], color: "#b8a8ff" },
  { tag: [tags.invalid], color: "#ff6b81" },
]);

export const codeTheme = EditorView.theme(
  {
    "&": {
      backgroundColor: "transparent",
      color: "#e8e6f0",
      fontSize: "12.5px",
    },
    ".cm-scroller": {
      fontFamily: "var(--mono)",
      lineHeight: "1.72",
      overflow: "auto",
    },
    ".cm-content": {
      padding: "10px 0 12px",
      caretColor: "#c9b8ff",
    },
    ".cm-line": {
      padding: "0 18px 0 6px",
    },
    ".cm-gutters": {
      backgroundColor: "transparent",
      color: "#5e5c6d",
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
      backgroundColor: "rgba(255, 255, 255, 0.028)",
    },
    ".cm-activeLineGutter": {
      backgroundColor: "transparent",
      color: "#9592a6",
    },
    ".cm-selectionBackground, .cm-content ::selection": {
      backgroundColor: "rgba(140, 124, 255, 0.26) !important",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "#c9b8ff",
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
  copyText: "复制代码",
  copyIcon: "",
  expandIcon: DOWN_ICON,
  searchPlaceholder: "搜索或输入语言，回车使用",
  noResultText: "没有匹配项，回车直接使用输入值",
};
