/**
 * 图表 / 公式的「源码 + 实时预览」编辑卡。
 *
 * 单击块后展开一块卡片：
 *   顶部：类型、源码标签、失焦提示与「取消」
 *   中间：带语法高亮的源码编辑区（CodeMirror）
 *   下方：边打字边重画的预览
 * 失焦自动提交，Ctrl+Enter 立刻提交，Esc 取消。
 * 不再放「保存」按钮：失焦就会写回，那个按钮只会让人以为不点就不保存。
 */

import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { EditorView, drawSelection, keymap } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { HighlightStyle, StreamLanguage, syntaxHighlighting, type StreamParser } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { tags } from "@lezer/highlight";
import { createCardBar } from "./blockChrome";

export type SourceEditorTool = {
  /** 按钮上显示的短标签，如 a/b、√、∑ */
  label: string;
  /** 悬停提示，写清楚会插入什么 LaTeX */
  title: string;
  /** 真正插入的 LaTeX 片段 */
  insert: string;
  /** 插入后光标放在片段内的哪个偏移；不填就放在末尾 */
  caret?: number;
};

/** 源码框使用的语言：公式是 LaTeX，图表配置是 key: value，Mermaid 是自绘的轻量高亮 */
export type SourceLang = "latex" | "yaml" | "mermaid";

/** 一组同类的快捷插入按钮，如公式的「结构」「算符」「集合」 */
export type SourceEditorToolGroup = {
  title: string;
  items: SourceEditorTool[];
};

export type SourceEditorOptions = {
  /** 卡片标题，如「公式」「Mermaid 图表」「统计图」 */
  title?: string;
  value: string;
  /** 源码语法高亮用哪种语言；不填就不高亮 */
  lang?: SourceLang;
  /** 按用途分组的快捷插入按钮，公式的结构条用它 */
  toolGroups?: SourceEditorToolGroup[];
  /** 把 value 画进 host；实现方自己防抖与防竞态 */
  onPreview: (value: string, host: HTMLElement) => void;
  onCommit: (value: string, enter: boolean) => void;
  onCancel: () => void;
  /**
   * 源码框是空的时候按了退格 / 删除。
   *
   * 空的编辑卡里退格什么也删不掉，块却还在，就成了「一张删不掉的空图」。
   * 交给实现方把这一块整体删掉。
   */
  onEmptyBackspace?: () => void;
};

export type SourceEditorHandle = {
  root: HTMLElement;
  view: EditorView;
  /** 打开时把光标放到源码末尾 */
  focusEnd: () => void;
  destroy: () => void;
};

/* ==========================================================================
   Mermaid 轻量语法高亮
   CodeMirror 没有现成的 Mermaid 语言，这里只认关键字、注释、字符串、
   箭头与数字，够看清结构就行，不追求完整语法树。
   ========================================================================== */

const MERMAID_KEYWORDS = new Set([
  "graph",
  "flowchart",
  "sequenceDiagram",
  "classDiagram",
  "classDiagram-v2",
  "stateDiagram",
  "stateDiagram-v2",
  "erDiagram",
  "journey",
  "gantt",
  "pie",
  "quadrantChart",
  "requirementDiagram",
  "gitGraph",
  "mindmap",
  "timeline",
  "sankey-beta",
  "xychart-beta",
  "block-beta",
  "packet-beta",
  "architecture-beta",
  "C4Context",
  "subgraph",
  "end",
  "direction",
  "participant",
  "actor",
  "note",
  "loop",
  "alt",
  "else",
  "opt",
  "par",
  "and",
  "rect",
  "critical",
  "break",
  "activate",
  "deactivate",
  "autonumber",
  "title",
  "section",
  "dateFormat",
  "axisFormat",
  "todayMarker",
  "class",
  "classDef",
  "click",
  "style",
  "linkStyle",
  "state",
  "as",
]);

const mermaidParser: StreamParser<Record<string, never>> = {
  startState: () => ({}),
  token(stream) {
    // %% 注释（包括 %%{init: ...}%% 指令）整行染灰
    if (stream.sol() && stream.match(/^\s*%%/)) {
      stream.skipToEnd();
      return "comment";
    }
    if (stream.eatSpace()) return null;
    if (stream.match(/^%%.*/)) return "comment";
    if (stream.match(/^"[^"\n]*"?/)) return "string";
    // 连线上的 |文字| 标签
    if (stream.match(/^\|[^|\n]*\|?/)) return "string";
    // 节点文字整体染色：A[开始]、B{条件判断}、C(处理)
    if (stream.match(/^("[^"\n]*"|\[[^\]\n]*\]|\{[^}\n]*\}|\([^)\n]*\))/)) return "string";
    // 箭头与连线：长的放前面，否则 --> 会被 -- 先吃掉
    if (stream.match(/^(?:<-->|<--|-->|---|==>|-.->|~~~|~~|--|==|-\.)/)) return "operator";
    if (stream.match(/^\d+(?:\.\d+)?/)) return "number";
    if (stream.match(/^[A-Za-z_][\w-]*/)) {
      return MERMAID_KEYWORDS.has(stream.current()) ? "keyword" : "variableName";
    }
    if (stream.match(/^[{}()[\]]/)) return "bracket";
    if (stream.match(/^[;:]/)) return "punctuation";
    stream.next();
    return null;
  },
};

const mermaidLanguage = StreamLanguage.define({
  ...mermaidParser,
  tokenTable: {
    // 流程图的节点 id（A、B、TD）用函数色，别和正文一个颜色
    variableName: tags.function(tags.variableName),
  },
});

/* ==========================================================================
   源码语言补充配色
   正文代码块的配色只覆盖常见编程语言：LaTeX 的 \命令 落在 tagName 上，
   YAML 的键落在 propertyName 上，这里补上颜色，避免整段看起来一个色。
   ========================================================================== */

const sourceHighlight = HighlightStyle.define([
  {
    tag: [
      tags.keyword,
      tags.modifier,
      tags.controlKeyword,
      tags.operatorKeyword,
      // LaTeX 的 \命令 与 \begin 环境都在这两类里
      tags.tagName,
      tags.typeName,
      tags.className,
      tags.namespace,
    ],
    color: "var(--blk-syn-keyword)",
  },
  {
    tag: [
      tags.function(tags.variableName),
      tags.function(tags.propertyName),
      tags.function(tags.definition(tags.variableName)),
      tags.attributeName,
    ],
    color: "var(--blk-syn-fn)",
  },
  { tag: [tags.string, tags.special(tags.string), tags.literal], color: "var(--blk-syn-string)" },
  { tag: [tags.comment], color: "var(--blk-syn-comment)", fontStyle: "italic" },
  {
    tag: [tags.number, tags.bool, tags.null, tags.atom, tags.labelName],
    color: "var(--blk-syn-number)",
  },
  { tag: [tags.propertyName, tags.variableName], color: "var(--blk-syn-var)" },
  { tag: [tags.operator, tags.punctuation, tags.bracket], color: "var(--blk-syn-op)" },
  { tag: [tags.meta, tags.annotation, tags.macroName], color: "var(--blk-syn-meta)" },
  { tag: [tags.invalid], color: "var(--blk-syn-invalid)" },
]);

/* ==========================================================================
   编辑区主题：沿用正文代码块的深色底与同一套高亮配色
   ========================================================================== */

const sourceTheme = EditorView.theme(
  {
    "&": {
      backgroundColor: "transparent",
      color: "var(--blk-code-fg)",
      fontSize: "12.5px",
    },
    ".cm-scroller": {
      fontFamily: "var(--mono-font, \"JetBrains Mono\", Consolas, monospace)",
      lineHeight: "1.75",
      overflow: "auto",
      // 源码框最多露 10 行，再多就在框内滚动；内容少时按实际行数收缩
      maxHeight: "calc(12.5px * 1.75 * 10 + 28px)",
    },
    ".cm-content": {
      padding: "14px 16px",
      caretColor: "var(--blk-caret)",
    },
    ".cm-line": {
      padding: "0",
    },
    ".cm-cursor, .cm-dropCursor": {
      borderLeftColor: "var(--blk-caret)",
    },
    "&.cm-focused": {
      outline: "none",
    },
    ".cm-selectionBackground, .cm-content ::selection": {
      backgroundColor: "var(--blk-sel) !important",
    },
    "&.cm-focused .cm-selectionBackground": {
      backgroundColor: "var(--blk-sel) !important",
    },
    ".cm-placeholder": {
      color: "var(--blk-muted)",
    },
  },
  { dark: true }
);

/** 语言包按需异步加载；加载失败就退回纯文本，不影响编辑 */
async function loadLanguage(kind: SourceLang): Promise<Extension> {
  if (kind === "mermaid") return mermaidLanguage;
  const name = kind === "latex" ? "LaTeX" : "YAML";
  const desc = languages.find((l) => l.name === name);
  if (!desc) return [];
  try {
    return await desc.load();
  } catch {
    return [];
  }
}

export function mountSourceEditor(o: SourceEditorOptions): SourceEditorHandle {
  const root = document.createElement("div");
  root.className = "md-src-edit";

  // 标题栏和预览卡保持一致：左侧圆点，右侧类型名与「复制」
  const bar = createCardBar(o.title ?? "源码编辑", () => view.state.doc.toString());

  const body = document.createElement("div");
  body.className = "md-src-body";

  const codeHost = document.createElement("div");
  codeHost.className = "md-src-code";

  const preview = document.createElement("div");
  preview.className = "md-src-preview";
  const label = document.createElement("div");
  label.className = "md-src-preview-label";
  const labelText = document.createElement("span");
  labelText.textContent = "实时预览";
  label.append(labelText);
  const host = document.createElement("div");
  host.className = "md-src-preview-body";
  preview.append(label, host);

  body.append(codeHost, preview);
  root.append(bar.el, body);

  let closed = false;
  let timer = 0;

  const runPreview = () => {
    if (closed) return;
    o.onPreview(view.state.doc.toString(), host);
  };

  const schedulePreview = () => {
    if (closed) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(runPreview, 260);
  };

  const closeWith = (commit: boolean, enter = false) => {
    if (closed) return;
    closed = true;
    window.clearTimeout(timer);
    const value = view.state.doc.toString();
    if (commit) o.onCommit(value, enter);
    else o.onCancel();
  };

  /** 空的源码框再按退格：这一块本来就没内容，该消失的是块本身 */
  const emptyBackspace = (v: EditorView) => {
    if (!o.onEmptyBackspace || v.composing) return false;
    if (v.state.doc.length > 0) return false;
    closed = true;
    window.clearTimeout(timer);
    // 等这次按键处理完再删除节点，避免在 CodeMirror 自己的回调里把它销毁
    queueMicrotask(() => o.onEmptyBackspace?.());
    return true;
  };

  const langCompartment = new Compartment();
  // Mermaid 的语法是内置的轻量解析器，直接同步挂上，避免打开编辑卡的瞬间没高亮
  const syncLang = o.lang === "mermaid" ? mermaidLanguage : [];

  const view = new EditorView({
    parent: codeHost,
    state: EditorState.create({
      doc: o.value,
      extensions: [
        history(),
        drawSelection(),
        EditorView.lineWrapping,
        syntaxHighlighting(sourceHighlight),
        sourceTheme,
        langCompartment.of(syncLang),
        keymap.of([
          {
            key: "Escape",
            run: () => {
              closeWith(false);
              return true;
            },
          },
          {
            key: "Mod-Enter",
            run: () => {
              closeWith(true, true);
              return true;
            },
          },
          { key: "Backspace", run: emptyBackspace },
          { key: "Delete", run: emptyBackspace },
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.updateListener.of((u) => {
          if (closed || !u.docChanged) return;
          root.classList.add("dirty");
          schedulePreview();
        }),
      ],
    }),
  });

  if (o.lang && o.lang !== "mermaid") {
    void loadLanguage(o.lang).then((ext) => {
      if (closed) return;
      try {
        view.dispatch({ effects: langCompartment.reconfigure(ext) });
      } catch {
        /* 编辑器已经销毁时忽略 */
      }
    });
  }

  // 插入片段：默认把光标放进第一个空槽 {}，没有空槽就停在末尾
  const insertSnippet = (text: string, caret?: number) => {
    const sel = view.state.selection.main;
    let offset = caret;
    if (offset == null) {
      const hole = text.indexOf("{}");
      offset = hole >= 0 ? hole + 1 : text.length;
    }
    view.dispatch({
      changes: { from: sel.from, to: sel.to, insert: text },
      selection: { anchor: sel.from + offset },
      scrollIntoView: true,
    });
    view.focus();
  };

  // 公式结构条：一行分组标签 + 一行当前组符号。
  // 六十多个符号平铺会占据好几行，比公式本身还高，分组后只需记住在哪个标签下。
  if (o.toolGroups?.length) {
    const groups = o.toolGroups;
    let active = 0;

    const fx = document.createElement("div");
    fx.className = "md-src-fx";

    const tabs = document.createElement("div");
    tabs.className = "md-src-fx-tabs";
    tabs.setAttribute("role", "tablist");

    const items = document.createElement("div");
    items.className = "md-src-fx-items";
    items.setAttribute("role", "toolbar");
    items.setAttribute("aria-label", "插入公式");

    const toolButton = (label: string, title: string, text: string, caret?: number) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "md-src-tool";
      btn.textContent = label;
      btn.title = title;
      btn.tabIndex = -1;
      // 不抢编辑区焦点，否则点一下按钮就先触发 focusout 自动提交
      btn.addEventListener("mousedown", (ev) => ev.preventDefault());
      btn.addEventListener("click", () => {
        if (closed) return;
        insertSnippet(text, caret);
      });
      return btn;
    };

    const tabButtons: HTMLButtonElement[] = [];
    const renderItems = () => {
      tabButtons.forEach((btn, i) => btn.classList.toggle("on", i === active));
      const group = groups[active];
      items.replaceChildren(
        ...(group?.items ?? []).map((tool) => toolButton(tool.label, tool.title, tool.insert, tool.caret))
      );
    };

    groups.forEach((group, index) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "md-src-fx-tab";
      btn.textContent = group.title;
      btn.tabIndex = -1;
      btn.setAttribute("role", "tab");
      btn.addEventListener("mousedown", (ev) => ev.preventDefault());
      btn.addEventListener("click", () => {
        if (closed || index === active) return;
        active = index;
        renderItems();
      });
      tabButtons.push(btn);
      tabs.append(btn);
    });

    // 换行不属于任何一组：矩阵、分段里随时要用，钉在标签后面
    const sep = document.createElement("span");
    sep.className = "md-src-fx-sep";
    const newline = toolButton("\\\\", "换行 \\\\（另起一行）", "\\\\\n");
    newline.classList.add("md-src-fx-newline");
    tabs.append(sep, newline);

    fx.append(tabs, items);
    root.insertBefore(fx, body);
    renderItems();
  }

  // 卡片内的鼠标事件不要冒泡给 ProseMirror，否则它会抢焦点，编辑区刚点下去就失焦保存
  for (const type of ["mousedown", "click", "dblclick"]) {
    root.addEventListener(type, (ev) => ev.stopPropagation());
  }
  // 编辑区里的键盘 / 输入 / 输入法事件都不要冒泡给 ProseMirror 与全局快捷键
  for (const type of [
    "keydown",
    "keypress",
    "keyup",
    "input",
    "paste",
    "cut",
    "copy",
    "beforeinput",
    "compositionstart",
    "compositionupdate",
    "compositionend",
  ]) {
    root.addEventListener(type, (ev) => ev.stopPropagation());
  }
  // 焦点离开整张卡片才提交；切到别的 App（窗口本身失焦）不算离开
  root.addEventListener("focusout", (ev) => {
    if (closed) return;
    const next = ev.relatedTarget as Node | null;
    if (next && root.contains(next)) return;
    if (!document.hasFocus()) return;
    window.clearTimeout(timer);
    closeWith(true);
  });

  const focusEnd = () => {
    const len = view.state.doc.length;
    view.dispatch({ selection: { anchor: len } });
    view.focus();
  };

  // 首屏：用 setTimeout 而不是 rAF，窗口不在前台时 rAF 可能不回调，预览会一直空着
  window.setTimeout(() => {
    if (closed) return;
    runPreview();
  }, 0);

  // 点预览区域不抢焦点，方便边看边改
  preview.addEventListener("mousedown", (ev) => ev.preventDefault());

  return {
    root,
    view,
    focusEnd,
    destroy: () => {
      closed = true;
      window.clearTimeout(timer);
      bar.destroy();
      view.destroy();
      root.remove();
    },
  };
}
