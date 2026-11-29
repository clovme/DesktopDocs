<script setup lang="ts">
import { computed } from "vue";
import iconMap from "./icon-map";

const props = withDefaults(defineProps<{ name: string; size?: "sm" | "lg" | "" }>(), {
  size: "",
});

const cls = computed(() => ["ic", props.size].filter(Boolean).join(" "));
const def = computed(() => iconMap[props.name] ?? iconMap.file);
const body = computed(() => def.value.body);
const vb = computed(() => def.value.vb);
</script>

<template>
  <svg :class="cls" :viewBox="vb" aria-hidden="true" v-html="body" />
</template>
