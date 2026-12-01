<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import { app, answerConfirm, answerTypedConfirm } from "../lib/store";

const okBtn = ref<HTMLButtonElement | null>(null);
const txtEl = ref<HTMLInputElement | null>(null);
const typed = ref("");

const matched = () => typed.value.trim().toLowerCase() === (app.dialog?.expect ?? "").toLowerCase();

watch(
  () => app.dialog,
  async (d) => {
    typed.value = "";
    if (!d) return;
    await nextTick();
    if (d.expect) txtEl.value?.focus();
    else okBtn.value?.focus();
  }
);

function onKey(ev: KeyboardEvent) {
  if (!app.dialog) return;
  if (ev.key === "Escape") {
    ev.stopPropagation();
    answerConfirm(false);
  } else if (ev.key === "Enter") {
    ev.stopPropagation();
    if (app.dialog.expect) {
      if (matched()) answerTypedConfirm(typed.value);
    } else answerConfirm(true);
  }
}

function confirm() {
  if (!app.dialog) return;
  if (app.dialog.expect) answerTypedConfirm(typed.value);
  else answerConfirm(true);
}
</script>

<template>
  <Teleport to="body">
    <div v-if="app.dialog" class="dd-modal" @keydown="onKey" @click.self="answerConfirm(false)">
      <div class="dd-modal-card fade-up">
        <h3>{{ app.dialog.title }}</h3>
        <p>{{ app.dialog.message }}</p>
        <div v-if="app.dialog.expect" class="dd-modal-type">
          <input
            ref="txtEl"
            v-model="typed"
            :placeholder="app.dialog.placeholder || `输入 ${app.dialog.expect} 确认`"
            autocomplete="off"
            spellcheck="false"
            @keydown.enter.prevent="confirm"
          />
          <span class="hint" :class="{ on: matched() }">{{
            matched() ? "已确认" : typed.trim() ? "输入有误" : "待输入"
          }}</span>
        </div>
        <div class="dd-modal-acts">
          <button class="btn" @click="answerConfirm(false)">取消</button>
          <button
            ref="okBtn"
            class="btn"
            :class="app.dialog.danger ? 'danger' : 'primary'"
            :disabled="!!app.dialog.expect && !matched()"
            @click="confirm"
          >
            {{ app.dialog.ok || "确定" }}
          </button>
        </div>
      </div>
    </div>
  </Teleport>
</template>
