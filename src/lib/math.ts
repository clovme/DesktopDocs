/**
 * 公式渲染扩展（KaTeX）
 *
 * 只有设置里把「扩展 › 公式渲染」打开时，MilkdownInner 才会 use 这一组插件：
 *   remarkMath      —— 让 Markdown 里的 $…$ / $$…$$ 解析成 mdast 的 inlineMath / math
 *   mathInline/Block—— 把上面两种节点变成 ProseMirror 的原子节点，并且能原样写回 Markdown
 *   mathView        —— 用 KaTeX 画出来；单击还能就地改 LaTeX
 *
 * 关掉时这些插件根本不进编辑器，正文里就还是普通的 $ 文本，跟以前一模一样。
 */
import { $nodeSchema, $remark, $view, $inputRule } from "@milkdown/kit/utils";
import { InputRule } from "@milkdown/kit/prose/inputrules";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";
import remarkMath from "remark-math";
import { mountSourceEditor, type SourceEditorHandle, type SourceEditorTool } from "./sourceEditor";

/* ------------------------------ KaTeX 懒加载 ------------------------------ */

type KatexModule = typeof import("katex");
let katex: KatexModule["default"] | null = null;
let loading: Promise<void> | null = null;

/** 按需拉 katex 与它的样式：没开公式扩展的安装包里不会加载这块 */
function loadKatex() {
  if (!loading) {
    loading = Promise.all([import("katex"), import("katex/dist/katex.min.css")])
      .then(([m]) => {
        katex = ((m as unknown as { default?: KatexModule["default"] }).default ?? m) as KatexModule["default"];
      })
      .catch(() => {
        /* 加载失败就退回显示 LaTeX 原文，不拖垮编辑器 */
      });
  }
  return loading;
}

/* ------------------------------ Markdown 管线 ------------------------------ */

export const mathRemark = $remark("math", () => remarkMath);

/* ------------------------------ 两种节点 ------------------------------ */

/** 行内公式 $…$ */
export const mathInlineSchema = $nodeSchema("math_inline", () => ({
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,
  draggable: false,
  attrs: { value: { default: "" } },
  parseDOM: [
    {
      tag: "span[data-math-inline]",
      getAttrs: (dom: HTMLElement) => ({ value: dom.dataset.mathInline ?? "" }),
    },
  ],
  toDOM: (node) => [
    "span",
    { class: "md-math md-math-inline", "data-math-inline": node.attrs.value },
    node.attrs.value,
  ],
  parseMarkdown: {
    match: (node) => node.type === "inlineMath",
    runner: (state, node, type) => {
      state.addNode(type, { value: String(node.value ?? "") });
    },
  },
  toMarkdown: {
    match: (node) => node.type.name === "math_inline",
    runner: (state, node) => {
      state.addNode("inlineMath", undefined, String(node.attrs.value ?? ""));
    },
  },
}));

/** 块级公式 $$…$$ */
export const mathBlockSchema = $nodeSchema("math_block", () => ({
  group: "block",
  atom: true,
  selectable: true,
  draggable: false,
  attrs: { value: { default: "" } },
  parseDOM: [
    {
      tag: "div[data-math-block]",
      getAttrs: (dom: HTMLElement) => ({ value: dom.dataset.mathBlock ?? "" }),
    },
  ],
  toDOM: (node) => [
    "div",
    { class: "md-math md-math-block", "data-math-block": node.attrs.value },
    node.attrs.value,
  ],
  parseMarkdown: {
    match: (node) => node.type === "math",
    runner: (state, node, type) => {
      state.addNode(type, { value: String(node.value ?? "") });
    },
  },
  toMarkdown: {
    match: (node) => node.type.name === "math_block",
    runner: (state, node) => {
      state.addNode("math", undefined, String(node.attrs.value ?? ""));
    },
  },
}));

/* ------------------------------ 视图（画公式 / 单击改） ------------------------------ */

/** 公式卡标题栏里的快捷插入按钮：点一下把片段塞到光标处，{ } 里留好落点 */
const FORMULA_TOOLS: SourceEditorTool[] = [
  { label: "a/b", title: "分式：\\frac{}{}", insert: "\\frac{}{}", caret: 6 },
  { label: "x²", title: "上标：^{}", insert: "^{}", caret: 2 },
  { label: "x₂", title: "下标：_{}", insert: "_{}", caret: 2 },
  { label: "√", title: "平方根：\\sqrt{}", insert: "\\sqrt{}", caret: 6 },
  { label: "∑", title: "求和：\\sum_{}^{}", insert: "\\sum_{}^{}", caret: 6 },
  { label: "∫", title: "积分：\\int_{}^{}", insert: "\\int_{}^{}", caret: 6 },
  { label: "lim", title: "极限：\\lim_{x \\to 0}", insert: "\\lim_{x \\to 0}", caret: 6 },
  { label: "( )", title: "自适应括号：\\left(\\right)", insert: "\\left(\\right)", caret: 6 },
  { label: "|x|", title: "绝对值：\\left|\\right|", insert: "\\left|\\right|", caret: 6 },
  { label: "≤", title: "小于等于：\\leq", insert: "\\leq " },
  { label: "α", title: "希腊字母：\\alpha", insert: "\\alpha " },
  { label: "π", title: "圆周率：\\pi", insert: "\\pi " },
  { label: "∞", title: "无穷：\\infty", insert: "\\infty " },
  { label: "→", title: "箭头：\\to", insert: "\\to " },
  { label: "[矩阵]", title: "方括号 3×3 矩阵", insert: "\\begin{bmatrix}\n2 & 4 & 6 \\\\\n8 & 10 & 12 \\\\\n14 & 16 & 18 \\\\\n\\end{bmatrix}", caret: 16 },
  { label: "(矩阵)", title: "圆括号 3×2 矩阵", insert: "\\begin{pmatrix}\n1 & 2 \\\\\n3 & 4 \\\\\n3 & 4 \\\\\n\\end{pmatrix}", caret: 16 },
  { label: "换行", title: "公式内换行：\\\\（另起一行）", insert: "\\\\\n" },
];

function mathView(block: boolean): NodeViewConstructor {
  return (node, view, getPos) => {
    const dom = document.createElement(block ? "div" : "span");
    dom.className = `md-math ${block ? "md-math-block" : "md-math-inline"}`;
    dom.contentEditable = "false";

    let cur = node;
    let value = String(node.attrs.value ?? "");
    let editor: SourceEditorHandle | HTMLTextAreaElement | null = null;
    let destroyed = false;

    const render = () => {
      if (destroyed || editor) return;
      dom.textContent = "";
      dom.classList.toggle("md-math-empty", !value.trim());
      if (!value.trim()) {
        dom.textContent = "点击编辑公式";
        return;
      }
      if (katex) {
        try {
          katex.render(value, dom, {
            displayMode: block || value.includes("\n"),
            throwOnError: false,
            strict: "ignore",
            trust: false,
          });
        } catch {
          dom.textContent = value;
        }
      } else {
        dom.textContent = value;
        loadKatex().then(() => {
          if (katex) render();
        });
      }
    };

    //** 单击就地改 LaTeX：块级公式是源码 + 实时预览卡片，行内公式保持轻量输入框 */
    const startEdit = () => {
      if (!view.editable || editor) return;
      dom.textContent = "";

      const finish = (commit: boolean, next: string) => {
        if (!editor) return;
        const ed = editor;
        editor = null;
        if (ed instanceof HTMLElement) ed.remove();
        else ed.destroy();
        const pos = typeof getPos === "function" ? getPos() : undefined;
        if (commit && next !== value && typeof pos === "number") {
          view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { value: next }));
          return; // update() 会带着新值重画
        }
        render();
      };

      /** 空的编辑卡里按退格：整块删掉，别留一张删不掉的空卡 */
      const removeSelf = () => {
        const pos = typeof getPos === "function" ? getPos() : undefined;
        if (typeof pos !== "number") return;
        const node = view.state.doc.nodeAt(pos);
        if (!node) return;
        view.dispatch(view.state.tr.delete(pos, pos + node.nodeSize).scrollIntoView());
        view.focus();
      };

      const previewMath = async (v: string, host: HTMLElement) => {
        if (!v.trim()) {
          host.textContent = "（还没有内容）";
          return;
        }
        host.textContent = v;
        if (!katex) await loadKatex();
        if (destroyed || !host.isConnected || !katex) return;
        host.textContent = "";
        try {
          katex.render(v, host, {
            displayMode: true,
            throwOnError: false,
            strict: "ignore",
            trust: false,
          });
        } catch {
          host.textContent = v;
        }
      };

      if (block) {
        const card = mountSourceEditor({
          title: "公式",
          tag: "$$",
          value,
          minRows: 4,
          tools: FORMULA_TOOLS,
          onPreview: (v, host) => void previewMath(v, host),
          onCommit: (v) => finish(true, v),
          onCancel: () => finish(false, value),
          onEmptyBackspace: () => removeSelf(),
        });
        dom.appendChild(card.root);
        editor = card;
        card.area.focus();
        card.area.setSelectionRange(card.area.value.length, card.area.value.length);
        return;
      }

      const area = document.createElement("textarea");
      area.className = "md-math-edit";
      area.value = value;
      area.rows = 1;
      area.spellcheck = false;
      dom.appendChild(area);
      editor = area;
      area.focus();
      area.select();

      area.addEventListener("blur", () => finish(true, area.value));
      area.addEventListener("keydown", (ev) => {
        ev.stopPropagation();
        if (ev.key === "Escape") {
          ev.preventDefault();
          finish(false, value);
        } else if (ev.key === "Enter" && !ev.shiftKey) {
          ev.preventDefault();
          finish(true, area.value);
        }
      });
      // 编辑框里的粘贴、输入不要冒泡给编辑器
      area.addEventListener("paste", (ev) => ev.stopPropagation());
      area.addEventListener("input", (ev) => ev.stopPropagation());
    };

    dom.addEventListener(block ? "mousedown" : "dblclick", (ev) => {
      // 只响应左键；右键留给上下文菜单，不进入编辑
      if ((ev as MouseEvent).button !== 0) return;
      // 编辑卡里的鼠标点击交给 textarea 自己定位光标，别在这里 preventDefault
      if (editor) return;
      ev.preventDefault();
      ev.stopPropagation();
      startEdit();
    });

    render();

    return {
      dom,
      update: (next) => {
        if (next.type !== cur.type) return false;
        cur = next;
        const v = String(next.attrs.value ?? "");
        if (v !== value) {
          value = v;
          render();
        }
        return true;
      },
      // 编辑卡打开时，里面的键盘 / 输入 / 鼠标事件全部由 textarea 自己处理。
      // 不挡住的话，ProseMirror 会把正在输入的字符当成对当前公式节点的替换，
      // 结果就是「公式一打字就没了，变成普通文本」。
      stopEvent: () => !!editor,
      ignoreMutation: () => true,
      destroy: () => {
        destroyed = true;
        if (editor) {
          if (editor instanceof HTMLElement) editor.remove();
          else editor.destroy();
          editor = null;
        }
        dom.remove();
      },
    };
  };
}

export const mathInlineView = $view(mathInlineSchema.node, () => mathView(false));
export const mathBlockView = $view(mathBlockSchema.node, () => mathView(true));

/* ------------------------------ 打字即转：$x$ ------------------------------ */

/** 正文里敲完 $x$ 立刻变成公式节点（块级 $$…$$ 用工具栏插，或重开文档时解析） */
export const mathInlineInput = $inputRule((ctx) => {
  return new InputRule(/(?<![\\$])\$([^$\n]+)\$$/, (state, match, start, end) => {
    const latex = (match[1] ?? "").trim();
    if (!latex) return null;
    return state.tr.replaceWith(start, end, mathInlineSchema.type(ctx).create({ value: latex }));
  });
});

/** 一次性交给 MilkdownInner 的插件清单 */
export const mathPlugins = [
  mathRemark,
  mathInlineSchema,
  mathBlockSchema,
  mathInlineView,
  mathBlockView,
  mathInlineInput,
];
