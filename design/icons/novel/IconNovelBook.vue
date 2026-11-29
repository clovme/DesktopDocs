<script setup lang="ts">
interface IProps {
  strokeWidth?: number;
}

const props = withDefaults(defineProps<IProps>(), {
  strokeWidth: 0.8,
});
</script>
<template>
  <icon-base class="icon-novel-book">
    <svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
      <!-- 书体：外框与内页镂空（evenodd），左侧宽边为书脊 -->
      <path
        fill="currentColor"
        fill-rule="evenodd"
        stroke="currentColor"
        :stroke-width="props.strokeWidth"
        stroke-linejoin="round"
        d="M10 5h12a2 2 0 0 1 2 2v18a2 2 0 0 1-2 2H10a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2zM12 8v16h10V8z"
      />
      <!-- 书签：挂在顶边上，垂入内页区 -->
      <path fill="currentColor" stroke="currentColor" :stroke-width="props.strokeWidth" stroke-linejoin="round" d="M14 5v5.6l1.8-1.5 1.8 1.5V5z" />
    </svg>
  </icon-base>
</template>
