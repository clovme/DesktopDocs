<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { copyText } from "../lib/clipboard";

const props = withDefaults(
  defineProps<{
    open: boolean;
    secret: string;
    title?: string;
    note?: string;
  }>(),
  {
    title: "恢复密钥",
    note: "",
  },
);

const emit = defineEmits<{ (e: "close"): void }>();

const shown = ref(false);
const copied = ref(false);
const copyFailed = ref(false);

watch(
  () => props.open,
  (v) => {
    if (v) {
      shown.value = false;
      copied.value = false;
      copyFailed.value = false;
    }
  },
);

const masked = computed(() => props.secret.replace(/[A-Z0-9]/g, "•"));

async function doCopy() {
  const ok = await copyText(props.secret);
  copied.value = ok;
  copyFailed.value = !ok;
}
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="dd-modal">
      <div class="dd-modal-card fade-up rk-card">
        <h3>{{ title }}</h3>
        <p class="rk-warn">
          只显示这一次。请抄写或存进密码管理器，<b>不要</b>放进文档库、备份目录，也不要写在这个应用的笔记里。
        </p>

        <div class="rk-key" :class="{ masked: !shown }">{{ shown ? secret : masked }}</div>

        <div class="rk-acts">
          <button class="btn" @click="shown = !shown">{{ shown ? "隐藏" : "显示" }}</button>
          <button class="btn" :disabled="!shown" @click="doCopy">
            {{ copied ? "已复制" : copyFailed ? "复制失败" : "复制" }}
          </button>
          <button class="btn primary" :disabled="!shown" @click="emit('close')">我已保存</button>
        </div>

        <p class="rk-tip">
          {{ note || "忘记数据库密码时，用这把密钥重置；用过一次后会换一把新密钥，届时需要再保存一次。" }}
        </p>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.rk-card {
  width: min(560px, calc(100vw - 48px));
}

.rk-warn {
  margin: 0 0 14px;
  font-size: 12.5px;
  line-height: 1.7;
  color: var(--text-2);
}

.rk-warn b {
  color: #e5484d;
}

.rk-key {
  padding: 18px 16px;
  font: 600 16px/1.5 var(--mono);
  color: var(--text);
  text-align: center;
  letter-spacing: 0.06em;
  word-break: break-all;
  user-select: all;
  background: var(--panel);
  border: 1px dashed var(--line);
  border-radius: 10px;
}

.rk-key.masked {
  letter-spacing: 0.14em;
  color: var(--text-3);
}

.rk-acts {
  display: flex;
  gap: 8px;
  justify-content: flex-end;
  margin-top: 14px;
}

.rk-tip {
  margin: 14px 0 0;
  font-size: 11.5px;
  line-height: 1.7;
  color: var(--text-3);
}
</style>
