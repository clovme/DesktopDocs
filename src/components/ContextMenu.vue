<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import {
  app,
  activeTab,
  copyDocText,
  duplicateActive,
  toast,
} from "../lib/store";
import * as el from "../lib/editor";
import { copyText, readText } from "../lib/clipboard";
import {
  toggleStrongCommand,
  toggleEmphasisCommand,
  toggleInlineCodeCommand,
  wrapInHeadingCommand,
} from "@milkdown/kit/preset/commonmark";

const open = ref(false);
const x = ref(0);
const y = ref(0);
const hasSelection = ref(false);
const box = ref<HTMLElement | null>(null);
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
  open.value = true;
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
}

function onDown(e: MouseEvent) {
  if (!open.value) return;
  if (box.value && box.value.contains(e.target as Node)) return;
  close();
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") close();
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
      if (hasSelection.value) {
        const s = el.selectionInfo();
        if (await copyText(s.text)) toast(`已复制选区 · ${s.text.length} 字符`);
      } else {
        await copyDocText();
      }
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
    case "italic":
    case "code":
    case "h2": {
      const map: Record<string, any> = {
        bold: toggleStrongCommand,
        italic: toggleEmphasisCommand,
        code: toggleInlineCodeCommand,
      };
      if (kind === "h2") el.run(wrapInHeadingCommand, 2);
      else el.run(map[kind]);
      break;
    }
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
    <button class="mi" :disabled="!hasSelection" @click="act('cut')">
      <span>剪切</span><em>Ctrl+X</em>
    </button>
    <button class="mi" @click="act('copy')">
      <span>{{ hasSelection ? "复制" : "复制全文" }}</span><em>Ctrl+C</em>
    </button>
    <button class="mi" :disabled="!editable" @click="act('paste')">
      <span>粘贴</span><em>Ctrl+V</em>
    </button>
    <button class="mi" @click="act('selectAll')">
      <span>全选</span><em>Ctrl+A</em>
    </button>

    <div class="sep"></div>

    <template v-if="editable">
      <template v-if="!blockTarget">
        <button class="mi" @click="act('bold')"><span>加粗</span><em>Ctrl+B</em></button>
        <button class="mi" @click="act('italic')"><span>斜体</span><em>Ctrl+I</em></button>
        <button class="mi" @click="act('code')"><span>行内代码</span></button>
        <button class="mi" @click="act('h2')"><span>设为二级标题</span></button>
        <div class="sep"></div>
        <button class="mi" :disabled="!hasDoc" @click="act('duplicate')">
          <span>另存为副本</span>
        </button>
        <button class="mi" @click="act('toRead')"><span>切换到阅读</span></button>
      </template>
      <template v-else>
        <button v-if="canAppend" class="mi" @click="act('appendBreak')">
          <span>追加换行</span>
        </button>
        <div v-if="canAppend" class="sep"></div>
        <button class="mi danger" @click="act(deleteKind)">
          <span>{{ deleteLabel }}</span>
        </button>
      </template>
    </template>
    <template v-else>
      <button class="mi" :disabled="!hasDoc" @click="act('duplicate')">
        <span>另存为副本</span>
      </button>
      <button class="mi" @click="act('toEdit')"><span>转到编辑</span></button>
    </template>
  </div>
</template>
