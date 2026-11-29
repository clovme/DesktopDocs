<script setup lang="ts">
interface IProps {
  strokeWidth?: number;
}

const props = withDefaults(defineProps<IProps>(), {
  strokeWidth: 0.8,
});
</script>
<template>
  <icon-base class="icon-novel-group">
    <svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
      <!-- 文件夹（与 IconFolder 同一轮廓）+ 中央镂空一本书（evenodd）：容器语义 -->
      <path
        fill="currentColor"
        fill-rule="evenodd"
        stroke="currentColor"
        :stroke-width="props.strokeWidth"
        stroke-linejoin="round"
        d="M29.622 6.759h-13.39l-3.512-3.512c-0.3-0.302-0.715-0.488-1.174-0.488-0.002 0-0.003 0-0.005 0h-9.252c-0.92 0.001-1.666 0.747-1.667 1.667v22c0.001 0.92 0.747 1.666 1.667 1.667h27.333c0.92-0.001 1.666-0.747 1.667-1.667v-18c-0.001-0.92-0.747-1.666-1.667-1.667h-0zM2.289 4.092h9.252c0 0 0.001 0 0.001 0 0.092 0 0.175 0.037 0.235 0.098l2.569 2.569h-12.057c-0.118 0-0.233 0.012-0.344 0.035l0.011-0.002v-2.367c0-0.184 0.149-0.333 0.333-0.333v0zM29.956 26.425c0 0.184-0.149 0.333-0.333 0.333h-27.333c-0.184 0-0.333-0.149-0.333-0.333v0-18c0-0.184 0.149-0.333 0.333-0.333v0h27.333c0.184 0 0.333 0.149 0.333 0.333v0zM13 13.5h6a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1z"
      />
      <!-- 镂空书上的小书签 -->
      <path fill="currentColor" stroke="currentColor" :stroke-width="props.strokeWidth" stroke-linejoin="round" d="M14.6 13.5v3.4l1.15-0.95 1.15 0.95v-3.4z" />
    </svg>
  </icon-base>
</template>
