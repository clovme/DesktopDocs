<script setup lang="ts">
import { computed } from "vue";
import iconMap from "./icon-map";

const props = withDefaults(defineProps<{ name: string; size?: "sm" | "lg" | "" }>(), {
  size: "",
});

const cls = computed(() => ["ic", props.size].filter(Boolean).join(" "));
const body = computed(() => iconMap[props.name] ?? iconMap.file);
</script>

<template>
  <svg :class="cls" viewBox="0 0 24 24" aria-hidden="true" v-html="body" />
</template>
