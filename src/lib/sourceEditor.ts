/**
 * 图表 / 公式的「源码 + 实时预览」编辑卡。
 *
 * 单击块后展开一块卡片：
 *   顶部：类型、源码标签、失焦提示与「取消」
 *   中间左侧：自动长高的源码编辑区
 *   中间右侧：边打字边重画的预览
 * 失焦自动提交，Ctrl+Enter 立刻提交，Esc 取消。
 * 不再放「保存」按钮：失焦就会写回，那个按钮只会让人以为不点就不保存。
 */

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

export type SourceEditorOptions = {
  /** 卡片标题，如「公式」「Mermaid 图表」「统计图」 */
  title?: string;
  /** 左上角的源码标签，如 ```mermaid、$$ */
  tag: string;
  value: string;
  minRows?: number;
  /** 标题栏里的快捷插入按钮，如公式的分数、根号、积分 */
  tools?: SourceEditorTool[];
  /** 把 value 画进 host；实现方自己防抖与防竞态 */
  onPreview: (value: string, host: HTMLElement) => void;
  onCommit: (value: string) => void;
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
  area: HTMLTextAreaElement;
  destroy: () => void;
};

export function mountSourceEditor(o: SourceEditorOptions): SourceEditorHandle {
  const root = document.createElement("div");
  root.className = "md-src-edit";

  const bar = document.createElement("div");
  bar.className = "md-src-bar";

  const head = document.createElement("div");
  head.className = "md-src-head";
  const title = document.createElement("span");
  title.className = "md-src-title";
  title.textContent = o.title ?? "源码编辑";
  const tag = document.createElement("code");
  tag.className = "md-src-tag";
  tag.textContent = o.tag;
  head.append(title, tag);

  const right = document.createElement("div");
  right.className = "md-src-right";
  const tip = document.createElement("span");
  tip.className = "md-src-tip";
  tip.textContent = "失焦自动保存 · Esc 取消";

  const actions = document.createElement("div");
  actions.className = "md-src-actions";
  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "md-src-btn";
  cancelBtn.textContent = "取消";
  cancelBtn.title = "放弃这次修改（Esc）";
  actions.append(cancelBtn);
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

  if (o.tools?.length) {
    const tools = document.createElement("div");
    tools.className = "md-src-tools";
    tools.setAttribute("role", "toolbar");
    tools.setAttribute("aria-label", "插入公式");
    for (const tool of o.tools) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "md-src-tool";
      btn.textContent = tool.label;
      btn.title = tool.title;
      btn.tabIndex = -1;
      // 不抢 textarea 焦点，否则点一下按钮就先触发 blur 自动提交
      btn.addEventListener("mousedown", (ev) => ev.preventDefault());
      btn.addEventListener("click", () => {
        if (closed) return;
        const start = area.selectionStart ?? area.value.length;
        const end = area.selectionEnd ?? start;
        area.focus();
        const before = area.value;
        // execCommand 会同时触发 input，并保留 textarea 自己的撤销栈
        const native = document.execCommand("insertText", false, tool.insert);
        if (!native || area.value === before) {
          area.setRangeText(tool.insert, start, end, "end");
          area.dispatchEvent(new Event("input", { bubbles: true }));
        }
        const caret = start + (tool.caret ?? tool.insert.length);
        area.setSelectionRange(caret, caret);
      });
      tools.append(btn);
    }
    bar.insertBefore(tools, right);
  }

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
    // 下限只留「两行 + 留白」：单行公式不该撑出半屏空白，多行自己会长
    const h = Math.min(Math.max(area.scrollHeight + 2, 84), 360);
    area.style.height = `${h}px`;
    area.style.overflowY = area.scrollHeight + 2 > 360 ? "auto" : "hidden";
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
    } else if (
      (ev.key === "Backspace" || ev.key === "Delete") &&
      o.onEmptyBackspace &&
      !area.value.trim() &&
      !ev.isComposing &&
      !ev.shiftKey &&
      !ev.altKey &&
      !ev.ctrlKey &&
      !ev.metaKey
    ) {
      // 空的源码框再退格：这一块本来就没内容，该消失的是块本身
      ev.preventDefault();
      closed = true;
      window.clearTimeout(timer);
      o.onEmptyBackspace();
    }
  });

  // 编辑区里的粘贴 / 输入 / 输入法事件都不要冒泡给 ProseMirror
  area.addEventListener("input", (ev) => ev.stopPropagation());
  area.addEventListener("paste", (ev) => ev.stopPropagation());
  for (const type of [
    "beforeinput",
    "keypress",
    "keyup",
    "cut",
    "copy",
    "compositionstart",
    "compositionupdate",
    "compositionend",
  ]) {
    area.addEventListener(type, (ev) => ev.stopPropagation());
  }

  area.addEventListener("blur", () => {
    if (closed) return;
    // 整个窗口失焦（切到别的 App）不算离开编辑卡：这时自动提交，
    // 会把刚开始写的内容直接关掉，看起来就像「一输入就没了」
    if (!document.hasFocus()) return;
    window.clearTimeout(timer);
    o.onCommit(area.value);
  });

  cancelBtn.addEventListener("click", () => closeWith(false));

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
