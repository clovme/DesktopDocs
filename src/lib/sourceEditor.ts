/**
 * 图表 / 公式的「源码 + 实时预览」编辑卡。
 *
 * 单击块后展开一块卡片：
 *   顶部：类型、源码标签、快捷键与「取消 / 保存」按钮
 *   中间左侧：自动长高的源码编辑区
 *   中间右侧：边打字边重画的预览
 * 点「保存」/ Ctrl+Enter 提交，Esc 取消，失焦也会自动提交。
 */

export type SourceEditorOptions = {
  /** 卡片标题，如「公式」「Mermaid 图表」「统计图」 */
  title?: string;
  /** formula 用上下布局（长公式需要整行宽度），其余默认左右分栏 */
  kind?: "formula" | "diagram";
  /** 左上角的源码标签，如 ```mermaid、$$ */
  tag: string;
  value: string;
  minRows?: number;
  /** 把 value 画进 host；实现方自己防抖与防竞态 */
  onPreview: (value: string, host: HTMLElement) => void;
  onCommit: (value: string) => void;
  onCancel: () => void;
};

export type SourceEditorHandle = {
  root: HTMLElement;
  area: HTMLTextAreaElement;
  destroy: () => void;
};

export function mountSourceEditor(o: SourceEditorOptions): SourceEditorHandle {
  const root = document.createElement("div");
  root.className = "md-src-edit";
  root.dataset.kind = o.kind ?? "diagram";

  const bar = document.createElement("div");
  bar.className = "md-src-bar";

  const head = document.createElement("div");
  head.className = "md-src-head";
  const dot = document.createElement("i");
  dot.className = "md-src-dot";
  const title = document.createElement("span");
  title.className = "md-src-title";
  title.textContent = o.title ?? "源码编辑";
  const tag = document.createElement("code");
  tag.className = "md-src-tag";
  tag.textContent = o.tag;
  head.append(dot, title, tag);

  const right = document.createElement("div");
  right.className = "md-src-right";
  const tip = document.createElement("span");
  tip.className = "md-src-tip";
  tip.textContent = "Ctrl+Enter 保存 · Esc 取消";

  const actions = document.createElement("div");
  actions.className = "md-src-actions";
  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "md-src-btn";
  cancelBtn.textContent = "取消";
  cancelBtn.title = "放弃这次修改（Esc）";
  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.className = "md-src-btn primary";
  saveBtn.textContent = "保存";
  saveBtn.title = "写回文档（Ctrl+Enter）";
  actions.append(cancelBtn, saveBtn);
  right.append(tip, actions);
  bar.append(head, right);

  const body = document.createElement("div");
  body.className = "md-src-body";

  const area = document.createElement("textarea");
  area.className = "md-src-area";
  area.value = o.value;
  area.rows = o.minRows ?? 4;
  area.spellcheck = false;
  area.setAttribute("autocomplete", "off");
  area.setAttribute("autocorrect", "off");
  area.setAttribute("autocapitalize", "off");

  const preview = document.createElement("div");
  preview.className = "md-src-preview";
  const label = document.createElement("div");
  label.className = "md-src-preview-label";
  const labelText = document.createElement("span");
  labelText.textContent = "实时预览";
  const live = document.createElement("i");
  live.className = "md-src-live";
  label.append(labelText, live);
  const host = document.createElement("div");
  host.className = "md-src-preview-body";
  preview.append(label, host);

  body.append(area, preview);
  root.append(bar, body);

  // 卡片内的鼠标事件不要冒泡给 ProseMirror，否则它会抢焦点，textarea 刚点下去就失焦保存
  for (const type of ["mousedown", "click", "dblclick"]) {
    root.addEventListener(type, (ev) => ev.stopPropagation());
  }
  // 按钮不抢 textarea 的焦点，避免点击按钮时先触发 blur 自动提交
  actions.addEventListener("mousedown", (ev) => ev.preventDefault());

  let closed = false;
  let timer = 0;

  const autoGrow = () => {
    area.style.height = "auto";
    const h = Math.min(Math.max(area.scrollHeight + 2, 132), 420);
    area.style.height = `${h}px`;
    area.style.overflowY = area.scrollHeight + 2 > 420 ? "auto" : "hidden";
  };

  const runPreview = () => {
    if (closed) return;
    o.onPreview(area.value, host);
  };

  const schedulePreview = () => {
    if (closed) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(runPreview, 260);
  };

  const closeWith = (commit: boolean) => {
    if (closed) return;
    closed = true;
    window.clearTimeout(timer);
    if (commit) o.onCommit(area.value);
    else o.onCancel();
  };

  area.addEventListener("input", () => {
    root.classList.add("dirty");
    autoGrow();
    schedulePreview();
  });

  area.addEventListener("keydown", (ev) => {
    ev.stopPropagation();
    if (ev.key === "Escape") {
      ev.preventDefault();
      closeWith(false);
    } else if (ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) {
      ev.preventDefault();
      closeWith(true);
    }
  });

  // 编辑区里的粘贴 / 输入不要冒泡给 ProseMirror
  area.addEventListener("paste", (ev) => ev.stopPropagation());

  area.addEventListener("blur", () => {
    if (closed) return;
    window.clearTimeout(timer);
    o.onCommit(area.value);
  });

  cancelBtn.addEventListener("click", () => closeWith(false));
  saveBtn.addEventListener("click", () => closeWith(true));

  // 首屏：用 setTimeout 而不是 rAF，窗口不在前台时 rAF 可能不回调，预览会一直空着
  window.setTimeout(() => {
    if (closed) return;
    autoGrow();
    runPreview();
  }, 0);

  // 点预览区域不抢焦点，方便边看边改
  preview.addEventListener("mousedown", (ev) => ev.preventDefault());

  return {
    root,
    area,
    destroy: () => {
      closed = true;
      window.clearTimeout(timer);
      root.remove();
    },
  };
}
