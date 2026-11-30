import type { LanguageDescription } from "@codemirror/language";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { EditorView, lineNumbers } from "@codemirror/view";
import { tags } from "@lezer/highlight";

/**
 * 代码块配色：整体沿用应用自带的深色代码卡，只把语法色提亮。
 * 目标不是复刻某个编辑器主题，而是让 Rust / TS / Python 这类常见代码
 * 在读和写的时候都能一眼分清关键字、函数、字符串、注释和数字。
 */
const codeHighlight = HighlightStyle.define([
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

const codeTheme = EditorView.theme(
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

export const codeBlockOptions = {
  languages: languages as LanguageDescription[],
  extensions: [
    lineNumbers(),
    syntaxHighlighting(codeHighlight),
    codeTheme,
    EditorView.contentAttributes.of({ spellcheck: "false", autocapitalize: "off", autocomplete: "off" }),
  ],
  copyText: "复制代码",
  copyIcon: "",
};
