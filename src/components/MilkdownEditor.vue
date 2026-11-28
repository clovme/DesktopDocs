<script setup lang="ts">
import { ref } from "vue";
import { MilkdownProvider } from "@milkdown/vue";
import MilkdownInner from "./MilkdownInner.vue";

const { markdown, docPath } = defineProps<{ markdown: string; docPath: string }>();
const emit = defineEmits<{
  (e: "change", md: string): void;
  (e: "ready", editor: unknown): void;
}>();

const inner = ref<InstanceType<typeof MilkdownInner> | null>(null);

function ready() {
  emit("ready", (inner.value as any)?.getEditor?.());
}
</script>

<template>
  <MilkdownProvider>
    <MilkdownInner
      ref="inner"
      :key="docPath"
      :markdown="markdown"
      :doc-path="docPath"
      @change="(md) => emit('change', md)"
      @ready="ready"
    />
  </MilkdownProvider>
</template>
