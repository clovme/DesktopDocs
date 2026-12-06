<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { app, toast } from "../../../lib/store";
import { apiStatus, saveSettings } from "../../../lib/api";
import { copyText } from "../../../lib/clipboard";

const apiEnabled = computed({
  get: () => !!app.settings.apiEnabled,
  set: async (v: boolean) => {
    app.settings.apiEnabled = v;
    await saveSettings(app.settings);
    toast(v ? "已开启接口：左侧多了「接口」入口" : "已关闭接口：入口与标记一起隐藏");
    await refreshApiState();
  },
});

/** 本地服务的真实状态（端口每次启动随机，所以得问后端） */
const apiState = ref<{ enabled: boolean; running: boolean; port: number; base: string } | null>(null);

async function refreshApiState() {
  try {
    apiState.value = await apiStatus();
  } catch {
    apiState.value = null;
  }
}

async function copyApiBase() {
  const base = apiState.value?.base;
  if (!base) return;
  const ok = await copyText(base);
  toast(ok ? `已复制 ${base}` : "复制失败");
}

/** 当前被标记成可被 API 调用的文档数 */
const apiCount = computed(() => {
  let n = 0;
  const walk = (node: { isDir: boolean; children: any[]; api?: boolean }) => {
    if (!node.isDir && node.api) n++;
    node.children.forEach(walk);
  };
  if (app.tree) walk(app.tree);
  return n;
});

onMounted(refreshApiState);
</script>

<template>
  <div class="hd">
    <h2>接口</h2>
    <p>给外部脚本（自己的采集流程、Python、curl）留一个入口：先把接口打开，再把要开放的文档标记出来。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>开放接口</b>
        <span class="tag">{{ apiEnabled ? "已开启" : "已关闭" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>开启 API</b>
            <span>开启后左侧栏多出第五个入口「接口」，右键文档也能把它标记成「可被 API 调用」；关掉后入口和标记入口一起隐藏，屏幕上不留痕迹。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: apiEnabled }" @click="apiEnabled = !apiEnabled"></button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>已开放文档</b>
            <span>标记成可被 API 调用的文档数量。关掉接口不会清掉标记，重新打开还在。</span>
          </div>
          <div class="ctl"><span class="chip">{{ apiCount }} 篇</span></div>
        </div>
      </div>
    </div>
    <div class="set-card">
      <div class="t">
        <b>服务状态</b>
        <span class="tag">{{ apiState?.running ? "运行中" : "未启动" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>本地 HTTP 服务</b>
            <span v-if="apiState?.running">
              只监听本机 127.0.0.1:{{ apiState.port }}，不对外网开放，也不接受浏览器页面发起的请求。端口每次启动随机，地址写在配置文件 api.json 里，脚本读它就行。
            </span>
            <span v-else>接口关着，服务不放行。打开上面的开关，这里会显示真实端口和可复制的基础地址。</span>
          </div>
          <div class="ctl">
            <span class="chip" v-if="apiState?.running">{{ apiState.base }}</span>
            <button class="btn" v-if="apiState?.running" @click="copyApiBase">复制地址</button>
          </div>
        </div>
        <div class="set-row" v-if="apiState?.running">
          <div class="txt">
            <b>能拿走什么</b>
            <span>
              列出全部已标记文档，按 path 取整篇 markdown，或直接下载 .md；文档里用到的图片也能按地址取回。拿到的是一份明文副本，怎么改都是你的事，不会回流到这里。
            </span>
          </div>
          <div class="ctl"><span class="chip">只读</span></div>
        </div>
      </div>
    </div>
  </div>
</template>
