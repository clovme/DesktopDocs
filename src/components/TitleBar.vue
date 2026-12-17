<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import Icon from "./Icon.vue";
import { isTauri } from "../lib/api";
import { APP_NAME } from "../lib/brand";
import { app, activeTab, lockNow, openLocalMarkdown, revealVault, toggleTheme } from "../lib/store";

const emit = defineEmits<{ (e: "search"): void; (e: "open-settings"): void; (e: "help"): void }>();

const locked = computed(() => app.view === "lock");
const firstRun = computed(() => app.view === "welcome");
const backVisible = computed(() => app.view === "attachments" || app.view === "settings");
const dirty = computed(() => !!activeTab.value?.dirty);
const maxed = ref(false);
let stopResize: (() => void) | null = null;

onMounted(async () => {
  if (!isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  maxed.value = await w.isMaximized().catch(() => false);
  stopResize = await w.onResized(async () => {
    maxed.value = await w.isMaximized().catch(() => false);
  });
});

onUnmounted(() => {
  stopResize?.();
  stopResize = null;
});

async function winCtl(action: "min" | "max" | "close") {
  if (!isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const w = getCurrentWindow();
  if (action === "min") await w.minimize();
  else if (action === "max") {
    await w.toggleMaximize();
    maxed.value = await w.isMaximized().catch(() => false);
  } else await w.close();
}
</script>

<template>
  <div class="titlebar" :class="{ solo: locked || firstRun || backVisible }" data-tauri-drag-region>
    <div class="tb-brand">
      <div class="tb-logo">
        <svg viewBox="0 0 32 32" aria-hidden="true">
          <path
            d="M9.5 21.5V11L16 16.6 22.5 11v10.5"
            fill="none"
            stroke="#fff"
            stroke-width="2.4"
            stroke-linecap="round"
          />
          <path
            d="M9.5 25h13"
            fill="none"
            stroke="#fff"
            stroke-opacity=".45"
            stroke-width="1.6"
            stroke-linecap="round"
          />
        </svg>
      </div>
      <span class="tb-name">{{ APP_NAME }}</span>
    </div>

    <button v-if="backVisible" class="tb-back" @click="app.view = 'workspace'">
      <Icon name="arrowRight" size="sm" />
      <span>返回文档</span>
    </button>

    <button v-if="!locked && !firstRun" class="tb-vault tb-vault-only" @click="openLocalMarkdown()" title="打开桌面上的 Markdown · 新窗口编辑" aria-label="打开桌面上的 Markdown">
      <Icon name="fileAdd" size="sm" />
    </button>

    <button
      v-if="!locked && !firstRun"
      class="tb-vault tb-vault-only"
      title="在资源管理器中打开文档库"
      aria-label="在资源管理器中打开文档库"
      @click="revealVault"
    >
      <Icon name="folder" size="sm" />
    </button>

    <button v-if="!locked && !firstRun && !backVisible" class="tb-search" @click="emit('search')">
      <Icon name="search" size="sm" />
      <span class="ph">搜索标题、标签或正文…</span>
      <span class="kbd">Ctrl</span><span class="kbd">K</span>
    </button>

    <div class="tb-right">
      <div v-if="app.view === 'workspace'" class="save-dot" :class="{ dirty }">
        <i></i>{{ dirty ? "未保存" : app.saving ? "保存中…" : "已保存" }}
      </div>
      <div v-if="app.view === 'workspace' && !activeTab" class="save-dot">
        <i style="background: var(--line-2); box-shadow: none"></i>未打开文档
      </div>
      <button class="icon-btn" :title="app.settings.theme === 'dark' ? '切换浅色' : '切换深色'" @click="toggleTheme">
        <Icon :name="app.settings.theme === 'dark' ? 'sun' : 'moon'" />
      </button>
      <button
        v-if="!locked && !firstRun && app.hasKey"
        class="icon-btn"
        title="锁定文档库 (Ctrl+L)"
        @click="lockNow"
      >
        <Icon name="lock" />
      </button>
      <!-- 锁着的时候不给齿轮：设置里的库路径 / 附件 / 索引都该在锁后面 -->
      <button
        v-if="!firstRun && !locked && app.settings.helpButton !== false"
        class="icon-btn"
        title="帮助 (F1)"
        @click="emit('help')"
      >
        <Icon name="help" />
      </button>
      <button v-if="!firstRun && !locked" class="icon-btn" title="设置" @click="emit('open-settings')">
        <Icon name="settings" />
      </button>
      <div class="tb-sep"></div>
      <div class="win-ctl">
        <button title="最小化" @click="winCtl('min')"><Icon name="min" /></button>
        <button :title="maxed ? '还原' : '最大化'" @click="winCtl('max')"><Icon :name="maxed ? 'restore' : 'max'" /></button>
        <button class="close" title="关闭" @click="winCtl('close')"><Icon name="close" /></button>
      </div>
    </div>
  </div>
</template>
