/**
 * 公式 / 图表卡片的标题栏。
 *
 * 结构对齐代码块与参考图：左边三个窗口点（由 CSS 画），右边一个类型标签和「复制」按钮。
 * 颜色全部走 --blk-* 变量，跟着设置里的「内容块主题」切换。
 */
import { copyText } from "./clipboard";

const COPIED_MS = 1400;

export type CardBar = {
  el: HTMLElement;
  /** 类型名会随内容变化（如 Mermaid 从流程图变成时序图），这里就地更新 */
  setLabel: (label: string) => void;
  destroy: () => void;
};

export function createCardBar(initialLabel: string, getSource: () => string): CardBar {
  const el = document.createElement("div");
  el.className = "md-card-bar";

  const label = document.createElement("span");
  label.className = "md-card-label";
  label.textContent = initialLabel;

  const copy = document.createElement("button");
  copy.type = "button";
  copy.className = "md-card-copy";
  copy.textContent = "复制";
  copy.title = "复制源码";

  let timer = 0;

  const restore = () => {
    timer = 0;
    copy.textContent = "复制";
    copy.classList.remove("dd-copied");
  };

  // 不抢焦点，也不让卡片「点一下进入编辑」接管这次点击
  copy.addEventListener("mousedown", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
  });

  copy.addEventListener("click", (ev) => {
    ev.stopPropagation();
    void copyText(getSource()).then((ok) => {
      if (!ok) return;
      copy.textContent = "已复制";
      copy.classList.add("dd-copied");
      if (timer) window.clearTimeout(timer);
      timer = window.setTimeout(restore, COPIED_MS);
    });
  });

  el.append(label, copy);

  return {
    el,
    setLabel: (text: string) => {
      label.textContent = text;
    },
    destroy: () => {
      if (timer) window.clearTimeout(timer);
      timer = 0;
    },
  };
}
