<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";
import Icon from "./Icon.vue";
import type { TreeNode } from "../lib/types";
import { app, exportDocAsHtml, exportDocAsPdf, lockNow, newDoc, openDoc, toggleTheme } from "../lib/store";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ (e: "close"): void }>();

const q = ref("");
const idx = ref(0);
const input = ref<HTMLInputElement | null>(null);

interface Item {
  id: string;
  label: string;
  hint?: string;
  icon: string;
  run: () => void;
}

function flatten(n: TreeNode | null, out: TreeNode[] = []): TreeNode[] {
  if (!n) return out;
  for (const c of n.children) {
    if (c.isDir) flatten(c, out);
    else out.push(c);
  }
  return out;
}

const docs = computed(() => flatten(app.tree));

const actions = computed<Item[]>(() => [
  { id: "a-new", label: "新建文档", hint: "Ctrl N", icon: "plus", run: () => newDoc() },
  { id: "a-att", label: "打开附件库", hint: "Ctrl Shift A", icon: "clip", run: () => (app.view = "attachments") },
  { id: "a-set", label: "打开设置", hint: "Ctrl ,", icon: "settings", run: () => (app.view = "settings") },
  { id: "a-theme", label: "切换明暗主题", hint: "", icon: "moon", run: () => toggleTheme() },
  { id: "a-html", label: "当前文档导出 HTML", hint: "图片内联，单文件", icon: "export", run: () => exportDocAsHtml() },
  { id: "a-pdf", label: "当前文档导出 PDF", hint: "A4 排版", icon: "export", run: () => exportDocAsPdf() },
  { id: "a-lock", label: "锁定文档库", hint: "", icon: "lock", run: () => lockNow() },
]);

const items = computed<Item[]>(() => {
  const k = q.value.trim().toLowerCase();
  const docItems: Item[] = docs.value
    .filter((d) => !k || d.path.toLowerCase().includes(k))
    .slice(0, 8)
    .map((d) => ({
      id: d.path,
      label: d.name.replace(/\.md$/i, ""),
      hint: d.path.replace(/\.md$/i, ""),
      icon: "file",
      run: () => openDoc(d.path),
    }));
  const actItems = actions.value.filter((a) => !k || a.label.toLowerCase().includes(k));
  return [...docItems, ...actItems];
});

watch(
  () => props.open,
  async (v) => {
    if (v) {
      q.value = "";
      idx.value = 0;
      await nextTick();
      input.value?.focus();
    }
  }
);

watch(items, () => (idx.value = 0));

function run(it?: Item) {
  const target = it ?? items.value[idx.value];
  if (!target) return;
  target.run();
  emit("close");
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") {
    emit("close");
    return;
  }
  if (e.key === "ArrowDown") {
    e.preventDefault();
    idx.value = Math.min(idx.value + 1, items.value.length - 1);
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    idx.value = Math.max(idx.value - 1, 0);
  } else if (e.key === "Enter") {
    e.preventDefault();
    run();
  }
}

onMounted(() => input.value?.focus());
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="overlay" @click.self="emit('close')">
      <div class="palette fade-up">
        <div class="palette-input">
          <Icon name="search" size="sm" />
          <input
            ref="input"
            v-model="q"
            placeholder="搜索文档、执行命令…"
            @keydown="onKey"
          />
          <span class="kbd">Esc</span>
        </div>
        <div class="palette-list">
          <div class="lbl">文档</div>
          <button
            v-for="(it, i) in items.slice(0, 12)"
            :key="it.id"
            class="palette-item"
            :class="{ on: i === idx }"
            @mouseenter="idx = i"
            @click="run(it)"
          >
            <Icon :name="it.icon" size="sm" />
            <span class="t">{{ it.label }}</span>
            <span v-if="it.hint" class="h">{{ it.hint }}</span>
          </button>
          <div v-if="!items.length" class="lbl">没有匹配的内容</div>
        </div>
        <div class="palette-foot">
          <span><span class="kbd">↑</span><span class="kbd">↓</span> 选择</span>
          <span><span class="kbd">Enter</span> 打开</span>
        </div>
      </div>
    </div>
  </Teleport>
</template>
