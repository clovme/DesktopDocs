/**
 * 代码块的细节增强（纯 DOM 层，不动数据、不碰 markdown 源文件）：
 *
 * 1. 折叠：超过 FOLD_AT 行的块默认只露 6 行，底部给一条「展开 18 行 · 共 N 行」；
 *    展开后最多 18 行，再长就在块内滚动。三档高度：收起 / 展开 / 展开后内部滚动。
 * 2. 复制反馈：点「复制代码」后按钮先变「已复制」，1.2 秒后还原。
 *
 * Milkdown 的代码块由 CodeMirror 节点视图渲染，拿不到它的内部 API，
 * 所以行数从 ProseMirror 节点上算，高度靠 CSS 变量控制。
 */
import { getView } from "./editor";

const FOLD_ROWS = 6; // 收起时露几行
const OPEN_ROWS = 18; // 展开时最多几行
const MIN_LINES = 9; // 少于这个行数不折叠
const COPIED_MS = 1200;

/** 展开时露几行：总行数比上限少就按总行数说，别写出「展开 18 行」其实只有 12 行 */
function showRows(lines: number) {
  return Math.min(OPEN_ROWS, lines);
}

function codeLines(block: HTMLElement): number {
  const view = getView();
  if (view) {
    try {
      const pos = view.posAtDOM(block, 0);
      const direct = view.state.doc.nodeAt(pos);
      if (direct?.type?.name === "code_block") {
        return direct.textContent.split("\n").length;
      }
      const $pos = view.state.doc.resolve(pos);
      for (let d = $pos.depth; d > 0; d--) {
        const node = $pos.node(d);
        if (node.type.name === "code_block") return node.textContent.split("\n").length;
      }
    } catch {
      /* DOM 刚被换掉时落到下面的兜底计数 */
    }
  }
  return block.querySelectorAll(".cm-line").length;
}

export function bindCodeBlockExtras(): () => void {
  let timer = 0;

  const sync = () => {
    const blocks = Array.from(document.querySelectorAll<HTMLElement>(".milkdown-code-block"));
    for (const block of blocks) {
      const lines = codeLines(block);
      const footer = block.querySelector<HTMLElement>(":scope > .dd-cb-more");
      if (lines < MIN_LINES) {
        footer?.remove();
        block.classList.remove("dd-foldable", "dd-folded");
        continue;
      }
      block.classList.add("dd-foldable");
      block.style.setProperty("--dd-cb-rows", String(FOLD_ROWS));
      block.style.setProperty("--dd-cb-rows-open", String(OPEN_ROWS));

      let btn = (footer as HTMLButtonElement | null) ?? null;
      if (!btn) {
        btn = document.createElement("button");
        btn.type = "button";
        btn.className = "dd-cb-more";
        // 长代码默认收起，想看全再点：一屏里塞满几百行代码并不好读
        block.classList.add("dd-folded");
        // 折叠条在语言面板之上会挡事，放在编辑器下面就够了
        block.appendChild(btn);
      }
      const folded = block.classList.contains("dd-folded");
      const label = folded ? `展开 ${showRows(lines)} 行 · 共 ${lines} 行` : "收起";
      if (btn.textContent !== label) btn.textContent = label;
    }
  };

  const schedule = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(sync, 140);
  };

  const onClick = (ev: MouseEvent) => {
    const target = ev.target as HTMLElement | null;
    if (!target) return;

    const more = target.closest(".dd-cb-more") as HTMLElement | null;
    if (more) {
      const block = more.closest(".milkdown-code-block") as HTMLElement | null;
      if (!block) return;
      ev.preventDefault();
      ev.stopPropagation();
      const folded = block.classList.toggle("dd-folded");
      more.textContent = folded ? `展开 ${showRows(codeLines(block))} 行 · 共 ${codeLines(block)} 行` : "收起";
      return;
    }

    const copy = target.closest(".copy-button") as HTMLElement | null;
    if (copy) {
      // 复制本身由 Milkdown 完成，这里只给一次可见的反馈
      const label = copy.dataset.ddLabel ?? (copy.textContent ?? "").trim();
      copy.dataset.ddLabel = label;
      copy.textContent = "已复制";
      copy.classList.add("dd-copied");
      window.setTimeout(() => {
        copy.textContent = label;
        copy.classList.remove("dd-copied");
      }, COPIED_MS);
    }
  };

  // Milkdown 挂载时会把编辑器根节点换掉，所以观察整页而不是某个具体节点
  const observer = new MutationObserver(schedule);
  observer.observe(document.body, {
    subtree: true,
    childList: true,
    characterData: true,
  });
  document.addEventListener("input", schedule, true);
  document.addEventListener("click", onClick, true);
  // 编辑器是异步挂载的：头两秒补几次，晚渲染出来的块也能折叠
  const early = [120, 400, 900, 1800].map((ms) => window.setTimeout(sync, ms));
  sync();

  return () => {
    window.clearTimeout(timer);
    for (const t of early) window.clearTimeout(t);
    observer.disconnect();
    document.removeEventListener("input", schedule, true);
    document.removeEventListener("click", onClick, true);
  };
}