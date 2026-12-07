/**
 * Mermaid 图表扩展（流程图 / 时序图 / 思维导图 / ER 图 / 甘特图 / 状态图…）
 *
 * 用法跟 Typora 一样：正文里写 ```mermaid 代码块。
 * 开启扩展后，这种代码块会被解析成独立的 mermaid_block 节点，用 Mermaid 画成 SVG；
 * 单击图形可以就地改源码，改完 Ctrl+Enter 保存。关掉扩展时它仍然是普通代码块，一字不差。
 */
import { $nodeSchema, $view } from "@milkdown/kit/utils";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";
import { createCardBar, type CardBar } from "./blockChrome";
import { deleteBlockAt, insertParagraphAfterBlock } from "./editor";
import { mountSourceEditor, type SourceEditorHandle } from "./sourceEditor";

type MermaidApi = typeof import("mermaid")["default"];

let mermaid: MermaidApi | null = null;
let loading: Promise<void> | null = null;
let initedTheme = "";

function currentTheme(): "default" | "dark" {
  // 跟着「内容块主题」走，和正文界面本身的明暗互不影响
  return document.documentElement.dataset.blockTheme === "light" ? "default" : "dark";
}

/** 懒加载 mermaid（它自己就有几 MB，不开这个扩展不会加载） */
function loadMermaid() {
  if (!loading) {
    loading = import("mermaid")
      .then((m) => {
        mermaid = (m as unknown as { default: MermaidApi }).default;
      })
      .catch(() => {
        /* 加载失败就退化成源码显示 */
      });
  }
  return loading;
}

/**
 * 配色跟着卡片底色走。
 * Mermaid 自带的 default 主题是纯白底 + 高饱和节点，放进米色卡片里会「浮」出来，
 * 边框也会因为半透明填色显得发糊；这里把节点、边线、分组框都换成卡片同一族的低饱和灰紫。
 */
const LIGHT_VARS = {
  background: "#f7f6f2",
  primaryColor: "#f2eff9",
  primaryTextColor: "#2c2a3d",
  primaryBorderColor: "#b9b1d0",
  secondaryColor: "#ebe8f5",
  tertiaryColor: "#f8f7fc",
  lineColor: "#948daa",
  textColor: "#2c2a3d",
  mainBkg: "#f2eff9",
  nodeBorder: "#b9b1d0",
  clusterBkg: "#faf9fd",
  clusterBorder: "#e3e0ef",
  titleColor: "#3a3752",
  edgeLabelBackground: "#f7f6f2",
};

const DARK_VARS = {
  background: "#1b1a22",
  primaryColor: "#2b2938",
  primaryTextColor: "#e7e4f2",
  primaryBorderColor: "#4a4661",
  secondaryColor: "#262433",
  tertiaryColor: "#211f2b",
  lineColor: "#6d6885",
  textColor: "#e7e4f2",
  mainBkg: "#2b2938",
  nodeBorder: "#4a4661",
  clusterBkg: "#201e29",
  clusterBorder: "#3a3648",
  titleColor: "#efeef7",
  edgeLabelBackground: "#1b1a22",
};

/** 主题变了要重新 initialize，否则图里还是上一套配色 */
function configureMermaid(api: MermaidApi, theme: "default" | "dark") {
  const vars = theme === "dark" ? DARK_VARS : LIGHT_VARS;
  api.initialize({
    startOnLoad: false,
    securityLevel: "strict",
    theme,
    themeVariables: {
      fontSize: "13px",
      fontFamily: '"Noto Sans SC", "Microsoft YaHei", "PingFang SC", sans-serif',
      ...vars,
    },
    flowchart: { htmlLabels: false, curve: "basis", padding: 12 },
    sequence: { useMaxWidth: true, mirrorActors: false },
    mindmap: { padding: 8 },
    er: { useMaxWidth: true },
    // 甘特图默认把整条时间轴压成 100% 宽，字会小到看不清；给它一个固定宽，宽了就横向滚动
    gantt: { useMaxWidth: false, useWidth: 1400 },
    // Mermaid 12 的 neo 外观会给节点描边加渐变、外圈加浅灰投影，在深色卡片上很花。
    // 这里统一压成 1px 纯色描边、不留投影，读起来简单干净。
    themeCSS: `
      .node rect, .node circle, .node ellipse, .node polygon, .node path {
        filter: none !important;
        stroke: ${vars.nodeBorder} !important;
      }
      .cluster rect {
        filter: none !important;
        stroke: ${vars.clusterBorder} !important;
        rx: 10px;
        ry: 10px;
      }
      .node .label, .edgeLabel { font-weight: 500; }
      .edgePath .path { stroke-width: 1.1px; }
    `,
  });
}

async function ensureMermaid() {
  await loadMermaid();
  if (!mermaid) return null;
  const theme = currentTheme();
  if (initedTheme !== theme) {
    configureMermaid(mermaid, theme);
    initedTheme = theme;
  }
  return mermaid;
}

/**
 * 导出时把正文里所有 ```mermaid 块渲染成静态 SVG。
 * 导出页永远是浅色底，所以这里固定用 default 主题，渲染完再把主题还原。
 */
export async function renderMermaidForExport(
  md: string,
): Promise<{ source: string; svg: string }[]> {
  const blocks: string[] = [];
  const re = /```mermaid[^\n]*\n([\s\S]*?)```/g;
  for (const m of md.matchAll(re)) {
    const src = (m[1] ?? "").replace(/\r\n/g, "\n").trim();
    if (src && !blocks.includes(src)) blocks.push(src);
  }
  if (!blocks.length) return [];

  const api = await ensureMermaid();
  if (!api) return [];
  const keep = currentTheme();
  configureMermaid(api, "default");
  initedTheme = "default";
  const out: { source: string; svg: string }[] = [];
  try {
    for (const source of blocks) {
      try {
        const { svg } = await api.render(`dd-export-mermaid-${++seq}`, source);
        out.push({ source, svg });
      } catch {
        // 单张画不出来就保留源码块，别让整篇导出失败
      }
    }
  } finally {
    configureMermaid(api, keep);
    initedTheme = keep;
  }
  return out;
}

let seq = 0;

/* ------------------------------ 节点 ------------------------------ */

export const mermaidSchema = $nodeSchema("mermaid_block", () => ({
  group: "block",
  atom: true,
  selectable: true,
  draggable: false,
  attrs: { value: { default: "" } },
  parseDOM: [
    {
      tag: "div[data-mermaid]",
      getAttrs: (dom: HTMLElement) => ({ value: dom.dataset.mermaid ?? "" }),
    },
  ],
  toDOM: (node) => [
    "div",
    { class: "md-mermaid", "data-mermaid": node.attrs.value },
    node.attrs.value,
  ],
  parseMarkdown: {
    match: (node) =>
      node.type === "code" && String(node.lang ?? "").trim().toLowerCase().split(/\s+/)[0] === "mermaid",
    runner: (state, node, type) => {
      const value = String(node.value ?? "");
      // 空代码块没有可画的内容：直接丢掉，别在正文里留一张空图表
      if (!value.trim()) return;
      state.addNode(type, { value });
    },
  },
  toMarkdown: {
    match: (node) => node.type.name === "mermaid_block",
    runner: (state, node) => {
      state.addNode("code", undefined, String(node.attrs.value ?? ""), { lang: "mermaid" });
    },
  },
}));

/* ------------------------------ 视图 ------------------------------ */

/** 按首行关键字给出图类型，标题栏上显示成「流程图」「时序图」这类名字 */
function diagramLabel(src: string): string {
  const first = src.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
  if (first === "graph" || first.startsWith("flowchart")) return "流程图";
  if (first.startsWith("sequencediagram")) return "时序图";
  if (first.startsWith("classdiagram")) return "类图";
  if (first.startsWith("statediagram")) return "状态图";
  if (first.startsWith("erdiagram")) return "关系图";
  if (first === "gantt") return "甘特图";
  if (first === "mindmap") return "思维导图";
  if (first === "pie") return "饼图";
  if (first === "timeline") return "时间线";
  if (first === "journey") return "用户旅程";
  if (first === "gitgraph") return "提交图";
  return "Mermaid 图表";
}

const view: NodeViewConstructor = (_node, editorView, getPos) => {
  const dom = document.createElement("div");
  dom.className = "md-diagram md-diagram-mermaid";
  dom.contentEditable = "false";

  let value = String(_node.attrs.value ?? "");
  let editor: SourceEditorHandle | null = null;
  let chrome: CardBar | null = null;
  let destroyed = false;
  let token = 0;
  let previewToken = 0;

  const clearChrome = () => {
    chrome?.destroy();
    chrome = null;
  };

  const showPlaceholder = (target: HTMLElement, text: string, cls = "") => {
    target.innerHTML = "";
    const tip = document.createElement("div");
    tip.className = `md-diagram-hint ${cls}`.trim();
    tip.textContent = text;
    target.appendChild(tip);
  };

  async function render() {
    if (destroyed || editor) return;
    const my = ++token;
    clearChrome();
    dom.textContent = "";

    // 空图也保留标题栏，只把画布换成一行提示
    chrome = createCardBar(diagramLabel(value), () => value);
    dom.appendChild(chrome.el);

    if (!value.trim()) {
      dom.classList.add("is-empty");
      dom.classList.remove("md-diagram-wide");
      const empty = document.createElement("div");
      empty.className = "md-diagram-canvas";
      dom.appendChild(empty);
      showPlaceholder(empty, "点击编辑 Mermaid 源码");
      return;
    }

    dom.classList.remove("is-empty");
    const first = value.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
    dom.classList.toggle("md-diagram-wide", ["gantt", "timeline", "gitgraph"].includes(first));

    const box = document.createElement("div");
    box.className = "md-diagram-canvas";
    dom.appendChild(box);
    showPlaceholder(box, "正在渲染…", "loading");

    try {
      const api = await ensureMermaid();
      if (!api) throw new Error("mermaid 加载失败");
      const { svg } = await api.render(`dd-mermaid-${++seq}`, value);
      if (destroyed || editor || my !== token) return;
      box.innerHTML = svg;
    } catch (e) {
      if (destroyed || editor || my !== token) return;
      box.innerHTML = "";
      const err = document.createElement("div");
      err.className = "md-diagram-hint error";
      err.textContent = `Mermaid 没有画出这张图：${(e as Error)?.message ?? e}`;
      box.appendChild(err);
      const pre = document.createElement("pre");
      pre.textContent = value;
      box.appendChild(pre);
    }
  }

  const startEdit = () => {
    if (!editorView.editable || editor) return;
    clearChrome();
    dom.textContent = "";
    dom.classList.remove("is-empty");

    const finish = (commit: boolean, next: string, enter = false) => {
      if (!editor) return;
      const ed = editor;
      editor = null;
      ed.destroy();
      const pos = typeof getPos === "function" ? getPos() : undefined;
      // 源码被删空：整块删掉。留下空卡片的话正文看着不是空的，还会写回一段空的 ```mermaid
      if (commit && !next.trim() && typeof pos === "number") {
        deleteBlockAt(pos);
        return;
      }
      if (commit && next !== value && typeof pos === "number") {
        editorView.dispatch(editorView.state.tr.setNodeMarkup(pos, undefined, { value: next }));
        if (enter) insertParagraphAfterBlock(pos);
        return;
      }
      render();
      if (enter && typeof pos === "number") insertParagraphAfterBlock(pos);
    };

    /** 空的编辑卡里按退格：整块删掉，别留一张删不掉的空图 */
    const removeSelf = () => {
      const pos = typeof getPos === "function" ? getPos() : undefined;
      if (typeof pos === "number") deleteBlockAt(pos);
    };

    const previewDiagram = async (v: string, host: HTMLElement) => {
      const my = ++previewToken;
      if (!v.trim()) {
        host.textContent = "（还没有内容）";
        return;
      }
      host.textContent = "正在渲染…";
      try {
        const api = await ensureMermaid();
        if (!api) throw new Error("mermaid 加载失败");
        const { svg } = await api.render(`dd-mermaid-preview-${++seq}`, v);
        if (destroyed || !host.isConnected || my !== previewToken) return;
        host.innerHTML = svg;
      } catch (e) {
        if (destroyed || !host.isConnected || my !== previewToken) return;
        host.textContent = `Mermaid 没有画出这张图：${(e as Error)?.message ?? e}`;
      }
    };

    const card = mountSourceEditor({
      title: diagramLabel(value),
      value,
      lang: "mermaid",
      onPreview: (v, host) => void previewDiagram(v, host),
      onCommit: (v, enter) => finish(true, v, enter),
      onCancel: () => finish(false, value),
      onEmptyBackspace: () => removeSelf(),
    });
    dom.appendChild(card.root);
    editor = card;
    card.focusEnd();
  };

  dom.addEventListener("mousedown", (ev) => {
    // 只响应左键；右键留给上下文菜单，不进入编辑
    if (ev.button !== 0) return;
    // 卡片已展开时，卡里的点击让 textarea 自己处理光标定位
    if (editor) return;
    ev.preventDefault();
    ev.stopPropagation();
    startEdit();
  });

  // 内容块主题切换后重画：Mermaid 的颜色写死在 SVG 里
  const themeOb = new MutationObserver(() => {
    initedTheme = "";
    render();
  });
  themeOb.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-block-theme"],
  });

  // 用 setTimeout 而不是 rAF：插入后如果窗口不在前台，rAF 可能一直不回调，会留下空白块
  setTimeout(render, 0);

  // 空的图表块没有任何内容：挂载后自己回收掉。
  // 工具栏/右键插入的都是模板（非空），只有历史数据和异常事务才会出现空卡。
  setTimeout(() => {
    if (destroyed || editor || value.trim() || !editorView.editable) return;
    const pos = typeof getPos === "function" ? getPos() : undefined;
    if (typeof pos === "number") deleteBlockAt(pos);
  }, 0);

  return {
    dom,
    update: (next) => {
      if (next.type !== _node.type) return false;
      const v = String(next.attrs.value ?? "");
      if (v !== value) {
        value = v;
        render();
      }
      return true;
    },
    ignoreMutation: () => true,
    // 源码卡打开时，输入事件不要落到 ProseMirror 手里，否则会把整张图替换成普通文本
    stopEvent: () => !!editor,
    destroy: () => {
      destroyed = true;
      themeOb.disconnect();
      clearChrome();
      editor?.destroy();
      editor = null;
      dom.remove();
    },
  };
};

export const mermaidView = $view(mermaidSchema.node, () => view);

export const mermaidPlugins = [mermaidSchema, mermaidView];
