<script setup lang="ts">
import { ref } from "vue";
import { MilkdownProvider } from "@milkdown/vue";
import MilkdownInner from "./MilkdownInner.vue";
import { app } from "../lib/store";

const { markdown, docPath } = defineProps<{ markdown: string; docPath: string }>();
const emit = defineEmits<{
  (e: "change", md: string): void;
  (e: "ready", editor: unknown): void;
}>();

const inner = ref<InstanceType<typeof MilkdownInner> | null>(null);

/** 公式扩展是可选插件：开关一变就得换一个编辑器实例（重新解析正文） */
const instanceKey = () => `${docPath}${app.settings.mathEnabled ? "|math" : ""}`;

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
      @change="(md) => emit('change', md)"
      @ready="ready"
    />
  </MilkdownProvider>
</template>
