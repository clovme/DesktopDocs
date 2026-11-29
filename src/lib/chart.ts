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
 * 开启扩展后画成图，双击图形可以就地改配置。关掉时它还是普通代码块。
 */
import { $nodeSchema, $view } from "@milkdown/kit/utils";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";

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
  let editor: HTMLTextAreaElement | null = null;
  let destroyed = false;
  let token = 0;

  const hint = (text: string, cls = "") => {
    canvas.innerHTML = "";
    const tip = document.createElement("div");
    tip.className = `md-diagram-hint ${cls}`.trim();
    tip.textContent = text;
    canvas.appendChild(tip);
  };

  async function render() {
    if (destroyed || editor) return;
    const my = ++token;
    chart?.destroy?.();
    chart = null;
    if (!value.trim()) {
      hint("双击编辑图表配置（type / title / labels / data）");
      return;
    }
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

      const colors = palette();
      const brand = cssVar("--brand", "#5f53d6");
      const text = cssVar("--text", "#1c1a16");
      const grid = cssVar("--line", "#e5e1d8");

      canvas.innerHTML = "";
      const box = document.createElement("div");
      box.className = "md-chart-box";
      const cv = document.createElement("canvas");
      box.appendChild(cv);
      canvas.appendChild(box);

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
        animation: { duration: 300 },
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

      chart = new Chart(cv, { type: spec.kind, data, options: opts });
    } catch (e) {
      if (destroyed || editor || my !== token) return;
      hint(`统计图没有画出来：${(e as Error)?.message ?? e}`, "error");
    }
  }

  const startEdit = () => {
    if (!editorView.editable || editor) return;
    const area = document.createElement("textarea");
    area.className = "md-math-edit md-diagram-edit";
    area.value = value;
    area.rows = 8;
    area.spellcheck = false;
    chart?.destroy?.();
    chart = null;
    canvas.innerHTML = "";
    canvas.appendChild(area);
    editor = area;
    area.focus();
    area.select();

    const finish = (commit: boolean) => {
      if (!editor) return;
      const next = editor.value;
      editor.remove();
      editor = null;
      const pos = typeof getPos === "function" ? getPos() : undefined;
      if (commit && next !== value && typeof pos === "number") {
        editorView.dispatch(editorView.state.tr.setNodeMarkup(pos, undefined, { value: next }));
        return;
      }
      render();
    };

    area.addEventListener("blur", () => finish(true));
    area.addEventListener("keydown", (ev) => {
      ev.stopPropagation();
      if (ev.key === "Escape") {
        ev.preventDefault();
        finish(false);
      } else if (ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) {
        ev.preventDefault();
        finish(true);
      }
    });
    area.addEventListener("paste", (ev) => ev.stopPropagation());
    area.addEventListener("input", (ev) => ev.stopPropagation());
  };

  dom.addEventListener("dblclick", (ev) => {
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
    destroy: () => {
      destroyed = true;
      themeOb.disconnect();
      chart?.destroy?.();
      chart = null;
      dom.remove();
    },
  };
};

export const chartView = $view(chartSchema.node, () => view);

export const chartPlugins = [chartSchema, chartView];

export { KIND_LABEL };
