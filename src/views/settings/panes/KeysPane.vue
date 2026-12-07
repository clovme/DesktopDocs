<script setup lang="ts">
import { computed } from "vue";
import { app } from "../../../lib/store";

const SHORTCUTS = [
  { keys: ["Ctrl", "K"], name: "命令面板", desc: "搜文档、标签，也能当快速跳转用" },
  { keys: ["Ctrl", "F"], name: "文内查找", desc: "在当前文档里找字，Enter 下一个，Shift+Enter 上一个" },
  { keys: ["Ctrl", "H"], name: "查找替换", desc: "带替换行打开；替换 / 全部替换都走这一份命中" },
  { keys: ["Ctrl", "1…6"], name: "设为标题", desc: "Ctrl+1 到 Ctrl+6 把当前段落设成一到六级标题，同一级再按一次回到正文" },
  { keys: ["Ctrl", "N"], name: "新建文档", desc: "在当前目录树里新建一篇空文档" },
  { keys: ["Ctrl", "S"], name: "保存", desc: "立刻写回数据库，不等自动保存" },
  { keys: ["Ctrl", "Shift", "C"], name: "复制全文", desc: "把当前 Markdown 正文复制到剪贴板" },
  { keys: ["Ctrl", "Shift", "O"], name: "导入 Markdown", desc: "从磁盘挑文件收进库" },
  { keys: ["Ctrl", "Shift", "A"], name: "附件库", desc: "打开附件列表" },
  { keys: ["Ctrl", ","], name: "设置", desc: "打开这个设置页" },
  { keys: ["Ctrl", "L"], name: "立即锁定", desc: "回到解锁界面（要先设访问密码）" },
  { keys: ["Esc"], name: "返回", desc: "退出设置页 / 附件库" },
];

const hkChips = computed(() => {
  const v = app.settings.hotkeyToggle;
  return v ? v.split("+") : ["未设置"];
});

const hkShotChips = computed(() => {
  const v = app.settings.hotkeyShot ?? "";
  return v ? v.split("+") : ["未设置"];
});
</script>

<template>
  <div class="hd">
    <h2>快捷键</h2>
    <p>全局快捷键，焦点在正文里时同样生效（Ctrl+S 之类除外系统保留的键位）。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t"><b>键盘</b></div>
      <div class="bd">
        <div v-for="k in SHORTCUTS" :key="k.name" class="set-row key-row">
          <div class="txt"><b>{{ k.name }}</b><span>{{ k.desc }}</span></div>
          <div class="ctl">
            <span v-for="c in k.keys" :key="c" class="kbd">{{ c }}</span>
          </div>
        </div>
        <div class="set-row key-row">
          <div class="txt"><b>显示 / 隐藏窗口</b><span>全局生效，窗口收在托盘里也能唤出来；键位在「通用」里改</span></div>
          <div class="ctl">
            <span v-for="c in hkChips" :key="c" class="kbd">{{ c }}</span>
          </div>
        </div>
        <div class="set-row key-row">
          <div class="txt"><b>截图</b><span>全局生效，直接进框选；键位在「通用」里改</span></div>
          <div class="ctl">
            <span v-for="c in hkShotChips" :key="c" class="kbd">{{ c }}</span>
          </div>
        </div>
        <div class="set-row key-row">
          <div class="txt"><b>截图标注</b><span>覆盖层里可用（框选后）：Esc 取消、Enter 完成</span></div>
          <div class="ctl">
            <span class="kbd">Ctrl</span><span class="kbd">Z</span>
            <span class="kbd">Ctrl</span><span class="kbd">C</span>
            <span class="kbd">Ctrl</span><span class="kbd">S</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
