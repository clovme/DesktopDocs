/**
 * 统计图扩展（Chart.js：柱状 / 折线 / 饼图 / 环形图）
 *
 * 用法：正文里写 ```chart 代码块，块里是几行 key: value：
 *
 *   type: bar
 *   title: 月度新增文档
 *   labels: 1月, 2月, 3月, 4月
 *   data: 12, 35, 28, 41
 *
 * 开启扩展后画成图，单击图形可以就地改配置。关掉时它还是普通代码块。
 */
import { $nodeSchema, $view } from "@milkdown/kit/utils";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";
import { mountSourceEditor, type SourceEditorHandle } from "./sourceEditor";

type ChartCtor = typeof import("chart.js/auto")["default"];
let Chart: ChartCtor | null = null;
let loading: Promise<void> | null = null;

function loadChart() {
  if (!loading) {
    loading = import("chart.js/auto")
      .then((m) => {
        Chart = (m as unknown as { default: ChartCtor }).default;
      })
      .catch(() => {});
  }
  return loading;
}

const cssVar = (name: string, fallback: string) => {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || fallback;
};

type Kind = "bar" | "line" | "pie" | "doughnut";

type Spec = {
  kind: Kind;
  title: string;
  labels: string[];
  data: number[];
};

const KINDS: Kind[] = ["bar", "line", "pie", "doughnut"];

const KIND_LABEL: Record<Kind, string> = {
  bar: "柱状图",
  line: "折线图",
  pie: "饼图",
  doughnut: "环形图",
};

/** 极简的 key: value 解析，不引 YAML，够用就好 */
function parseSpec(src: string): Spec | { error: string } {
  const map: Record<string, string> = {};
  for (const raw of src.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const i = line.indexOf(":");
    if (i < 0) continue;
    map[line.slice(0, i).trim().toLowerCase()] = line.slice(i + 1).trim();
  }
  const type = (map.type || "bar").toLowerCase() as Kind;
  if (!KINDS.includes(type)) return { error: `type 只能是 ${KINDS.join(" / ")}` };
  const labels = (map.labels ?? "")
    .split(/[,，]/)
    .map((x) => x.trim())
    .filter(Boolean);
  const data = (map.data ?? "")
    .split(/[,，\s]+/)
    .map((x) => Number(x))
    .filter((x) => Number.isFinite(x));
  if (!labels.length) return { error: "缺少 labels（用逗号分隔）" };
  if (!data.length) return { error: "缺少 data（用逗号分隔的数字）" };
  if (labels.length !== data.length) return { error: `labels 有 ${labels.length} 个，data 有 ${data.length} 个，得一样多` };
  return { kind: type, title: map.title ?? "", labels, data };
}

/** 主题里的颜色拿来做调色板，深浅色切换时跟着变 */
function palette() {
  const list = [
    cssVar("--brand", "#5f53d6"),
    cssVar("--ok", "#2f8f5b"),
    cssVar("--star", "#d9930b"),
    cssVar("--danger", "#cf4549"),
    cssVar("--warn", "#b4813a"),
    "#3f8ea8",
    "#8a5cc7",
  ];
  return list;
}

/* ------------------------------ 节点 ------------------------------ */

export const chartSchema = $nodeSchema("chart_block", () => ({
  group: "block",
  atom: true,
  selectable: true,
  draggable: false,
  attrs: { value: { default: "" } },
  parseDOM: [
    {
      tag: "div[data-chart]",
      getAttrs: (dom: HTMLElement) => ({ value: dom.dataset.chart ?? "" }),
    },
  ],
  toDOM: (node) => [
    "div",
    { class: "md-chart", "data-chart": node.attrs.value },
    node.attrs.value,
  ],
  parseMarkdown: {
    match: (node) =>
      node.type === "code" && String(node.lang ?? "").trim().toLowerCase().split(/\s+/)[0] === "chart",
    runner: (state, node, type) => {
      state.addNode(type, { value: String(node.value ?? "") });
    },
  },
  toMarkdown: {
    match: (node) => node.type.name === "chart_block",
    runner: (state, node) => {
      state.addNode("code", undefined, String(node.attrs.value ?? ""), { lang: "chart" });
    },
  },
}));

/* ------------------------------ 视图 ------------------------------ */

const view: NodeViewConstructor = (_node, editorView, getPos) => {
  const dom = document.createElement("div");
  dom.className = "md-diagram md-diagram-chart";
  dom.contentEditable = "false";

  const canvas = document.createElement("div");
  canvas.className = "md-diagram-canvas";
  dom.appendChild(canvas);

  let value = String(_node.attrs.value ?? "");
  let chart: any = null;
  let previewChart: any = null;
  let editor: SourceEditorHandle | null = null;
  let destroyed = false;
  let token = 0;
  let previewToken = 0;

  const hint = (text: string, cls = "") => {
    canvas.innerHTML = "";
    const tip = document.createElement("div");
    tip.className = `md-diagram-hint ${cls}`.trim();
    tip.textContent = text;
    canvas.appendChild(tip);
  };

  /** 真正把配置画到某个 canvas 上，主视图和编辑卡里的实时预览共用 */
  function paint(cv: HTMLCanvasElement, spec: Spec) {
    const colors = palette();
    const brand = cssVar("--brand", "#5f53d6");
    const text = cssVar("--text", "#1c1a16");
    const grid = cssVar("--line", "#e5e1d8");
    const isPie = spec.kind === "pie" || spec.kind === "doughnut";
    const data = {
      labels: spec.labels,
      datasets: [
        isPie
          ? {
              data: spec.data,
              backgroundColor: spec.labels.map((_, i) => colors[i % colors.length]),
              borderColor: cssVar("--win", "#ffffff"),
              borderWidth: 2,
            }
          : {
              label: spec.title || "数值",
              data: spec.data,
              backgroundColor: spec.kind === "bar" ? `${brand}cc` : `${brand}22`,
              borderColor: brand,
              borderWidth: spec.kind === "line" ? 2 : 0,
              borderRadius: spec.kind === "bar" ? 6 : 0,
              tension: 0.32,
              fill: spec.kind === "line",
              pointRadius: 3,
              pointBackgroundColor: brand,
            },
      ],
    };

    const opts: any = {
      responsive: true,
      maintainAspectRatio: false,
      animation: false,
      plugins: {
        legend: { display: isPie, labels: { color: text, boxWidth: 12 } },
        title: {
          display: !!spec.title,
          text: spec.title,
          color: text,
          font: { size: 13, weight: "600" },
          padding: { bottom: 8 },
        },
      },
    };
    if (!isPie) {
      opts.scales = {
        x: { ticks: { color: text }, grid: { color: `${grid}` }, border: { color: grid } },
        y: { beginAtZero: true, ticks: { color: text }, grid: { color: grid }, border: { color: grid } },
      };
    }

    return new Chart!(cv, { type: spec.kind, data, options: opts });
  }

  async function render() {
    if (destroyed || editor) return;
    const my = ++token;
    chart?.destroy?.();
    chart = null;
    if (!value.trim()) {
      dom.classList.add("is-empty");
      hint("点击编辑图表配置（type / title / labels / data）");
      return;
    }
    dom.classList.remove("is-empty");
    const spec = parseSpec(value);
    if ("error" in spec) {
      hint(`图表配置有问题：${spec.error}`, "error");
      return;
    }
    hint("正在画图…", "loading");
    try {
      await loadChart();
      if (destroyed || editor || my !== token) return;
      if (!Chart) throw new Error("Chart.js 加载失败");

      canvas.innerHTML = "";
      const box = document.createElement("div");
      box.className = "md-chart-box";
      const cv = document.createElement("canvas");
      box.appendChild(cv);
      canvas.appendChild(box);

      chart = paint(cv, spec);
    } catch (e) {
      if (destroyed || editor || my !== token) return;
      hint(`统计图没有画出来：${(e as Error)?.message ?? e}`, "error");
    }
  }

  const startEdit = () => {
    if (!editorView.editable || editor) return;
    chart?.destroy?.();
    chart = null;
    canvas.innerHTML = "";

    const finish = (commit: boolean, next: string) => {
      if (!editor) return;
      const ed = editor;
      editor = null;
      ed.destroy();
      previewChart?.destroy?.();
      previewChart = null;
      const pos = typeof getPos === "function" ? getPos() : undefined;
      if (commit && next !== value && typeof pos === "number") {
        editorView.dispatch(editorView.state.tr.setNodeMarkup(pos, undefined, { value: next }));
        return;
      }
      render();
    };

    /** 空的编辑卡里按退格：整块删掉，别留一张删不掉的空图 */
    const removeSelf = () => {
      const pos = typeof getPos === "function" ? getPos() : undefined;
      if (typeof pos !== "number") return;
      const node = editorView.state.doc.nodeAt(pos);
      if (!node) return;
      editorView.dispatch(editorView.state.tr.delete(pos, pos + node.nodeSize).scrollIntoView());
      editorView.focus();
    };

    const previewChartFn = async (v: string, host: HTMLElement) => {
      const my = ++previewToken;
      previewChart?.destroy?.();
      previewChart = null;
      host.innerHTML = "";
      if (!v.trim()) {
        host.textContent = "（还没有内容）";
        return;
      }
      const spec = parseSpec(v);
      if ("error" in spec) {
        host.textContent = `图表配置有问题：${spec.error}`;
        return;
      }
      host.textContent = "正在画图…";
      try {
        await loadChart();
        if (destroyed || !host.isConnected || my !== previewToken || !Chart) return;
        host.innerHTML = "";
        const box = document.createElement("div");
        box.className = "md-chart-box";
        box.style.height = "220px";
        const cv = document.createElement("canvas");
        box.appendChild(cv);
        host.appendChild(box);
        previewChart = paint(cv, spec);
      } catch (e) {
        if (destroyed || !host.isConnected || my !== previewToken) return;
        host.textContent = `统计图没有画出来：${(e as Error)?.message ?? e}`;
      }
    };

    const card = mountSourceEditor({
      title: "统计图",
      tag: "```chart",
      value,
      minRows: 6,
      onPreview: (v, host) => void previewChartFn(v, host),
      onCommit: (v) => finish(true, v),
      onCancel: () => finish(false, value),
      onEmptyBackspace: () => removeSelf(),
    });
    canvas.appendChild(card.root);
    editor = card;
    card.area.focus();
    card.area.setSelectionRange(card.area.value.length, card.area.value.length);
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

  const themeOb = new MutationObserver(() => render());
  themeOb.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

  // 用 setTimeout 而不是 rAF：插入后如果窗口不在前台，rAF 可能一直不回调，会留下空白块
  setTimeout(render, 0);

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
      chart?.destroy?.();
      chart = null;
      previewChart?.destroy?.();
      previewChart = null;
      editor?.destroy();
      editor = null;
      dom.remove();
    },
  };
};

export const chartView = $view(chartSchema.node, () => view);

export const chartPlugins = [chartSchema, chartView];

export { KIND_LABEL };
