/**
 * 正文右键菜单。
 *
 * 菜单项是一份数据（label / icon / hint / note / danger / disabled / divider / children），
 * 模板只负责把这份数据画出来，加一项不用再改 HTML。
 * 带 children 的项按子菜单处理：悬停或点击展开，放不下时自动翻到左侧。
 */

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { app, activeTab, copyDocText, duplicateActive, toast } from "../lib/store";
import * as el from "../lib/editor";
import { copyText, readText } from "../lib/clipboard";
import {
  toggleStrongCommand,
  toggleEmphasisCommand,
  toggleInlineCodeCommand,
  turnIntoTextCommand,
  wrapInHeadingCommand,
} from "@milkdown/kit/preset/commonmark";
import Icon from "./Icon.vue";

type CtxItem = {
  id: string;
  label?: string;
  /** Icon.vue 里的图标名 */
  icon?: string;
  /** 右侧的状态提示，如「当前」 */
  note?: string;
  /** 右侧的快捷键，如 Ctrl+C */
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  /** 选中态（子菜单里标出当前标题级别） */
  on?: boolean;
  divider?: boolean;
  children?: CtxItem[];
};

const open = ref(false);
const x = ref(0);
const y = ref(0);
const hasSelection = ref(false);
const heading = ref(0);
const box = ref<HTMLElement | null>(null);
const sub = ref<{ id: string; items: CtxItem[] } | null>(null);
const subBox = ref<HTMLElement | null>(null);
const subX = ref(0);
const subY = ref(0);
const attachmentId = ref("");
const attachmentName = ref("");
const attachmentPos = ref(-1);
let attachmentDom: HTMLElement | null = null;
const imageActive = ref(false);
let imageDom: HTMLImageElement | null = null;
const contentBlockKind = ref<"formula" | "diagram" | "">("");
let contentBlockDom: HTMLElement | null = null;
const codeBlockActive = ref(false);
let codeBlockDom: HTMLElement | null = null;

const editable = computed(() => app.mode === "edit");
const hasDoc = computed(() => !!activeTab.value);
/** 右键落在附件/图片/公式/图表/代码块上：这些块不吃文字格式，菜单只留块操作 */
const blockTarget = computed(
  () =>
    !!attachmentId.value ||
    imageActive.value ||
    !!contentBlockKind.value ||
    codeBlockActive.value,
);
const canAppend = computed(() => !codeBlockActive.value);
const deleteKind = computed(() =>
  attachmentId.value
    ? "deleteAttachment"
    : imageActive.value
      ? "deleteImage"
      : contentBlockKind.value
        ? "deleteContentBlock"
        : "deleteCodeBlock",
);
const deleteLabel = computed(() =>
  attachmentId.value
    ? "删除附件"
    : imageActive.value
      ? "删除图片"
      : contentBlockKind.value === "formula"
        ? "删除公式"
        : contentBlockKind.value
          ? "删除图表"
          : "删除代码块",
);

/** 标题子菜单：正文 + 一到六级，当前级别标「当前」 */
const headingItems = computed<CtxItem[]>(() => {
  const levels: [number, string][] = [
    [0, "正文"],
    [1, "一级标题"],
    [2, "二级标题"],
    [3, "三级标题"],
    [4, "四级标题"],
    [5, "五级标题"],
    [6, "六级标题"],
  ];
  return levels.map(([level, label]) => ({
    id: `h${level}`,
    label,
    icon: level === 0 ? "file" : "heading",
    on: heading.value === level,
    note: heading.value === level ? "当前" : "",
  }));
});

const headingNote = computed(() => (heading.value ? `${heading.value} 级` : "正文"));

const items = computed<CtxItem[]>(() => {
  const list: CtxItem[] = [
    { id: "cut", label: "剪切", icon: "clip", hint: "Ctrl+X", disabled: !hasSelection.value },
    // 复制和复制全文分开：以前没选中时「复制」偷偷变成复制全文，按下去才发现复制了整篇
    { id: "copy", label: "复制", icon: "copy", hint: "Ctrl+C", disabled: !hasSelection.value },
    { id: "copyAll", label: "复制全文", icon: "file", hint: "Ctrl+Shift+C", disabled: !hasDoc.value },
    { id: "paste", label: "粘贴", icon: "arrowRight", hint: "Ctrl+V", disabled: !editable.value },
    { id: "selectAll", label: "全选", icon: "checkSquare", hint: "Ctrl+A" },
    { id: "sep1", divider: true },
  ];

  if (!editable.value) {
    list.push(
      { id: "duplicate", label: "另存为副本", icon: "fileAdd", disabled: !hasDoc.value },
      { id: "toEdit", label: "转到编辑", icon: "pen" }
    );
    return list;
  }

  if (blockTarget.value) {
    if (canAppend.value) {
      list.push({ id: "appendBreak", label: "追加换行", icon: "plus" });
      list.push({ id: "sep2", divider: true });
    }
    list.push({ id: deleteKind.value, label: deleteLabel.value, icon: "trash", danger: true });
    list.push({ id: "sep3", divider: true });
    list.push(
      { id: "duplicate", label: "另存为副本", icon: "fileAdd", disabled: !hasDoc.value },
      { id: "toRead", label: "切换到阅读", icon: "eye" }
    );
    return list;
  }

  list.push(
    { id: "heading", label: "标题", icon: "heading", note: headingNote.value, children: headingItems.value },
    { id: "bold", label: "加粗", icon: "bold", hint: "Ctrl+B" },
    { id: "italic", label: "斜体", icon: "italic", hint: "Ctrl+I" },
    { id: "code", label: "行内代码", icon: "code" },
    { id: "sep4", divider: true },
    { id: "duplicate", label: "另存为副本", icon: "fileAdd", disabled: !hasDoc.value },
    { id: "toRead", label: "切换到阅读", icon: "eye" }
  );
  return list;
});

function onContext(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (!t) return;
  // 只在正文/编辑器区域接管右键，其它位置打包后由 prevent-default 屏蔽
  if (!t.closest(".milkdown-wrap") && !t.closest(".paper")) return;
  e.preventDefault();
  e.stopPropagation();
  const att = t.closest(".md-attachment-card") as HTMLElement | null;
  attachmentDom = att;
  attachmentId.value = att?.dataset.docAttachment ?? "";
  attachmentName.value = att?.dataset.name ?? "";
  attachmentPos.value = -1;
  if (att) {
    try {
      const view = el.getView();
      if (view) attachmentPos.value = view.posAtDOM(att, 0);
    } catch {
      /* DOM 已经换掉时退回按 id 查找 */
    }
  }
  const img = t.closest(".ProseMirror img") as HTMLImageElement | null;
  imageDom =
    img && !img.classList.contains("ProseMirror-separator") && !img.closest(".md-attachment-card")
      ? img
      : null;
  imageActive.value = !!imageDom;
  const mathDom = t.closest(".md-math-block, .md-math-inline") as HTMLElement | null;
  const diagramDom = t.closest(".md-diagram-mermaid, .md-diagram-chart") as HTMLElement | null;
  contentBlockDom = mathDom ?? diagramDom;
  contentBlockKind.value = mathDom ? "formula" : diagramDom ? "diagram" : "";
  const code = t.closest(".milkdown-code-block") as HTMLElement | null;
  codeBlockDom = code;
  codeBlockActive.value = !!code;
  hasSelection.value = !el.selectionInfo().empty;
  heading.value = el.blockState().heading;
  open.value = true;
  sub.value = null;
  x.value = e.clientX;
  y.value = e.clientY;
  nextTick(clamp);
}

function clamp() {
  const m = box.value;
  if (!m) return;
  const w = m.offsetWidth;
  const h = m.offsetHeight;
  x.value = Math.max(8, Math.min(x.value, window.innerWidth - w - 8));
  y.value = Math.max(8, Math.min(y.value, window.innerHeight - h - 8));
}

function close() {
  open.value = false;
  sub.value = null;
}

/** 子菜单贴着父项右缘展开；右边放不下就翻到左边，不让它被窗口切掉 */
function openSub(item: CtxItem, e: MouseEvent) {
  if (!item.children?.length) return;
  const menu = box.value?.getBoundingClientRect();
  if (!menu) return;
  const row = (e.currentTarget as HTMLElement).getBoundingClientRect();
  sub.value = { id: item.id, items: item.children };
  nextTick(() => {
    const w = subBox.value?.offsetWidth ?? 190;
    const fitsRight = menu.left + menu.width + w - 6 <= window.innerWidth - 8;
    subX.value = fitsRight ? menu.width - 6 : -w + 6;
    subY.value = Math.max(-menu.top + 8, row.top - menu.top - 5);
  });
}

function closeSub() {
  sub.value = null;
}

function onDown(e: MouseEvent) {
  if (!open.value) return;
  const target = e.target as Node;
  if (box.value && box.value.contains(target)) return;
  close();
}

function onKey(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  // Esc 先收子菜单，再按一次才关整个菜单
  if (sub.value) {
    sub.value = null;
    return;
  }
  close();
}

onMounted(() => {
  window.addEventListener("contextmenu", onContext, true);
  window.addEventListener("mousedown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);
});

onBeforeUnmount(() => {
  window.removeEventListener("contextmenu", onContext, true);
  window.removeEventListener("mousedown", onDown, true);
  window.removeEventListener("keydown", onKey, true);
  window.removeEventListener("blur", close);
  window.removeEventListener("resize", close);
});

async function act(kind: string) {
  close();
  switch (kind) {
    case "cut": {
      const s = el.cutSelection();
      if (!s) {
        toast("没有选中内容");
        return;
      }
      if (await copyText(s)) toast("已剪切到剪贴板");
      break;
    }
    case "copy": {
      const s = el.selectionInfo();
      if (!s.text) {
        toast("没有选中内容，想复制整篇请用「复制全文」");
        return;
      }
      if (await copyText(s.text)) toast(`已复制选区 · ${s.text.length} 字符`);
      break;
    }
    case "paste": {
      const txt = await readText();
      if (!txt) {
        toast("剪贴板里没有文本");
        return;
      }
      if (!el.insertText(txt)) toast("先切到编辑模式");
      break;
    }
    case "selectAll":
      el.selectAll();
      break;
    case "bold":
      el.run(toggleStrongCommand);
      break;
    case "italic":
      el.run(toggleEmphasisCommand);
      break;
    case "code":
      el.run(toggleInlineCodeCommand);
      break;
    case "copyAll":
      await copyDocText();
      break;
    case "duplicate":
      await duplicateActive();
      break;
    case "appendBreak": {
      if (!editable.value) return;
      const target = attachmentDom ?? imageDom ?? contentBlockDom;
      const names = attachmentDom
        ? (["attachment"] as const)
        : imageDom
          ? (["image"] as const)
          : (["math_block", "math_inline", "mermaid_block", "chart_block"] as const);
      const added = target ? el.appendBreakAfterDom(target, names) : false;
      if (added) toast("已在下方追加一行");
      else toast("没找到这个块，可能已经被删掉了");
      break;
    }
    case "deleteAttachment":
      if (!editable.value || !attachmentId.value) return;
      const removed = attachmentDom
        ? el.deleteAttachmentDom(attachmentDom)
        : el.deleteAttachmentNode(attachmentId.value, attachmentPos.value);
      if (removed) {
        toast(`已从文档删除「${attachmentName.value || "附件"}」，附件库仍保留`);
      } else {
        toast("没找到这个附件，可能已经被删掉了");
      }
      break;
    case "deleteImage":
      if (!editable.value || !imageDom) return;
      if (el.deleteImageDom(imageDom)) {
        toast("已从正文删除图片，附件库仍保留");
      } else {
        toast("没找到这张图片，可能已经被删掉了");
      }
      break;
    case "deleteContentBlock": {
      if (!editable.value || !contentBlockDom) return;
      const kind = contentBlockKind.value;
      if (el.deleteContentNodeDom(contentBlockDom)) {
        toast(kind === "formula" ? "已删除公式" : "已删除图表");
      } else {
        toast(kind === "formula" ? "没找到这个公式" : "没找到这张图表");
      }
      break;
    }
    case "deleteCodeBlock":
      if (!editable.value || !codeBlockDom) return;
      if (el.deleteCodeBlockDom(codeBlockDom)) toast("已删除代码块");
      else toast("没找到这个代码块，可能已经被删掉了");
      break;
    case "toEdit":
      app.mode = "edit";
      el.applyEditable("edit");
      break;
    case "toRead":
      app.mode = "read";
      el.applyEditable("read");
      break;
    default: {
      // h0 ~ h6：正文 / 一到六级标题
      const m = /^h([0-6])$/.exec(kind);
      if (!m) return;
      const level = Number(m[1]);
      if (level === 0) el.run(turnIntoTextCommand);
      else el.run(wrapInHeadingCommand, level);
    }
  }
}
</script>

<template>
  <div
    v-if="open"
    ref="box"
    class="ctx-menu"
    :style="{ left: x + 'px', top: y + 'px' }"
    @contextmenu.prevent
  >
    <template v-for="(item, i) in items" :key="item.divider ? `sep-${i}` : item.id">
      <div v-if="item.divider" class="sep" />
      <div
        v-else-if="item.children"
        class="mi sub"
        :class="{ on: sub?.id === item.id }"
        @mouseenter="openSub(item, $event)"
        @click="openSub(item, $event)"
      >
        <Icon :name="item.icon || 'chev'" />
        <span class="lb">{{ item.label }}</span>
        <em v-if="item.note">{{ item.note }}</em>
        <span class="arw"><Icon name="chev" /></span>
      </div>
      <button
        v-else
        class="mi"
        :class="{ danger: item.danger }"
        :disabled="item.disabled"
        @click="act(item.id)"
      >
        <Icon :name="item.icon || 'file'" />
        <span class="lb">{{ item.label }}</span>
        <em v-if="item.hint">{{ item.hint }}</em>
        <em v-else-if="item.note">{{ item.note }}</em>
      </button>
    </template>

    <div
      v-if="sub"
      ref="subBox"
      class="ctx-sub"
      :style="{ left: subX + 'px', top: subY + 'px' }"
      @mouseleave="closeSub"
    >
      <template v-for="(c, i) in sub.items" :key="c.divider ? `ssep-${i}` : c.id">
        <div v-if="c.divider" class="sep" />
        <button
          v-else
          class="mi"
          :class="{ on: c.on, danger: c.danger }"
          :disabled="c.disabled"
          @click="act(c.id)"
        >
          <Icon :name="c.icon || 'heading'" />
          <span class="lb">{{ c.label }}</span>
          <em v-if="c.note">{{ c.note }}</em>
        </button>
      </template>
    </div>
  </div>
</template>