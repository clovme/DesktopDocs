/**
 * 卡片的「空段落」与「退格删除」。
 *
 * 公式 / Mermaid / 图表 / 附件都是原子块：它们不接收光标，所以
 * 1. 两张卡片紧挨着时，中间要补一个空段落，否则光标无处可去；
 * 2. 文末要始终留一行空段落，像 Word 一样点下去就能接着写，而不是先去右键「追加换行」；
 * 3. 光标停在卡片后面那段的开头时，退格要能删掉这张卡（否则只会把空段落自身删掉，
 *    再被这里补回来，等于按了没反应）。
 *
 * 只在文档真的变了之后跑（建 state 不触发），补出来的段落也不进撤销栈。
 */
import { $prose } from "@milkdown/kit/utils";
import { Plugin, PluginKey, TextSelection } from "@milkdown/kit/prose/state";

/** 不能落光标的块：后面必须跟一段能写字的段落 */
const CARD_NODES = ["math_block", "mermaid_block", "chart_block", "attachment"];

const isCard = (name: string) => CARD_NODES.includes(name);

/** 什么都没有的段落：空段落，或只剩一个换行（Markdown 里落成一条 `<br />`） */
const isBlankPara = (node: any) =>
  node.type.name === "paragraph" &&
  (node.content.size === 0 ||
    (node.content.size === 1 && node.firstChild?.type.name === "hardbreak"));

/**
 * 两张卡片之间那个空段落要删掉。
 *
 * 卡片本身是整块，两张挨着排不需要中间垫一行——点了就是在卡片边缘，光标有 GapCursor 接。
 * 历史文档里这种空行还带了个换行，落盘就是一条 `<br />`，看着像正文里多了个空行。
 * 打开文档和每次编辑后都过一遍，老文档打开即自愈。
 */
export function stripBlankParagraphsBetweenCards(doc: any): any {
  if (!doc || doc.childCount < 3) return doc;
  const children: any[] = [];
  for (let i = 0; i < doc.childCount; i++) children.push(doc.child(i));
  const keep = children.filter((node, i) => {
    if (!isBlankPara(node)) return true;
    const prev = children[i - 1];
    const next = children[i + 1];
    return !(prev && next && isCard(prev.type.name) && isCard(next.type.name));
  });
  if (keep.length === children.length) return doc;
  return doc.type.create(doc.attrs, keep);
}

/**
 * 文末始终留一行能落光标的空段落。
 *
 * 编辑过程中由下面的 cardTrailingPlugin 负责补，这里给「刚打开的文档」用：
 * 一份文档的最后一张卡后面要是没跟空行，正文下面那片留白就点不出光标，
 * 想接着往下写只能靠运气（比如先随便改一笔让插件补上）。
 */
export function ensureTrailingParagraph(doc: any): any {
  const para = doc?.type?.schema?.nodes?.paragraph;
  if (!doc || !para) return doc;
  const last = doc.lastChild;
  if (last && last.type.name === "paragraph" && last.content.size === 0) return doc;
  return doc.type.create(doc.attrs, doc.content.addToEnd(para.create()));
}

export const cardTrailingPlugin = $prose(
  () =>
    new Plugin({
      key: new PluginKey("dd-card-trailing"),
      appendTransaction(trs, _oldState, state) {
        if (!trs.some((t) => t.docChanged)) return null;
        const { schema } = state;
        const para = schema.nodes.paragraph;
        if (!para) return null;

        let tr = state.tr;

        // 内容为空的图表卡不该留在正文里：可能是历史数据，也可能是全选删除时
        // 没被选区覆盖到的空卡。任何一次文档变动都顺手清掉，避免「删空后还剩一张空图」。
        const blanks: number[] = [];
        state.doc.descendants((node, pos) => {
          if (
            (node.type.name === "mermaid_block" || node.type.name === "chart_block") &&
            !String(node.attrs.value ?? "").trim()
          ) {
            blanks.push(pos);
          }
        });
        // 两张卡片之间的空段落（历史数据里那条 `<br />`）也顺手清掉：
        // 否则它在正文里占一行，按退格删了会被下面的「补段落」再补回来
        let gapOffset = 0;
        for (let i = 0; i < state.doc.childCount; i++) {
          const node = state.doc.child(i);
          const prev = state.doc.maybeChild(i - 1);
          const next = state.doc.maybeChild(i + 1);
          if (isBlankPara(node) && prev && next && isCard(prev.type.name) && isCard(next.type.name)) {
            blanks.push(gapOffset);
          }
          gapOffset += node.nodeSize;
        }
        for (const pos of blanks.sort((a, b) => b - a)) {
          const node = state.doc.nodeAt(pos);
          if (node) tr = tr.delete(pos, pos + node.nodeSize);
        }

        const doc = tr.doc;

        // 全选删除后可能一个块都不剩：补一个空段落，否则光标没有落脚点，
        // 编辑器看起来也不像「空文档」而像卡住了
        if (doc.childCount === 0) {
          return tr.insert(0, para.create()).setMeta("addToHistory", false);
        }

        // 先记下所有要插段落的位置，再从后往前插，位置才不会互相挤
        // 累加的 nodeSize 正好等于「这个块结束处」的位置（文末就是 doc.content.size）
        const spots: number[] = [];
        let offset = 0;
        for (let i = 0; i < doc.childCount; i++) {
          const node = doc.child(i);
          offset += node.nodeSize;
          if (!isCard(node.type.name)) continue;
          // 注意用 maybeChild：child(i + 1) 在越界时会抛 RangeError
          const next = doc.maybeChild(i + 1);
          // 后面还是卡片就不用垫段落：两张卡挨着排，谁也不用给谁留落脚点。
          // 垫出来的那行在正文里是条空行，删掉又被补回来，等于退格键失灵。
          if (!next || (!next.isTextblock && !isCard(next.type.name))) spots.push(offset);
        }

        for (const at of spots.reverse()) tr = tr.insert(at, para.create());

        // 文末统一留一行：最后一个块不是「空段落」就补上
        const last = tr.doc.lastChild;
        const endsWithBlank = last?.type.name === "paragraph" && last.content.size === 0;
        if (last && !endsWithBlank) tr = tr.insert(tr.doc.content.size, para.create());

        if (!tr.docChanged) return null;
        return tr.setMeta("addToHistory", false);
      },
      props: {
        handleKeyDown(view, event) {
          if (event.key !== "Backspace" && event.key !== "Delete") return false;
          const { state } = view;
          const sel = state.selection;
          const forward = event.key === "Delete";

          // 光标卡在块与块的缝里（GapCursor，比如文档里只剩一张卡）
          // 这时它是 doc 层的一个位置，depth 为 0，得单独认
          if (sel.empty && sel.$from.depth === 0) {
            const at = sel.from;
            const idx = sel.$from.index(0);
            if (!forward) {
              const prev = state.doc.maybeChild(idx - 1);
              if (!prev || !isCard(prev.type.name)) return false;
              const tr = state.tr.delete(at - prev.nodeSize, at);
              tr.setSelection(TextSelection.near(tr.doc.resolve(at - prev.nodeSize), -1));
              view.dispatch(tr);
              return true;
            }
            const next = state.doc.maybeChild(idx);
            if (!next || !isCard(next.type.name)) return false;
            view.dispatch(state.tr.delete(at, at + next.nodeSize));
            return true;
          }

          if (!(sel instanceof TextSelection) || !sel.empty) return false;
          const $pos = sel.$from;
          if ($pos.depth !== 1) return false;
          const parent = $pos.parent;
          if (!parent.isTextblock) return false;

          // 段落开头退格：删掉前面那张卡，而不是把段落自己并掉
          if (!forward) {
            if ($pos.parentOffset !== 0) return false;
            const prev = state.doc.maybeChild($pos.index(0) - 1);
            if (!prev || !isCard(prev.type.name)) return false;
            const before = $pos.before(1);
            const tr = state.tr.delete(before - prev.nodeSize, before);
            tr.setSelection(TextSelection.near(tr.doc.resolve(before - prev.nodeSize), -1));
            view.dispatch(tr);
            return true;
          }

          // 段落末尾的 Delete：删掉后面那张卡
          if ($pos.parentOffset !== parent.content.size) return false;
          const next = state.doc.maybeChild($pos.index(0) + 1);
          if (!next || !isCard(next.type.name)) return false;
          const after = $pos.after(1);
          view.dispatch(state.tr.delete(after, after + next.nodeSize));
          return true;
        },
      },
    })
);