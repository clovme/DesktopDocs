<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import Icon from "./Icon.vue";
import { app } from "../lib/store";
import {
  closeFind,
  collectHits,
  findUi,
  inSourceMode,
  paint,
  replaceAll,
  replaceOne,
  scrollToHit,
  type Hit,
} from "../lib/find";
import { editorVersion } from "../lib/editor";

const props = defineProps<{ scroller?: HTMLElement | null }>();

const inputEl = ref<HTMLInputElement | null>(null);
const repEl = ref<HTMLInputElement | null>(null);
const hits = ref<Hit[]>([]);
const index = ref(0);

const count = computed(() => {
  if (!findUi.query.trim()) return "";
  if (!hits.value.length) return "无结果";
  const cur = Math.min(index.value + 1, hits.value.length);
  return `${cur}/${hits.value.length}`;
});

const canReplace = computed(() => inSourceMode() || app.mode === "edit");

// 阅读视图只有「查」：替换入口整块不渲染（Ctrl+H 也不该把它叫出来）
const showReplace = computed(() => canReplace.value && findUi.replace);

function refresh() {
  hits.value = collectHits(findUi.query.trim());
  if (index.value >= hits.value.length) index.value = 0;
  paint(hits.value, index.value);
}

watch(
  () => findUi.query,
  () => {
    index.value = 0;
    refresh();
  }
);

watch(
  () => findUi.open,
  async (open) => {
    if (open) await init();
  }
);

async function init() {
  await nextTick();
  inputEl.value?.focus();
  inputEl.value?.select();
  index.value = 0;
  refresh();
}

// 切文档 / 编辑器重建后重新算命中，别把旧文档的高亮留在这
watch([() => app.active, editorVersion], () => {
  if (findUi.open) refresh();
});

function step(dir: number) {
  const n = hits.value.length;
  if (!n) return;
  index.value = (index.value + dir + n) % n;
  paint(hits.value, index.value);
  scrollToHit(hits.value[index.value], props.scroller ?? null);
  // 源码视图里滚动会把焦点给 textarea，抢回来，好接着在查找框里输入
  if (inSourceMode()) nextTick(() => inputEl.value?.focus());
}

function doReplaceOne() {
  if (!canReplace.value) return;
  const hit = hits.value[index.value];
  if (!hit) return;
  if (replaceOne(hit, findUi.replacement)) refresh();
}

function doReplaceAll() {
  if (!canReplace.value) return;
  if (!hits.value.length) return;
  replaceAll(hits.value, findUi.replacement);
  index.value = 0;
  refresh();
}

function close() {
  closeFind();
}

/**
 * Tab 在查找条里的走法：查找框 →（替换行开着时）替换框。
 *
 * 这两个输入框之间夹着「上一个 / 下一个 / 替换 / 关闭」几个图标按钮，
 * 交给浏览器自己排的话，Tab 会先在这些按钮上挨个转一圈，看起来就像
 * 根本没跳到第二个输入框。这些按钮都有键盘等价键（Enter / Shift+Enter /
 * Ctrl+H / Esc），所以干脆让它们退出 Tab 序列，Tab 只在输入框之间走。
 */
function onQueryTab(e: KeyboardEvent) {
  if (e.key !== "Tab" || e.shiftKey) return;
  if (!showReplace.value) return;
  e.preventDefault();
  repEl.value?.focus();
  repEl.value?.select();
}

/** 替换框里继续按 Tab：绕回查找框，两个框之间来回倒 */
function onRepTab(e: KeyboardEvent) {
  if (e.key !== "Tab" || !e.shiftKey) return;
  e.preventDefault();
  inputEl.value?.focus();
  inputEl.value?.select();
}

function onGlobalKey(e: KeyboardEvent) {
  if (!findUi.open) return;
  const ctrl = e.ctrlKey || e.metaKey;
  const lower = e.key.toLowerCase();
  // 条已经开着时再按 Ctrl+F：把焦点放回查找框并全选，方便直接改词
  if (ctrl && !e.shiftKey && lower === "f") {
    e.preventDefault();
    inputEl.value?.focus();
    inputEl.value?.select();
    return;
  }
  if (ctrl && !e.shiftKey && lower === "h") {
    e.preventDefault();
    if (canReplace.value) findUi.replace = true;
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    close();
    return;
  }
  // F3 / Ctrl+G 找不到浏览器默认了，这里补上「下一个」
  if (e.key === "F3" || ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "g")) {
    e.preventDefault();
    step(1);
  }
}

onMounted(() => {
  window.addEventListener("keydown", onGlobalKey, true);
  init();
});
onBeforeUnmount(() => window.removeEventListener("keydown", onGlobalKey, true));
</script>

<template>
  <div class="findbar" @keydown.esc.prevent.stop="close">
    <div class="row">
      <Icon name="search" size="sm" />
      <input
        ref="inputEl"
        v-model="findUi.query"
        spellcheck="false"
        placeholder="在本篇里查找"
        @keydown.enter.prevent="step($event.shiftKey ? -1 : 1)"
        @keydown.tab="onQueryTab"
        @keydown.esc.prevent.stop="close"
      />
      <span class="cnt">{{ count }}</span>
      <button class="nav" tabindex="-1" title="上一个（Shift+Enter）" @click="step(-1)">
        <Icon name="chev" class="to-up" />
      </button>
      <button class="nav" tabindex="-1" title="下一个（Enter）" @click="step(1)">
        <Icon name="chev" class="to-down" />
      </button>
      <span v-if="canReplace" class="split"></span>
      <button
        v-if="canReplace"
        class="txt"
        :class="{ on: findUi.replace }"
        title="替换（Ctrl+H）"
        @click="findUi.replace = !findUi.replace"
      >
        替换
      </button>
      <button class="nav" tabindex="-1" title="关闭（Esc）" @click="close">
        <Icon name="close" size="sm" />
      </button>
    </div>

    <div v-if="showReplace" class="row rep">
      <Icon name="swap" size="sm" />
      <input
        ref="repEl"
        v-model="findUi.replacement"
        spellcheck="false"
        placeholder="替换成（留空就是删掉）"
        @keydown.enter.prevent="doReplaceOne"
        @keydown.tab="onRepTab"
      />
      <button class="txt" :disabled="!hits.length" @click="doReplaceOne">替换</button>
      <button class="txt" :disabled="!hits.length" @click="doReplaceAll">全部替换</button>
    </div>
  </div>
</template>
