<script setup lang="ts">
import { onBeforeUnmount, onMounted, watch } from "vue";
import { Milkdown, useEditor } from "@milkdown/vue";
import { Editor, rootCtx, defaultValueCtx, editorStateOptionsCtx } from "@milkdown/kit/core";
import { NodeSelection, Selection, TextSelection, AllSelection, Plugin, PluginKey } from "@milkdown/kit/prose/state";
import { GapCursor } from "@milkdown/kit/prose/gapcursor";
import { Decoration, DecorationSet } from "@milkdown/kit/prose/view";
import { $prose } from "@milkdown/kit/utils";
import { commonmark } from "@milkdown/kit/preset/commonmark";
import { gfm } from "@milkdown/kit/preset/gfm";
import { history } from "@milkdown/kit/plugin/history";
import { clipboard } from "@milkdown/kit/plugin/clipboard";
import { cursor } from "@milkdown/kit/plugin/cursor";
import { listener, listenerCtx } from "@milkdown/kit/plugin/listener";
import { codeBlockComponent, codeBlockConfig } from "@milkdown/kit/component/code-block";
import { wrapInHeadingCommand } from "@milkdown/kit/preset/commonmark";
import { resolveAsset, attachmentUrl, importAttachmentBytes, openUrl, saveAttachmentAs } from "../lib/api";
import { app, askConfirm, refreshAttachments, toast } from "../lib/store";
import {
  setEditor,
  clearEditor,
  applyEditable,
  insertImage,
  getView,
  deleteCodeBlockDom,
  tabIndent,
  appendParagraphAfterSelection,
  run,
  blockState,
} from "../lib/editor";
import { ddTaskList } from "../lib/tasklist";
import { mathPlugins } from "../lib/math";
import { mermaidPlugins } from "../lib/mermaid";
import { chartPlugins } from "../lib/chart";
import { attachmentPlugins } from "../lib/attachment";
import { codeBlockOptions, codeBlockEditablePlugin } from "../lib/codeblock";
import { cardTrailingPlugin, stripBlankParagraphsBetweenCards, ensureTrailingParagraph } from "../lib/cards";
import { stripEmptyDiagramFences } from "../lib/diagrams";
import { bindCodeBlockExtras } from "../lib/codefold";

import "@milkdown/kit/prose/view/style/prosemirror.css";
import "@milkdown/kit/prose/gapcursor/style/gapcursor.css";

const props = defineProps<{
  markdown: string;
  docPath: string;
  math?: boolean;
  mermaid?: boolean;
  chart?: boolean;
}>();
const emit = defineEmits<{ (e: "change", md: string): void; (e: "ready"): void }>();

let rootEl: HTMLDivElement | null = null;
let lastMd = props.markdown ?? "";

/** 空文档的初始 doc：直接给 JSON 空段落，绕开解析器自动补「默认块」的行为 */
const EMPTY_DOC = {
  type: "json" as const,
  value: { type: "doc", content: [{ type: "paragraph" }] },
};

/** 能落光标、但一个字都没有的块：空段落，或只剩一个换行（Markdown 里落成一条 `<br />`） */
const isBlankTextblock = (node: any) =>
  !!node?.isTextblock &&
  (node.content.size === 0 ||
    (node.content.size === 1 && node.firstChild?.type.name === "hardbreak"));

/**
 * 空行提示：每一个能落光标的空块都挂一条。
 * 以前只在「整篇是空文档」时显示，光标落在文末或卡片后面的空行上就什么标记都没有，
 * 看上去像不能输入，只能靠试探着点。现在凡是空行都自带一句淡淡的提示。
 * 样式见 _editor-typography.scss 的 .is-empty-line::before
 */
const emptyLineHint = $prose(
  () =>
    new Plugin({
      key: new PluginKey("dd-empty-line"),
      props: {
        decorations(state) {
          if (app.mode !== "edit") return null;
          const doc = state.doc;
          const whole = doc.childCount === 1;
          const decos: Decoration[] = [];
          doc.forEach((node: any, offset: number) => {
            if (!isBlankTextblock(node)) return;
            decos.push(
              Decoration.node(offset, offset + node.nodeSize, {
                class: "is-empty-line",
                "data-placeholder": whole ? "开始书写…" : "输入内容…",
              })
            );
          });
          return decos.length ? DecorationSet.create(doc, decos) : null;
        },
      },
    })
);

const { loading, get } = useEditor((root) => {
  rootEl = root;
  const editor = Editor.make().config((ctx) => {
    ctx.set(rootCtx, root);
    // 先把正文里内容为空的图表围栏剥掉；空正文直接给 JSON 空段落。
    // 空 Markdown 交给解析器时，doc 的 block+ 会自动补一个「默认块」，而图节点
    // 注册在 commonmark 之前，默认块恰好是 mermaid_block —— 空文档会凭空长出空图表。
    const initial = stripEmptyDiagramFences(props.markdown ?? "");
    ctx.set(defaultValueCtx, initial.trim() ? initial : EMPTY_DOC);
    // 空 Markdown 里一个块都没有，schema 的 block+ 会自动补一个「默认块」。
    // 图节点注册在 commonmark 之前，这个默认块恰好是 mermaid_block —— 空文档
    // 因此会凭空长出一张空图表。建 state 前把它换回空段落，空文档才是真空白。
    ctx.update(editorStateOptionsCtx, (prev) => (opts) => {
      const next = prev(opts);
      const doc = next.doc;
      if (doc && doc.childCount === 1) {
        const only = doc.firstChild;
        const name = only?.type.name;
        const blank =
          name === "attachment"
            ? !String(only?.attrs.id ?? "")
            : !String(only?.attrs.value ?? "").trim();
        if (only && blank && (name === "mermaid_block" || name === "chart_block" || name === "attachment")) {
          next.doc = doc.type.create(null, doc.type.schema.nodes.paragraph.create());
        }
      }
      // 两张卡片之间多出来的空行（历史文档里落成 `<br />`）：打开就清掉，
      // 别让人一进来就得按退格去跟它较劲
      if (next.doc) next.doc = stripBlankParagraphsBetweenCards(next.doc);
      // 文末留一行能落光标的空段落：最后一张卡后面没空行时，正文下面那片
      // 留白点了没反应，接着写全靠运气
      if (next.doc) next.doc = ensureTrailingParagraph(next.doc);
      return next;
    });
    ctx.get(listenerCtx).markdownUpdated((_ctx, raw) => {
      // 编辑器内部事务（清空图表卡等）的中间态可能还是序列化出空围栏，写回前再剥一遍
      const md = stripEmptyDiagramFences(raw);
      if (md === lastMd) return;
      // 卡片后面补空段落这类结构修正，只会在文末多出空行：不算用户改动，不标脏
      if (md.trimEnd() === lastMd.trimEnd()) {
        lastMd = md;
        return;
      }
      lastMd = md;
      emit("change", md);
    });
  });

  // 图表的节点要先注册：它的 parseMarkdown 得抢在 commonmark 的 code_block 前面，
  // 否则 ```mermaid / ```chart 会先被当成普通代码块
  if (props.mermaid) for (const p of mermaidPlugins) editor.use(p as any);
  if (props.chart) for (const p of chartPlugins) editor.use(p as any);

  // 文件附件卡片要在 commonmark 之前注册：解析器按 schema 节点顺序找第一个匹配的规则，
  // 段落节点的优先级很高，后注册就轮不到附件卡去认领“独占一段的 docimg 链接”。
  for (const p of attachmentPlugins) editor.use(p as any);

  editor.use(commonmark).use(gfm).use(history).use(clipboard).use(cursor).use(ddTaskList).use(listener);

  // 卡片（公式 / 图 / 附件）后面补空段落：光标才有地方落，接着写不用先右键
  editor.use(cardTrailingPlugin);
  // 空文档在空段落上显示「开始书写…」提示，其它空行也有「输入内容…」
  editor.use(emptyLineHint);

  // 代码块换成 CodeMirror 视图：语法高亮、行号、复制按钮都交给这个节点视图，
  // 仍然读写 commonmark 的 code_block，Markdown 源文件不受影响。
  editor.use(codeBlockComponent);
  // 代码块 CM 的只读状态要跟着阅读/编辑模式走，见 codeblock.ts 里的说明
  editor.use(codeBlockEditablePlugin);
  editor.config((ctx) => {
    ctx.update(codeBlockConfig.key, (prev) => ({ ...prev, ...codeBlockOptions }));
  });

  // 公式是扩展插件：设置里开启才挂进编辑器，关掉就完全不参与解析
  if (props.math) for (const p of mathPlugins) editor.use(p as any);
  return editor;
});

watch(loading, (v) => {
  if (!v) onReady();
});

onMounted(() => {
  // 代码块折叠与复制反馈：Milkdown 的代码块是 CodeMirror 视图，只能在 DOM 层加，
  // 放在这里而不是 onReady 里，免得 ready 链路上任何一步抛错就整个丢掉了
  if (!unbindCodeExtras) unbindCodeExtras = bindCodeBlockExtras();
  // 兜底：部分时序下 loading 可能已是 false
  setTimeout(() => {
    if (!loading.value) onReady();
  }, 0);
});

/** 把手交给外层，并按当前模式决定是否可编辑 */
let lastEditor: any = null;
let unbindCodeExtras: (() => void) | null = null;
function onReady() {
  const ed = get();
  if (!ed) return;
  lastEditor = ed;
  setEditor(ed);
  applyEditable(app.mode);
  syncSpellcheck();
  emit("ready");
  fixImages();
  bindPaste();
  bindLinks();
  bindPaperClick();
  bindCodeLanguageInput();
  // 代码块折叠与复制反馈（Milkdown 的代码块是 CodeMirror 视图，只能在 DOM 层加）
  unbindCodeExtras?.();
  unbindCodeExtras = bindCodeBlockExtras();
}

/** 设置里的拼写检查落到 ProseMirror 的 contenteditable 上 */
function syncSpellcheck() {
  const dom = rootEl?.querySelector(".ProseMirror") as HTMLElement | null;
  if (dom) dom.spellcheck = !!app.settings.spellcheck;
}

watch(() => app.settings.spellcheck, syncSpellcheck);

/* ------------------------------- 粘贴图片 ------------------------------- */

let pasteBound = false;

function extOf(mime: string) {
  if (mime === "image/jpeg") return "jpg";
  if (mime === "image/gif") return "gif";
  if (mime === "image/webp") return "webp";
  if (mime === "image/bmp") return "bmp";
  if (mime === "image/svg+xml") return "svg";
  if (mime === "image/avif") return "avif";
  return "png";
}

function pastedName(mime: string, i: number) {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  const ts = `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  return `粘贴图片-${ts}${i ? `-${i + 1}` : ""}.${extOf(mime)}`;
}

/** 剪贴板里的图片先入附件库，正文里只放 docimg://@id，不塞 base64 */
async function onPaste(ev: ClipboardEvent) {
  if (app.mode !== "edit") return;
  const dt = ev.clipboardData;
  if (!dt) return;
  const files: File[] = [];
  for (const it of Array.from(dt.items ?? [])) {
    if (it.kind === "file" && it.type.startsWith("image/")) {
      const f = it.getAsFile();
      if (f) files.push(f);
    }
  }
  if (!files.length) return;

  ev.preventDefault();
  ev.stopPropagation();

  let inserted = 0;
  for (let i = 0; i < files.length; i++) {
    const f = files[i];
    try {
      const bytes = Array.from(new Uint8Array(await f.arrayBuffer()));
      const att = await importAttachmentBytes(pastedName(f.type || "image/png", i), bytes);
      await refreshAttachments();
      const id = att.id;
      if (!id) throw new Error("没有拿到附件 id");
      if (insertImage(attachmentUrl(id), att.name)) inserted++;
    } catch (e: any) {
      toast(`图片保存失败：${e?.message ?? e}`);
    }
  }
  if (inserted) toast(`已保存 ${inserted} 张图片到附件库`);
}

function bindPaste() {
  if (pasteBound || !rootEl) return;
  rootEl.addEventListener("paste", onPaste, true);
  pasteBound = true;
}

/* 正文里的链接：阅读模式下直接点，编辑模式 Ctrl / Cmd + 点击；附件链接走另存为 */
function onLinkClick(ev: MouseEvent) {
  const a = (ev.target as HTMLElement | null)?.closest("a[href]") as HTMLAnchorElement | null;
  if (!a) return;
  const href = a.getAttribute("href") || "";
  const plain = app.mode !== "edit" || ev.ctrlKey || ev.metaKey;
  if (!plain) return;
  const att = href.match(/^(?:docimg:\/\/@?|https?:\/\/docimg\.localhost\/att\/)([A-Za-z0-9_-]+)$/i);
  if (att) {
    ev.preventDefault();
    ev.stopPropagation();
    const name = (a.textContent || "").trim() || "附件";
    saveAttachmentAs(`docimg://@${att[1]}`, name).catch(() => toast("附件另存为失败"));
    return;
  }
  if (!/^(https?:|mailto:)/i.test(href)) return;
  ev.preventDefault();
  ev.stopPropagation();

  // 外部链接一律先确认：避免误点后直接在 WebView 里弹出网页窗口。
  // 确认后才交给系统默认浏览器或邮件程序，文档窗口本身不加载网页。
  const isWeb = /^https?:/i.test(href);
  void (async () => {
    const ok = await askConfirm({
      title: isWeb ? "在浏览器中打开？" : "打开外部链接？",
      message: isWeb
        ? `即将用系统默认浏览器访问：\n${href}`
        : `即将调用系统默认程序打开：\n${href}`,
      ok: isWeb ? "在浏览器打开" : "打开",
    });
    if (!ok) return;
    openUrl(href).catch(() => toast("这个链接打不开"));
  })();
}

let linkBound = false;
function bindLinks() {
  if (linkBound || !rootEl) return;
  rootEl.addEventListener("click", onLinkClick, true);
  linkBound = true;
}

/* ------------------------- 纸面空白处点一下就落光标 ------------------------- */

let paperBound = false;

/**
 * 正文下面那片留白，点一下应该能接着写。
 *
 * 浏览器默认只认真正有字的行：点在段落外面的纸面上什么都不会发生，
 * 于是「源码里明明有最后一个空行，排版视图却点不进去」。
 * 这里把鼠标坐标翻成文档位置，点在正文上方/下方就直接落到开头/末尾。
 *
 * 监听挂在 document 上而不是纸面节点：切一次源码视图，`.paper` 会整个重建，
 * 挂在旧节点上就再也收不到事件了。
 */
function onPaperMouseDown(e: MouseEvent) {
  if (app.mode !== "edit" || e.button !== 0) return;
  const target = e.target as HTMLElement | null;
  // 正文、卡片、代码块里的点击都归 ProseMirror 自己管；按钮之类的照常点
  if (!target || target.closest(".ProseMirror, button, a, input, textarea, select")) return;
  const view = getView();
  if (!view || !view.editable) return;
  const paper = view.dom.closest(".paper") as HTMLElement | null;
  if (!paper || !paper.contains(target)) return;
  // 只在「只是纸」的那几层上接管（纸面本身、编辑器外层容器），
  // 免得把编辑器里那些浮层的点击也一起吃掉
  const surface =
    target === paper ||
    target.classList.contains("milkdown") ||
    target.classList.contains("milkdown-wrap");
  if (!surface) return;

  e.preventDefault();
  const { doc, schema } = view.state;
  const para = schema.nodes.paragraph;
  let tr = view.state.tr;
  // 文末没有落脚的空段落时先补一行（刚打开的老文档就是这样）
  if (para && !isBlankTextblock(doc.lastChild)) {
    tr = tr.insert(doc.content.size, para.create());
  }

  const rect = view.dom.getBoundingClientRect();
  const size = tr.doc.content.size;
  let pos = size;
  if (e.clientY < rect.top) {
    pos = 0;
  } else if (e.clientY <= rect.bottom) {
    // 落在正文的左右留白里：按纵向位置就近插进去
    const hit = view.posAtCoords({ left: e.clientX, top: e.clientY });
    if (hit) pos = Math.min(Math.max(hit.pos, 0), size);
    else pos = 0;
  }

  tr = tr.setSelection(Selection.near(tr.doc.resolve(pos), e.clientY < rect.top ? 1 : -1));
  view.dispatch(tr.scrollIntoView());
  view.focus();
}

function bindPaperClick() {
  if (paperBound) return;
  document.addEventListener("mousedown", onPaperMouseDown, true);
  paperBound = true;
}

/**
 * 代码块语言：下拉列表里的搜索框同时当输入框用。
 * 输入列表里没有的语言后按回车，直接把当前块的 language 属性改掉；
 * 这样仍然沿用 Milkdown 自带的高亮和语言别名，不用自己维护一份语言表。
 */
let codeLanguageBound = false;

function bindCodeLanguageInput() {
  if (codeLanguageBound || !rootEl) return;
  rootEl.addEventListener("keydown", onCodeLanguageKeydown, true);
  rootEl.addEventListener("keydown", onEmptyCodeBlockKey, true);
  rootEl.addEventListener("keydown", onAttachmentKey, true);
  rootEl.addEventListener("keydown", onTabKey, true);
  rootEl.addEventListener("keydown", onCtrlEnterKey, true);
  rootEl.addEventListener("keydown", onSelectAllKey, true);
  rootEl.addEventListener("keydown", onHeadingKey, true);
  codeLanguageBound = true;
}

/**
 * Ctrl/Cmd + A：全选必须包含图表、附件这类原子卡。
 * 浏览器原生全选只会框住文字，后面的卡片会漏掉，删完就剩一张空图。
 */
function onSelectAllKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing || e.repeat) return;
  if (e.key.toLowerCase() !== "a" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
  const target = e.target as HTMLElement | null;
  if (!target?.closest?.(".ProseMirror")) return;
  // 代码块（CodeMirror）、输入框里的 Ctrl+A 归它们自己管
  if (target.closest("input, textarea, select, .cm-content, iframe")) return;
  const view = getView();
  if (!view || !view.editable) return;
  e.preventDefault();
  e.stopPropagation();
  const { state } = view;
  view.dispatch(state.tr.setSelection(new AllSelection(state.doc)));
  view.focus();
}

/**
 * Ctrl / Cmd + 1…6：把光标所在的块设成对应级别的标题。
 * 已经在这一级了再按一次回正文——跟工具栏那排「正文 / 一级标题…」一致，
 * 省掉「先选正文再选别的」这一步。
 */
function onHeadingKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing || e.repeat) return;
  if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
  if (!/^[1-6]$/.test(e.key)) return;
  const target = e.target as HTMLElement | null;
  if (!target?.closest?.(".ProseMirror")) return;
  // 代码块（CodeMirror）、输入框里敲数字归它们自己
  if (target.closest("input, textarea, select, .cm-content, iframe")) return;
  const view = getView();
  if (!view || !view.editable) return;
  const level = Number(e.key);
  e.preventDefault();
  e.stopPropagation();
  run(wrapInHeadingCommand, blockState().heading === level ? 0 : level);
}

/**
 * Tab 留在编辑器里：列表里缩进/回退、表格里换格、普通段落不做别的也不让焦点跑掉。
 * 代码块（CodeMirror）、输入框这些自己管 Tab 的地方直接放过。
 */
function onTabKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing) return;
  if (e.key !== "Tab" || e.ctrlKey || e.metaKey || e.altKey) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest?.("input, textarea, select, button, .cm-content, iframe")) return;
  if (!target?.closest?.(".ProseMirror")) return;
  const res = tabIndent(e.shiftKey);
  if (res === "none") return;
  e.preventDefault();
  e.stopPropagation();
}

/** Ctrl/Cmd + Enter：不管光标在哪，都在当前顶层块后面接一个空段落并挪过去 */
function onCtrlEnterKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing) return;
  if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest?.("input, textarea, select, button, .cm-content, iframe")) return;
  if (!target?.closest?.(".ProseMirror")) return;
  if (!appendParagraphAfterSelection()) return;
  e.preventDefault();
  e.stopPropagation();
}

/** 空代码块里的退格会被 CodeMirror 自己吃掉，直接在捕获阶段把整块删掉 */
function onEmptyCodeBlockKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing) return;
  if (e.key !== "Backspace" && e.key !== "Delete") return;
  const target = e.target as HTMLElement | null;
  if (!target?.closest?.(".cm-content")) return;
  const block = target.closest(".milkdown-code-block") as HTMLElement | null;
  if (!block) return;
  const content = block.querySelector(".cm-content") as HTMLElement | null;
  if (!content || content.textContent?.trim()) return;
  e.preventDefault();
  e.stopPropagation();
  deleteCodeBlockDom(block);
}

/** 删除空行 / 附件卡后，光标放到最近的可编辑段落，避免落到下一张卡上被整卡选中 */
function textSelectionNear(doc: any, pos: number) {
  let offset = 0;
  let before: any = null;
  for (let i = 0; i < doc.childCount; i++) {
    const child = doc.child(i);
    if (child.isTextblock) {
      const start = offset + 1;
      const end = start + child.content.size;
      if (start >= pos) return TextSelection.create(doc, start);
      before = TextSelection.create(doc, Math.min(Math.max(pos, start), end));
    }
    offset += child.nodeSize;
  }
  return before ?? Selection.near(doc.resolve(Math.min(pos, doc.content.size)));
}

/**
 * 删掉两张卡片之间那条空行之后，光标就停在那条缝里（GapCursor）：
 * 一打字会自动长出段落，不用先跳到别处再回来。给不了才退回最近的文本块。
 */
function caretBetween(doc: any, pos: number) {
  try {
    const $pos = doc.resolve(pos);
    if ($pos.nodeBefore?.isBlock && $pos.nodeAfter?.isBlock) return new GapCursor($pos);
  } catch {
    /* 位置对不上就走兜底 */
  }
  return textSelectionNear(doc, pos);
}

/**
 * 附件卡与附件之间那条空行（Markdown 里就是一个 br）：
 * - 选中附件卡后按 Delete / Backspace 直接删卡；
 * - 光标停在紧挨附件卡的空段落里，按 Delete / Backspace 只删空行，不误删卡片。
 */
function onAttachmentKey(e: KeyboardEvent) {
  if (app.mode !== "edit" || e.isComposing) return;
  if (e.key !== "Backspace" && e.key !== "Delete") return;
  if (e.ctrlKey || e.metaKey || e.altKey) return;

  const target = e.target as HTMLElement | null;
  if (target?.closest?.("input, textarea, select, button, .cm-content, iframe")) return;

  const view = getView();
  if (!view || !view.editable) return;
  const sel = view.state.selection;

  // 点附件卡后是 NodeSelection：Delete / Backspace 都只删这张卡
  if (sel instanceof NodeSelection && sel.node.type.name === "attachment") {
    e.preventDefault();
    e.stopPropagation();
    let tr = view.state.tr.delete(sel.from, sel.to);
    if (tr.doc.childCount === 0) {
      const p = view.state.schema.nodes.paragraph?.create();
      if (p) tr.insert(0, p);
    }
    tr.setSelection(textSelectionNear(tr.doc, sel.from));
    view.dispatch(tr.scrollIntoView());
    view.focus();
    return;
  }

  if (!sel.empty || sel.$from.parent.type.name !== "paragraph") return;
  const parent = sel.$from.parent;
  const blank =
    parent.content.size === 0 ||
    (parent.content.size === 1 && parent.firstChild?.type.name === "hardbreak");
  if (!blank) return;

  const start = sel.$from.before(sel.$from.depth);
  const end = sel.$from.after(sel.$from.depth);
  const prev = view.state.doc.resolve(start).nodeBefore;
  const next = view.state.doc.resolve(end).nodeAfter;
  if (prev?.type.name !== "attachment" && next?.type.name !== "attachment") return;

  e.preventDefault();
  e.stopPropagation();
  let tr = view.state.tr.delete(start, end);
  if (tr.doc.childCount === 0) {
    const p = view.state.schema.nodes.paragraph?.create();
    if (p) tr.insert(0, p);
  }
  tr.setSelection(caretBetween(tr.doc, start));
  view.dispatch(tr.scrollIntoView());
  view.focus();
}

function onCodeLanguageKeydown(e: KeyboardEvent) {
  if (e.key !== "Enter" || e.isComposing) return;
  const target = e.target as HTMLElement | null;
  const input = target?.closest?.(".search-input") as HTMLInputElement | null;
  if (!input) return;
  const raw = (input.value ?? "").trim();
  if (!raw) return;
  const block = input.closest(".milkdown-code-block") as HTMLElement | null;
  if (!block) return;
  e.preventDefault();
  e.stopPropagation();
  if (setCodeBlockLanguage(block, raw)) {
    setTimeout(() => {
      const btn = block.querySelector<HTMLElement>(".language-button");
      if (btn?.dataset.expanded === "true") btn.click();
      else input.blur();
    }, 0);
  }
}

function setCodeBlockLanguage(block: HTMLElement, raw: string): boolean {
  const view = getView();
  if (!view || !view.editable) return false;
  const cleaned = raw.replace(/[`\s]+/g, "").slice(0, 32);
  if (!cleaned) return false;
  // 这几个写法在界面上本来就显示成“Text”，落盘时也保持无语言标记
  const language = /^(text|plaintext|plain|无)$/i.test(cleaned) ? "" : cleaned;

  let pos = -1;
  try {
    pos = view.posAtDOM(block, 0);
  } catch {
    return false;
  }

  const nodeAt = (at: number) => {
    try {
      return view.state.doc.nodeAt(at);
    } catch {
      return null;
    }
  };

  let start = -1;
  let node: any = null;
  if (nodeAt(pos)?.type?.name === "code_block") {
    start = pos;
    node = nodeAt(pos);
  } else {
    const $pos = view.state.doc.resolve(pos);
    for (let d = $pos.depth; d > 0; d--) {
      if ($pos.node(d).type.name === "code_block") {
        start = $pos.before(d);
        node = $pos.node(d);
        break;
      }
    }
  }
  if (start < 0 || !node) return false;
  if ((node.attrs.language ?? "") === language) return true;

  try {
    view.dispatch(
      view.state.tr.setNodeMarkup(start, undefined, { ...node.attrs, language })
    );
    return true;
  } catch (err) {
    console.warn("[editor] set code language failed", err);
    return false;
  }
}

// 阅读/编辑切换时实时同步（不依赖外层事件）
watch(
  () => app.mode,
  (m) => applyEditable(m)
);

onBeforeUnmount(() => {
  unbindCodeExtras?.();
  unbindCodeExtras = null;
  if (rootEl) {
    rootEl.removeEventListener("paste", onPaste, true);
    rootEl.removeEventListener("click", onLinkClick, true);
    rootEl.removeEventListener("keydown", onCodeLanguageKeydown, true);
    rootEl.removeEventListener("keydown", onEmptyCodeBlockKey, true);
    rootEl.removeEventListener("keydown", onAttachmentKey, true);
    rootEl.removeEventListener("keydown", onTabKey, true);
    rootEl.removeEventListener("keydown", onCtrlEnterKey, true);
    rootEl.removeEventListener("keydown", onHeadingKey, true);
  }
  if (paperBound) document.removeEventListener("mousedown", onPaperMouseDown, true);
  paperBound = false;
  pasteBound = false;
  linkBound = false;
  codeLanguageBound = false;
  if (lastEditor) clearEditor(lastEditor);
});

/* 把 markdown 里的 attachments/xxx 相对路径换成可显示的绝对地址 */
async function fixImages() {
  if (!rootEl) return;
  const run = async () => {
    const imgs = rootEl!.querySelectorAll('img[src^="attachments/"]');
    for (const img of Array.from(imgs)) {
      const rel = img.getAttribute("src") ?? "";
      const url = await resolveAsset(rel);
      if (url) img.setAttribute("src", url);
    }
  };
  run();
  const ob = new MutationObserver(() => run());
  ob.observe(rootEl, { subtree: true, childList: true, attributes: true, attributeFilter: ["src"] });
}

defineExpose({ getEditor: get });
</script>

<template>
  <div class="milkdown-wrap" :class="{ loading }">
    <Milkdown />
  </div>
</template>
