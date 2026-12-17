<script setup lang="ts">
import { ref } from "vue";
import { MilkdownProvider } from "@milkdown/vue";
import MilkdownInner from "./MilkdownInner.vue";
import { app } from "../lib/store";

const { markdown, docPath, seed } = defineProps<{
  markdown: string;
  docPath: string;
  /** 换个值就重建编辑器（重新从 markdown 解析）：外部文件「重读」用它 */
  seed?: number;
}>();
const emit = defineEmits<{
  (e: "change", md: string): void;
  (e: "ready", editor: unknown): void;
}>();

const inner = ref<InstanceType<typeof MilkdownInner> | null>(null);

/** 扩展是可选的：开关一变就得换一个编辑器实例（重新解析正文） */
function instanceKey() {
  const on = [
    app.settings.mathEnabled ? "m" : "",
    app.settings.mermaidEnabled ? "d" : "",
    app.settings.chartEnabled ? "c" : "",
  ].join("");
  // 编辑器内部插件改动后 bump 一下版本号：热更新时强制重建实例，
  // 否则已经打开的文档还在跑旧插件（旧插件列表不会热替换）
  return `${docPath}|${on}|${seed ?? 0}|e12`;
}

function ready() {
  emit("ready", (inner.value as any)?.getEditor?.());
}
</script>

<template>
  <MilkdownProvider>
    <MilkdownInner
      ref="inner"
      :key="instanceKey()"
      :markdown="markdown"
      :doc-path="docPath"
      :math="app.settings.mathEnabled"
      :mermaid="app.settings.mermaidEnabled"
      :chart="app.settings.chartEnabled"
      @change="(md) => emit('change', md)"
      @ready="ready"
    />
  </MilkdownProvider>
</template>
