<script setup lang="ts">
interface IProps {
  strokeWidth?: number;
}

const props = withDefaults(defineProps<IProps>(), {
  strokeWidth: 0.8,
});
</script>
<template>
  <icon-base class="icon-folder">
    <svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
      <path d="M29.622 6.759h-13.39l-3.512-3.512c-0.3-0.302-0.715-0.488-1.174-0.488-0.002 0-0.003 0-0.005 0h-9.252c-0.92 0.001-1.666 0.747-1.667 1.667v22c0.001 0.92 0.747 1.666 1.667 1.667h27.333c0.92-0.001 1.666-0.747 1.667-1.667v-18c-0.001-0.92-0.747-1.666-1.667-1.667h-0zM2.289 4.092h9.252c0 0 0.001 0 0.001 0 0.092 0 0.175 0.037 0.235 0.098l2.569 2.569h-12.057c-0.118 0-0.233 0.012-0.344 0.035l0.011-0.002v-2.367c0-0.184 0.149-0.333 0.333-0.333v0zM29.956 26.425c0 0.184-0.149 0.333-0.333 0.333h-27.333c-0.184 0-0.333-0.149-0.333-0.333v0-18c0-0.184 0.149-0.333 0.333-0.333v0h27.333c0.184 0 0.333 0.149 0.333 0.333v0z" fill="currentColor" stroke="currentColor" :stroke-width="props.strokeWidth" stroke-linejoin="round"></path>
    </svg>
  </icon-base>
</template>