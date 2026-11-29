<script setup lang="ts"></script>
<template>
  <i class="v-icon-container">
    <slot name="default" />
  </i>
</template>

<style scoped lang="scss">
.v-icon-container {
  --color: inherit;
  height: 1em;
  width: 1em;
  line-height: 1em;
  display: inline-flex;
  justify-content: center;
  align-items: center;
  position: relative;
  overflow: hidden;
  font-size: 1em;
  transform: translateZ(0);
  backface-visibility: hidden;

  fill: currentColor;

  // 避免 i 标签默认的斜体影响
  font-style: normal;

  svg {
    height: 1em;
    width: 1em;
    // 让内部 svg 继承父级颜色，不需要再写 color
    display: block; // 消除内联元素空隙
  }
}
</style>
