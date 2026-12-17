<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import Icon from "./Icon.vue";
import TreeItem from "./TreeItem.vue";
import type { TreeNode } from "../lib/types";

defineOptions({ name: "TreeItem" });

const props = defineProps<{
  node: TreeNode;
  depth: number;
  openPaths: string[];
  selected: string[];
  renaming: string;
}>();

const emit = defineEmits<{
  (e: "toggle", path: string): void;
  (e: "ctx", node: TreeNode, x: number, y: number): void;
  (e: "pick", node: TreeNode, ev: MouseEvent): void;
  (e: "renamecommit", path: string, value: string): void;
  (e: "renamecancel"): void;
}>();

const isDir = computed(() => props.node.isDir);
/** 脑图文档单独一个图标，混在 Markdown 里也能一眼认出来 */
const isMind = computed(() => !props.node.isDir && /\.mindmap$/i.test(props.node.name));
const displayName = computed(() => props.node.name.replace(/\.(md|markdown|mindmap)$/i, ""));
const open = computed(() => props.openPaths.includes(props.node.path));
const isSelected = computed(() => props.selected.includes(props.node.path));
const isEmpty = computed(() => isDir.value && props.node.children.length === 0);

/* ---------- 行内改名 ---------- */
const editing = computed(() => props.renaming === props.node.path);
const draft = ref("");
const inputEl = ref<HTMLInputElement | null>(null);
let finished = false;

watch(
  editing,
  async (on) => {
    if (!on) return;
    finished = false;
    draft.value = props.node.name.replace(/\.(md|markdown|mindmap)$/i, "");
    await nextTick();
    inputEl.value?.focus();
    inputEl.value?.select();
  },
  { immediate: true }
);

function commit() {
  if (finished) return;
  finished = true;
  emit("renamecommit", props.node.path, draft.value);
}

function cancel() {
  if (finished) return;
  finished = true;
  emit("renamecancel");
}

/* ---------- 点击 / 菜单 ---------- */
function onClick(ev: MouseEvent) {
  emit("pick", props.node, ev);
  if (isDir.value && !ev.ctrlKey && !ev.metaKey && !ev.shiftKey) emit("toggle", props.node.path);
}

function openCtxMenu(ev: MouseEvent) {
  ev.preventDefault();
  emit("ctx", props.node, ev.clientX, ev.clientY);
}
</script>

<template>
  <div class="tree-node" :class="{ open }">
    <div
      class="tree-row"
      :class="{ selected: isSelected, folder: isDir, file: !isDir, editing }"
      :data-path="node.path"
      @click="onClick"
      @contextmenu="openCtxMenu"
    >
      <Icon v-if="isDir" name="chev" class="chev" :style="{ opacity: isEmpty ? 0.25 : 1 }" />
      <span v-else style="width: 12px"></span>
      <Icon
        :name="isDir ? 'folder' : isMind ? 'mindmap' : 'file'"
        size="sm"
        :style="{ color: isDir ? 'var(--text-3)' : isMind ? 'var(--brand)' : 'var(--brand)' }"
      />
      <input
        v-if="editing"
        ref="inputEl"
        v-model="draft"
        class="name-edit"
        spellcheck="false"
        @click.stop
        @mousedown.stop
        @keydown.enter.prevent="commit"
        @keydown.esc.prevent="cancel"
        @blur="commit"
      />
      <span v-else class="name">{{ displayName }}</span>
      <Icon v-if="!isDir && node.starred" name="star" size="sm" class="star-mark" />
      <span v-if="isDir && node.children.length && !editing" class="count">{{ node.children.length }}</span>
      <button v-if="!editing" class="row-more" @click.stop="openCtxMenu($event)">
        <Icon name="dots" size="sm" />
      </button>
    </div>

    <div v-if="isDir" v-show="open" class="tree-children">
      <TreeItem
        v-for="child in node.children"
        :key="child.path"
        :node="child"
        :depth="depth + 1"
        :open-paths="openPaths"
        :selected="selected"
        :renaming="renaming"
        @toggle="(p) => emit('toggle', p)"
        @ctx="(n, x, y) => emit('ctx', n, x, y)"
        @pick="(n, ev) => emit('pick', n, ev)"
        @renamecommit="(p, v) => emit('renamecommit', p, v)"
        @renamecancel="emit('renamecancel')"
      />
    </div>
  </div>
</template>
