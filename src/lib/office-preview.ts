/**
 * Office / 设计文件的只读预览。
 *
 * 这里只负责把 Blob 变成 DOM，不关心附件卡片的状态；
 * 每个渲染函数都按需动态加载对应库，避免主包一开始就带上 xlsx / pptx / psd。
 */

const XLSX_MAX_ROWS = 200;
const XLSX_MAX_COLS = 64;

export async function renderSpreadsheet(host: HTMLElement, blob: Blob): Promise<void> {
  const XLSX = await import("xlsx");
  const workbook = XLSX.read(await blob.arrayBuffer(), {
    type: "array",
    cellDates: true,
    cellNF: true,
    cellFormula: true,
    sheetStubs: true,
    sheetRows: XLSX_MAX_ROWS + 2,
  });
  const names = workbook.SheetNames ?? [];
  if (!names.length) throw new Error("工作簿里没有工作表");

  const wrap = document.createElement("div");
  wrap.className = "md-att-xlsx";

  const tabs = document.createElement("div");
  tabs.className = "md-att-xlsx-tabs";
  tabs.setAttribute("role", "tablist");
  const scroll = document.createElement("div");
  scroll.className = "md-att-xlsx-scroll";
  wrap.append(tabs, scroll);
  host.appendChild(wrap);

  const buttons: HTMLButtonElement[] = [];
  let current = 0;
  let hasFormula = false;

  const paint = () => {
    buttons.forEach((b, i) => {
      b.classList.toggle("on", i === current);
      b.setAttribute("aria-selected", i === current ? "true" : "false");
    });
    wrap.querySelectorAll(".md-att-xlsx-note").forEach((n) => n.remove());
    hasFormula = false;
    scroll.replaceChildren();
    const sheet = workbook.Sheets[names[current]];
    if (!sheet || !sheet["!ref"]) {
      const empty = document.createElement("div");
      empty.className = "md-att-xlsx-empty";
      empty.textContent = "这张工作表是空的";
      scroll.appendChild(empty);
      return;
    }

    const range = XLSX.utils.decode_range(sheet["!ref"]);
    const cols = Math.min(XLSX_MAX_COLS, range.e.c - range.s.c + 1);
    const rows = Math.min(XLSX_MAX_ROWS, range.e.r - range.s.r + 1);
    const truncated = range.e.r - range.s.r + 1 > XLSX_MAX_ROWS || range.e.c - range.s.c + 1 > XLSX_MAX_COLS;

    const spanMap = new Map<string, { rowSpan: number; colSpan: number; skip: boolean }>();
    for (const merge of sheet["!merges"] ?? []) {
      const r1 = Math.max(range.s.r, merge.s.r);
      const c1 = Math.max(range.s.c, merge.s.c);
      const r2 = Math.min(range.s.r + rows - 1, merge.e.r);
      const c2 = Math.min(range.s.c + cols - 1, merge.e.c);
      if (r2 < r1 || c2 < c1) continue;
      for (let r = r1; r <= r2; r++) {
        for (let c = c1; c <= c2; c++) {
          const key = `${r}:${c}`;
          if (r === r1 && c === c1) spanMap.set(key, { rowSpan: r2 - r1 + 1, colSpan: c2 - c1 + 1, skip: false });
          else spanMap.set(key, { rowSpan: 1, colSpan: 1, skip: true });
        }
      }
    }

    const table = document.createElement("table");
    table.className = "md-att-xlsx-table";
    const thead = document.createElement("thead");
    const headRow = document.createElement("tr");
    const corner = document.createElement("th");
    corner.className = "corner";
    corner.setAttribute("aria-label", "行号与列号");
    headRow.appendChild(corner);
    for (let c = 0; c < cols; c++) {
      const th = document.createElement("th");
      th.className = "col";
      th.textContent = XLSX.utils.encode_col(range.s.c + c);
      headRow.appendChild(th);
    }
    thead.appendChild(headRow);
    table.appendChild(thead);

    const tbody = document.createElement("tbody");
    for (let r = 0; r < rows; r++) {
      const tr = document.createElement("tr");
      const rowHead = document.createElement("th");
      rowHead.className = "row";
      rowHead.textContent = String(range.s.r + r + 1);
      tr.appendChild(rowHead);
      for (let c = 0; c < cols; c++) {
        const key = `${range.s.r + r}:${range.s.c + c}`;
        const span = spanMap.get(key);
        if (span?.skip) continue;
        const td = document.createElement("td");
        if (span) {
          if (span.rowSpan > 1) td.rowSpan = span.rowSpan;
          if (span.colSpan > 1) td.colSpan = span.colSpan;
        }
        const addr = XLSX.utils.encode_cell({ r: range.s.r + r, c: range.s.c + c });
        const cell = sheet[addr];
        if (cell) {
          const text = XLSX.utils.format_cell(cell);
          const formulaOnly = Boolean(cell.f) && (cell.t === "z" || !text);
          if (formulaOnly) {
            // 社区版不算公式：没有缓存结果时直接显示公式文本。
            td.textContent = `=${cell.f}`;
            td.classList.add("formula");
            hasFormula = true;
          } else {
            let display = text;
            // Excel 里的 ¥ 是中文版常见货币格式，SheetJS 的格式器不认，手动补上符号。
            if (typeof cell.v === "number" && cell.z && /[¥￥]/.test(cell.z) && !/[¥￥]/.test(text)) {
              try {
                display = `¥${XLSX.SSF.format(cell.z.replace(/[¥￥]/g, ""), cell.v)}`;
              } catch {
                /* 保留原始值，格式器不认识这个格式时至少不丢数字 */
              }
            }
            if (display) td.textContent = display;
          }
          if (cell.t === "n" || cell.t === "d") td.classList.add("num");
          if (cell.t === "b") td.classList.add("bool");
          if (cell.t === "e") td.classList.add("err");
        }
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
    table.appendChild(tbody);

    const tableWrap = document.createElement("div");
    tableWrap.className = "md-att-xlsx-tablewrap";
    tableWrap.appendChild(table);
    scroll.appendChild(tableWrap);

    if (hasFormula) {
      const note = document.createElement("div");
      note.className = "md-att-xlsx-note";
      note.textContent = "公式暂以文本显示，计算结果请用 Excel 打开";
      wrap.appendChild(note);
    }

    if (truncated) {
      const note = document.createElement("div");
      note.className = "md-att-xlsx-note";
      note.textContent = `表格较大，只显示前 ${XLSX_MAX_ROWS} 行、${XLSX_MAX_COLS} 列`;
      wrap.appendChild(note);
    }
  };

  names.forEach((name, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "md-att-xlsx-tab";
    b.setAttribute("role", "tab");
    b.textContent = name || `工作表 ${i + 1}`;
    b.addEventListener("click", () => {
      current = i;
      paint();
    });
    buttons.push(b);
    tabs.appendChild(b);
  });

  paint();
}

export type OfficePreviewHandle = {
  dispose(): void;
};

export async function renderPptx(host: HTMLElement, blob: Blob, maxWidth = 960): Promise<OfficePreviewHandle> {
  const { init } = await import("pptx-preview");
  const box = document.createElement("div");
  box.className = "md-att-pptx";
  host.appendChild(box);

  const width = Math.max(480, Math.min(maxWidth, Math.round((host.clientWidth || 660) - 20)));
  const height = Math.round((width * 9) / 16);
  const viewer = init(box, { width, height, mode: "slide" });
  try {
    await viewer.preview(await blob.arrayBuffer());
  } catch (e) {
    try {
      viewer.destroy();
    } catch {
      /* 预览失败时销毁可能已经半初始化的实例 */
    }
    box.remove();
    throw e;
  }
  // pptx-preview 默认从 0 开始显示页码，这里改成 1 起始。
  const pagination = viewer.wrapper.querySelector<HTMLElement>(".pptx-preview-wrapper-pagination");
  if (pagination) {
    viewer.updatePagination = () => {
      pagination.textContent = `${viewer.currentIndex + 1}/${viewer.slideCount}`;
    };
    viewer.updatePagination();
  }
  return {
    dispose() {
      try {
        viewer.destroy();
      } catch {
        /* 面板可能已经被整体移除 */
      }
      box.remove();
    },
  };
}

const PSD_COLOR_MODES = ["Bitmap", "Grayscale", "Indexed", "RGB", "CMYK", "Multichannel", "Duotone", "Lab"];

export async function renderPsd(host: HTMLElement, blob: Blob): Promise<void> {
  const { readPsd } = await import("ag-psd");
  const psd = readPsd(await blob.arrayBuffer(), {
    skipLayerImageData: true,
    skipThumbnail: true,
  });
  const canvas = psd.canvas;
  if (!canvas) throw new Error("这个 PSD 没有可用的合成图，可能只保存了图层数据");

  const wrap = document.createElement("div");
  wrap.className = "md-att-psd";
  const stage = document.createElement("div");
  stage.className = "md-att-psd-stage";
  canvas.className = "md-att-psd-canvas";
  // canvas 保留原始像素，交给 CSS 缩放，避免二次采样发虚
  stage.appendChild(canvas);

  const meta = document.createElement("div");
  meta.className = "md-att-psd-meta";
  const colorMode = typeof psd.colorMode === "number" ? PSD_COLOR_MODES[psd.colorMode] : undefined;
  const bits = [
    `${psd.width} × ${psd.height}`,
    colorMode ?? "未知色彩模式",
  ];
  if (typeof psd.children?.length === "number") bits.push(`${psd.children.length} 个图层`);
  meta.textContent = bits.join(" · ");
  wrap.append(stage, meta);
  host.appendChild(wrap);
}
