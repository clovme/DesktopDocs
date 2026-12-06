<script setup lang="ts">
import { ref } from "vue";
import type { Component } from "vue";
import Icon from "../../components/Icon.vue";
import { SETTINGS_NAVS, type SettingsNavId } from "./types";
import AppearancePane from "./panes/AppearancePane.vue";
import EditorPane from "./panes/EditorPane.vue";
import PreviewPane from "./panes/PreviewPane.vue";
import ExtensionsPane from "./panes/ExtensionsPane.vue";
import SpeechPane from "./panes/SpeechPane.vue";
import IndexPane from "./panes/IndexPane.vue";
import GeneralPane from "./panes/GeneralPane.vue";
import StoragePane from "./panes/StoragePane.vue";
import SyncPane from "./panes/SyncPane.vue";
import ApiPane from "./panes/ApiPane.vue";
import SecurityPane from "./panes/SecurityPane.vue";
import KeysPane from "./panes/KeysPane.vue";
import AboutPane from "./panes/AboutPane.vue";

const nav = ref<SettingsNavId>("appearance");

/** 每个导航项对应一个独立分页组件，切换时按需挂载 / 卸载 */
const PANES: Record<SettingsNavId, Component> = {
  appearance: AppearancePane,
  editor: EditorPane,
  preview: PreviewPane,
  extensions: ExtensionsPane,
  speech: SpeechPane,
  index: IndexPane,
  general: GeneralPane,
  storage: StoragePane,
  sync: SyncPane,
  api: ApiPane,
  security: SecurityPane,
  keys: KeysPane,
  about: AboutPane,
};
</script>

<template>
  <div class="settings">
    <div class="set-nav">
      <div class="lbl">设置</div>
      <button v-for="n in SETTINGS_NAVS" :key="n.id" :class="{ on: nav === n.id }" @click="nav = n.id">
        <Icon :name="n.icon" size="sm" />{{ n.name }}
      </button>
    </div>

    <div class="set-main">
      <component :is="PANES[nav]" />
    </div>
  </div>
</template>
