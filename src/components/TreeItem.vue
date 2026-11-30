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
  (e: "dropmove", src: string, dest: string): void;
  (e: "reorder", src: string, dest: string, before: boolean): void;
  (e: "renamecommit", path: string, value: string): void;
  (e: "renamecancel"): void;
}>();

const isDir = computed(() => props.node.isDir);
const open = computed(() => props.openPaths.includes(props.node.path));
const isSelected = computed(() => props.selected.includes(props.node.path));
const isEmpty = computed(() => isDir.value && props.node.children.length === 0);
const over = ref(false);
/** 拖到行的上沿 / 下沿时改为「插到这一项前面 / 后面」 */
const dropEdge = ref<"" | "before" | "after">("");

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
    draft.value = props.node.name.replace(/\.md$/i, "");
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

/* ---------- 点击 / 菜单 / 拖拽 ---------- */
function onClick(ev: MouseEvent) {
  emit("pick", props.node, ev);
  if (isDir.value && !ev.ctrlKey && !ev.metaKey && !ev.shiftKey) emit("toggle", props.node.path);
}

function openCtxMenu(ev: MouseEvent) {
  ev.preventDefault();
  emit("ctx", props.node, ev.clientX, ev.clientY);
}

function onDragStart(ev: DragEvent) {
  ev.dataTransfer?.setData("text/plain", props.node.path);
  if (ev.dataTransfer) ev.dataTransfer.effectAllowed = "move";
}

function clearDrop() {
  over.value = false;
  dropEdge.value = "";
}

/** 根据指针在行内的纵向位置判断：插到前面 / 后面 / 文件夹中间（拖进去） */
function edgeAt(ev: DragEvent, row: HTMLElement): "" | "before" | "after" {
  const rect = row.getBoundingClientRect();
  const y = ev.clientY - rect.top;

  // 文件夹中段还是「拖进去」；上下沿改成排序插槽，文件则整行都按上下沿排序
  // 文件夹的插槽放宽到上下各 34%，减少「想排序却误拖进文件夹」的情况
  if (isDir.value) {
    if (y < rect.height * 0.34) return "before";
    if (y > rect.height * 0.66) return "after";
    return "";
  }
  return y < rect.height / 2 ? "before" : "after";
}

function onDragOver(ev: DragEvent) {
  if (editing.value) return;
  ev.preventDefault();
  ev.stopPropagation();
  if (ev.dataTransfer) ev.dataTransfer.dropEffect = "move";

  const row = ev.currentTarget as HTMLElement;
  const edge = edgeAt(ev, row);
  dropEdge.value = edge;
  over.value = isDir.value && edge === "";
}

function onDragLeave(ev: DragEvent) {
  const row = ev.currentTarget as HTMLElement;
  const to = ev.relatedTarget as Node | null;
  // 指针只是在行的子元素之间移动时，不能把插入线清掉；真正离开整行才清
  if (to && row.contains(to)) return;
  clearDrop();
}

function onDrop(ev: DragEvent) {
  ev.preventDefault();
  ev.stopPropagation();
  const src = ev.dataTransfer?.getData("text/plain");
  const row = ev.currentTarget as HTMLElement;
  // 不依赖 dragover 留下的状态：落点就在这一行，按落点重新算一次，
  // 避免 dragleave 已经把上下沿状态清掉时排序失效
  const edge = edgeAt(ev, row);
  clearDrop();
  if (!src || src === props.node.path) return;
  if (edge === "before" || edge === "after") {
    emit("reorder", src, props.node.path, edge === "before");
    return;
  }
  if (isDir.value) emit("dropmove", src, props.node.path);
}
</script>

<template>
  <div class="tree-node" :class="{ open }">
    <div
      class="tree-row"
      :class="{ selected: isSelected, folder: isDir, file: !isDir, dragover: over, editing, 'drop-before': dropEdge === 'before', 'drop-after': dropEdge === 'after' }"
      :draggable="!editing"
      :data-path="node.path"
      @click="onClick"
      @contextmenu="openCtxMenu"
      @dragstart="onDragStart"
      @dragend="clearDrop"
      @dragover="onDragOver"
      @dragleave="onDragLeave"
      @drop="onDrop"
    >
      <Icon v-if="isDir" name="chev" class="chev" :style="{ opacity: isEmpty ? 0.25 : 1 }" />
      <span v-else style="width: 12px"></span>
      <Icon
        :name="isDir ? 'folder' : 'file'"
        size="sm"
        :style="{ color: isDir ? 'var(--text-3)' : 'var(--brand)' }"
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
      <span v-else class="name">{{ node.name.replace(/\.md$/i, "") }}</span>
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
        @dropmove="(s, d) => emit('dropmove', s, d)"
        @reorder="(s, d, before) => emit('reorder', s, d, before)"
        @renamecommit="(p, v) => emit('renamecommit', p, v)"
        @renamecancel="emit('renamecancel')"
      />
    </div>
  </div>
</template>
