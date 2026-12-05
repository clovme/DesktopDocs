/**
 * 卡片块之间的空段落。
 *
 * 公式 / Mermaid / 图表 / 附件都是原子块：它们不能接收光标，
 * 所以两张卡片紧挨着、或者卡片刚好是文末时，光标就没有能落的地方，
 * 只能右键「追加换行」。这里在文档结构变化后补一次：
 * 每张卡片后面如果不是文本块，就插一个空段落。
 *
 * 只在文档真的变了之后跑（打开文档时建 state 不触发），
 * 所以不会一打开就给文件塞空行。
 */
import { $prose } from "@milkdown/kit/utils";
import { Plugin, PluginKey } from "@milkdown/kit/prose/state";

/** 不能落光标的块：后面必须跟一段能写字的段落 */
const CARD_NODES = ["math_block", "mermaid_block", "chart_block", "attachment"];

export const cardTrailingPlugin = $prose(
  () =>
    new Plugin({
      key: new PluginKey("dd-card-trailing"),
      appendTransaction(trs, _oldState, state) {
        if (!trs.some((t) => t.docChanged)) return null;
        const { doc, schema } = state;
        const para = schema.nodes.paragraph;
        if (!para) return null;

        // 先记下所有要插段落的位置，再从后往前插，位置才不会互相挤
        // 累加的 nodeSize 正好等于「这个块结束处」的位置（文末就是 doc.content.size）
        const spots: number[] = [];
        let offset = 0;
        for (let i = 0; i < doc.childCount; i++) {
          const node = doc.child(i);
          offset += node.nodeSize;
          if (!CARD_NODES.includes(node.type.name)) continue;
          // 注意用 maybeChild：child(i + 1) 在越界时会抛 RangeError
          const next = doc.maybeChild(i + 1);
          if (!next || !next.isTextblock) spots.push(offset);
        }
        if (!spots.length) return null;

        let tr = state.tr;
        for (const at of spots.reverse()) tr = tr.insert(at, para.create());
        return tr.docChanged ? tr : null;
      },
    })
);