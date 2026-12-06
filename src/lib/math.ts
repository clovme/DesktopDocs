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
import { createCardBar, type CardBar } from "./blockChrome";
import { insertParagraphAfterBlock } from "./editor";
import { mountSourceEditor, type SourceEditorHandle, type SourceEditorToolGroup } from "./sourceEditor";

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

/**
 * 公式结构条：按用途分组，一组一行。
 *
 * 模板统一写成带空槽的形式（\frac{}{}）：插入后光标落在第一个 {} 里，
 * 直接敲内容，不用先把示例字母删掉。
 */
const FORMULA_GROUPS: SourceEditorToolGroup[] = [
  {
    title: "结构",
    items: [
      { label: "a/b", title: "分式 \\frac{}{}", insert: "\\frac{}{}" },
      { label: "√", title: "平方根 \\sqrt{}", insert: "\\sqrt{}" },
      { label: "ⁿ√", title: "n 次根 \\sqrt[n]{}", insert: "\\sqrt[n]{}" },
      { label: "x²", title: "上标 x^{}", insert: "^{}" },
      { label: "x₂", title: "下标 x_{}", insert: "_{}" },
      { label: "( )", title: "自适应圆括号 \\left(\\right)", insert: "\\left(\\right)" },
      { label: "[ ]", title: "自适应方括号 \\left[\\right]", insert: "\\left[\\right]" },
      { label: "{ }", title: "自适应花括号 \\left\\{\\right\\}", insert: "\\left\\{\\right\\}" },
      { label: "|x|", title: "绝对值 / 范数 \\left|\\right|", insert: "\\left|\\right|" },
      { label: "⌈⌉", title: "向上取整", insert: "\\left\\lceil\\right\\rceil" },
      { label: "⌊⌋", title: "向下取整", insert: "\\left\\lfloor\\right\\rfloor" },
    ],
  },
  {
    title: "算符",
    items: [
      { label: "∑", title: "求和 \\sum_{}^{}", insert: "\\sum_{}^{}" },
      { label: "∏", title: "连乘 \\prod_{}^{}", insert: "\\prod_{}^{}" },
      { label: "∫", title: "积分 \\int_{}^{}", insert: "\\int_{}^{}" },
      { label: "∬", title: "二重积分 \\iint_{}^{}", insert: "\\iint_{}^{}" },
      { label: "∭", title: "三重积分 \\iiint_{}^{}", insert: "\\iiint_{}^{}" },
      { label: "∮", title: "环路积分 \\oint_{}^{}", insert: "\\oint_{}^{}" },
      { label: "lim", title: "极限 \\lim_{x\\to0}", insert: "\\lim_{x \\to 0}" },
    ],
  },
  {
    title: "函数",
    items: [
      { label: "d/dx", title: "导数 \\frac{d}{dx}", insert: "\\frac{d}{dx}" },
      { label: "∂/∂x", title: "偏导 \\frac{\\partial}{\\partial x}", insert: "\\frac{\\partial}{\\partial x}" },
      { label: "log", title: "对数 \\log_{}^{}", insert: "\\log_{}^{}" },
      { label: "ln", title: "自然对数 \\ln", insert: "\\ln " },
      { label: "sin", title: "正弦 \\sin", insert: "\\sin " },
      { label: "cos", title: "余弦 \\cos", insert: "\\cos " },
      { label: "tan", title: "正切 \\tan", insert: "\\tan " },
    ],
  },
  {
    title: "符号",
    items: [
      { label: "⋅", title: "点乘 \\cdot", insert: "\\cdot " },
      { label: "×", title: "乘号 / 叉乘 \\times", insert: "\\times " },
      { label: "÷", title: "除号 \\div", insert: "\\div " },
      { label: "±", title: "正负号 \\pm", insert: "\\pm " },
      { label: "≤", title: "小于等于 \\leq", insert: "\\leq " },
      { label: "≥", title: "大于等于 \\geq", insert: "\\geq " },
      { label: "≠", title: "不等于 \\neq", insert: "\\neq " },
      { label: "≈", title: "约等于 \\approx", insert: "\\approx " },
      { label: "≡", title: "恒等于 \\equiv", insert: "\\equiv " },
      { label: "∝", title: "正比于 \\propto", insert: "\\propto " },
      { label: "→", title: "箭头 \\to", insert: "\\to " },
      { label: "⇒", title: "推出 \\Rightarrow", insert: "\\Rightarrow " },
      { label: "⇔", title: "等价 \\Leftrightarrow", insert: "\\Leftrightarrow " },
      { label: "∞", title: "无穷 \\infty", insert: "\\infty " },
      { label: "°", title: "角度 ^{\\circ}", insert: "^{\\circ}" },
    ],
  },
  {
    title: "集合",
    items: [
      { label: "∈", title: "属于 \\in", insert: "\\in " },
      { label: "∉", title: "不属于 \\notin", insert: "\\notin " },
      { label: "⊂", title: "真子集 \\subset", insert: "\\subset " },
      { label: "⊆", title: "子集 \\subseteq", insert: "\\subseteq " },
      { label: "∪", title: "并集 \\cup", insert: "\\cup " },
      { label: "∩", title: "交集 \\cap", insert: "\\cap " },
      { label: "∅", title: "空集 \\varnothing", insert: "\\varnothing " },
      { label: "∀", title: "任意 \\forall", insert: "\\forall " },
      { label: "∃", title: "存在 \\exists", insert: "\\exists " },
    ],
  },
  {
    title: "矩阵",
    items: [
      { label: "向量", title: "向量 \\vec{}", insert: "\\vec{}" },
      { label: "估计", title: "单位向量 / 估计值 \\hat{}", insert: "\\hat{}" },
      { label: "平均值", title: "共轭 / 平均值 \\overline{}", insert: "\\overline{}" },
      { label: "组合数", title: "二项式系数 \\binom{}{}", insert: "\\binom{}{}" },
      { label: "分段", title: "分段函数", insert: "\\begin{cases} {} \\\\ {} \\end{cases}" },
      {
        label: "对齐",
        title: "多行按等号对齐",
        insert: "\\begin{aligned} {} &= {} \\\\ {} &= {} \\end{aligned}",
      },
      {
        label: "(2×2)",
        title: "圆括号 2×2 矩阵",
        insert: "\\begin{pmatrix}\n{} & {} \\\\\n{} & {}\n\\end{pmatrix}",
      },
      {
        label: "行列式",
        title: "2×2 行列式",
        insert: "\\begin{vmatrix}\n{} & {} \\\\\n{} & {}\n\\end{vmatrix}",
      },
      {
        label: "[3×3]",
        title: "方括号 3×3 矩阵",
        insert: "\\begin{bmatrix}\n{} & {} & {} \\\\\n{} & {} & {} \\\\\n{} & {} & {}\n\\end{bmatrix}",
      },
      {
        label: "(3×2)",
        title: "圆括号 3×2 矩阵",
        insert: "\\begin{pmatrix}\n{} & {} \\\\\n{} & {} \\\\\n{} & {}\n\\end{pmatrix}",
      },
      { label: "转置", title: "转置 ^{T}", insert: "^{T}" },
      { label: "迹", title: "矩阵迹 \\operatorname{tr}", insert: "\\operatorname{tr}" },
      { label: "期望", title: "期望 \\mathbb{E}", insert: "\\mathbb{E}" },
    ],
  },
  {
    title: "希腊",
    items: [
      { label: "α", title: "\\alpha", insert: "\\alpha " },
      { label: "β", title: "\\beta", insert: "\\beta " },
      { label: "γ", title: "\\gamma", insert: "\\gamma " },
      { label: "δ", title: "\\delta", insert: "\\delta " },
      { label: "ε", title: "\\varepsilon", insert: "\\varepsilon " },
      { label: "θ", title: "\\theta", insert: "\\theta " },
      { label: "λ", title: "\\lambda", insert: "\\lambda " },
      { label: "μ", title: "\\mu", insert: "\\mu " },
      { label: "π", title: "\\pi", insert: "\\pi " },
      { label: "ρ", title: "\\rho", insert: "\\rho " },
      { label: "σ", title: "\\sigma", insert: "\\sigma " },
      { label: "τ", title: "\\tau", insert: "\\tau " },
      { label: "φ", title: "\\varphi", insert: "\\varphi " },
      { label: "ω", title: "\\omega", insert: "\\omega " },
      { label: "Γ", title: "\\Gamma", insert: "\\Gamma " },
      { label: "Δ", title: "\\Delta", insert: "\\Delta " },
      { label: "Θ", title: "\\Theta", insert: "\\Theta " },
      { label: "Λ", title: "\\Lambda", insert: "\\Lambda " },
      { label: "Σ", title: "\\Sigma", insert: "\\Sigma " },
      { label: "Φ", title: "\\Phi", insert: "\\Phi " },
      { label: "Ψ", title: "\\Psi", insert: "\\Psi " },
      { label: "Ω", title: "\\Omega", insert: "\\Omega " },
    ],
  },
];

function mathView(block: boolean): NodeViewConstructor {
  return (node, view, getPos) => {
    const dom = document.createElement(block ? "div" : "span");
    dom.className = `md-math ${block ? "md-math-block" : "md-math-inline"}`;
    dom.contentEditable = "false";

    let cur = node;
    let value = String(node.attrs.value ?? "");
    let editor: SourceEditorHandle | HTMLTextAreaElement | null = null;
    let chrome: CardBar | null = null;
    let destroyed = false;

    const clearChrome = () => {
      chrome?.destroy();
      chrome = null;
    };

    const render = () => {
      if (destroyed || editor) return;
      clearChrome();
      dom.textContent = "";
      const empty = !value.trim();
      dom.classList.toggle("md-math-empty", empty);

      // 行内公式保持轻量，只有块级公式才有标题栏
      if (!block) {
        if (empty) {
          dom.textContent = "点击编辑公式";
          return;
        }
        if (katex) {
          try {
            katex.render(value, dom, {
              displayMode: value.includes("\n"),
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
        return;
      }

      // 空公式也保留标题栏，只把内容区换成一行提示
      chrome = createCardBar("公式", () => value);
      dom.appendChild(chrome.el);

      const body = document.createElement("div");
      body.className = "md-math-body";
      dom.appendChild(body);

      if (empty) {
        body.textContent = "点击编辑公式";
        return;
      }
      if (katex) {
        try {
          katex.render(value, body, {
            displayMode: true,
            throwOnError: false,
            strict: "ignore",
            trust: false,
          });
        } catch {
          body.textContent = value;
        }
      } else {
        body.textContent = value;
        loadKatex().then(() => {
          if (katex) render();
        });
      }
    };

    //** 单击就地改 LaTeX：块级公式是源码 + 实时预览卡片，行内公式保持轻量输入框 */
    const startEdit = () => {
      if (!view.editable || editor) return;
      clearChrome();
      dom.textContent = "";
      dom.classList.remove("md-math-empty");

      const finish = (commit: boolean, next: string, enter = false) => {
        if (!editor) return;
        const ed = editor;
        editor = null;
        if (ed instanceof HTMLElement) ed.remove();
        else ed.destroy();
        const pos = typeof getPos === "function" ? getPos() : undefined;
        if (commit && next !== value && typeof pos === "number") {
          view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { value: next }));
          if (enter) insertParagraphAfterBlock(pos);
          return; // update() 会带着新值重画
        }
        render();
        if (enter && typeof pos === "number") insertParagraphAfterBlock(pos);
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
          value,
          lang: "latex",
          toolGroups: FORMULA_GROUPS,
          onPreview: (v, host) => void previewMath(v, host),
          onCommit: (v, enter) => finish(true, v, enter),
          onCancel: () => finish(false, value),
          onEmptyBackspace: () => removeSelf(),
        });
        dom.appendChild(card.root);
        editor = card;
        card.focusEnd();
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
        clearChrome();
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
