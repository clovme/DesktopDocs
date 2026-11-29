/**
 * 图表 / 公式的「源码 + 实时预览」编辑卡。
 *
 * 单击块后不再是一个小 textarea 把图形顶掉，而是展开一块：
 *   顶部：```mermaid / $$ 这样的源码标签 + 快捷键提示
 *   中间：自动长高的源码编辑区（像代码块，内容多长就多高）
 *   底部：边打字边重画的预览
 * 点空白处 / Ctrl+Enter 保存，Esc 取消。
 */

export type SourceEditorOptions = {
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

  const bar = document.createElement("div");
  bar.className = "md-src-bar";
  const tag = document.createElement("code");
  tag.className = "md-src-tag";
  tag.textContent = o.tag;
  const tip = document.createElement("span");
  tip.className = "md-src-tip";
  tip.textContent = "Ctrl+Enter 保存 · Esc 取消";
  bar.append(tag, tip);

  const area = document.createElement("textarea");
  area.className = "md-src-area";
  area.value = o.value;
  area.rows = o.minRows ?? 3;
  area.spellcheck = false;
  area.setAttribute("autocomplete", "off");
  area.setAttribute("autocorrect", "off");
  area.setAttribute("autocapitalize", "off");

  const preview = document.createElement("div");
  preview.className = "md-src-preview";
  const label = document.createElement("div");
  label.className = "md-src-preview-label";
  label.textContent = "实时预览";
  const host = document.createElement("div");
  host.className = "md-src-preview-body";
  preview.append(label, host);

  root.append(bar, area, preview);

  // 卡片内的鼠标事件不要冒泡给 ProseMirror，否则它会抢焦点，textarea 刚点下去就失焦保存
  for (const type of ["mousedown", "click", "dblclick"]) {
    root.addEventListener(type, (ev) => ev.stopPropagation());
  }

  let closed = false;
  let timer = 0;

  const autoGrow = () => {
    area.style.height = "auto";
    const h = Math.min(Math.max(area.scrollHeight + 2, 72), 460);
    area.style.height = `${h}px`;
    area.style.overflowY = area.scrollHeight + 2 > 460 ? "auto" : "hidden";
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

  area.addEventListener("input", () => {
    autoGrow();
    schedulePreview();
  });

  area.addEventListener("keydown", (ev) => {
    ev.stopPropagation();
    if (ev.key === "Escape") {
      ev.preventDefault();
      closed = true;
      window.clearTimeout(timer);
      o.onCancel();
    } else if (ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) {
      ev.preventDefault();
      closed = true;
      window.clearTimeout(timer);
      o.onCommit(area.value);
    }
  });

  // 编辑区里的粘贴 / 输入不要冒泡给 ProseMirror
  area.addEventListener("paste", (ev) => ev.stopPropagation());

  area.addEventListener("blur", () => {
    if (closed) return;
    window.clearTimeout(timer);
    o.onCommit(area.value);
  });

  // 首屏：等节点挂进文档、拿到宽度后再画
  requestAnimationFrame(() => {
    autoGrow();
    runPreview();
  });

  // 点预览区域不抢焦点（点一下等于点到外面，直接保存）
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
