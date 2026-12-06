<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import Icon from "../../../components/Icon.vue";
import { app, toast } from "../../../lib/store";
import { isTauri, saveSettings, ttsPreview } from "../../../lib/api";
import { READ_ALOUD_VOICES, DEFAULT_READ_ALOUD_VOICE } from "../../../lib/readaloud";

const ttsOn = computed({
  get: () => !!app.settings.ttsEnabled,
  set: async (v: boolean) => {
    app.settings.ttsEnabled = v;
    if (!v) stopTtsTest();
    await saveSettings(app.settings);
  },
});

const ttsVoice = computed({
  get: () => app.settings.ttsVoice || DEFAULT_READ_ALOUD_VOICE,
  set: async (v: string) => {
    app.settings.ttsVoice = v;
    await saveSettings(app.settings);
  },
});

const ttsRate = computed({
  get: () => Number(app.settings.ttsRate ?? 0),
  set: (v: number) => {
    app.settings.ttsRate = Number(v);
    if (ttsSaveTimer) clearTimeout(ttsSaveTimer);
    ttsSaveTimer = setTimeout(() => {
      ttsSaveTimer = null;
      saveSettings(app.settings).catch(() => {});
    }, 300);
  },
});
let ttsSaveTimer: ReturnType<typeof setTimeout> | null = null;

/** 预加载段数：边读当前段，提前合成后面几段 */
const TTS_PREFETCH_MAX = 8;
const ttsPrefetch = computed({
  get: () => Math.min(TTS_PREFETCH_MAX, Math.max(1, Number(app.settings.ttsPrefetch ?? 3))),
  set: (v: number) => {
    app.settings.ttsPrefetch = Math.min(TTS_PREFETCH_MAX, Math.max(1, Math.round(Number(v))));
    if (ttsSaveTimer) clearTimeout(ttsSaveTimer);
    ttsSaveTimer = setTimeout(() => {
      ttsSaveTimer = null;
      saveSettings(app.settings).catch(() => {});
    }, 300);
  },
});

const ttsTesting = ref(false);
let testAudio: HTMLAudioElement | null = null;
function stopTtsTest() {
  if (testAudio) {
    testAudio.pause();
    testAudio = null;
  }
  ttsTesting.value = false;
}

async function testTtsVoice() {
  if (ttsTesting.value) {
    stopTtsTest();
    return;
  }
  if (!isTauri) return toast("浏览器预览里听不到语音");
  stopTtsTest();
  ttsTesting.value = true;
  try {
    const preview = await ttsPreview(
      "你好，我是" + (READ_ALOUD_VOICES.find((v) => v.id === ttsVoice.value)?.name ?? "朗读音色") + "，这是试听。",
      ttsVoice.value,
      ttsRate.value,
    );
    const audio = new Audio(`data:audio/mpeg;base64,${preview.audio}`);
    audio.defaultPlaybackRate = preview.playbackRate;
    audio.playbackRate = preview.playbackRate;
    testAudio = audio;
    audio.onended = () => {
      if (testAudio === audio) stopTtsTest();
    };
    audio.onerror = () => {
      stopTtsTest();
      toast("试听失败：音频播放不了");
    };
    await audio.play();
    audio.playbackRate = preview.playbackRate;
  } catch (e: any) {
    ttsTesting.value = false;
    toast(`试听失败：${e?.message ?? e}`);
  }
}

onBeforeUnmount(stopTtsTest);
</script>

<template>
  <div class="hd">
    <h2>语音</h2>
    <p>给文档加一个「朗读」按钮。默认关闭；打开后只对当前打开的文档生效，不改正文、不写库。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>朗读当前文档</b>
        <span class="tag">{{ ttsOn ? "已开启" : "默认关闭" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>启用语音朗读</b>
            <span>在编辑区顶部显示「朗读」按钮。走微软 Edge 的在线自然音色，不需要 Azure 账号；长文按段合成，第一段出来就开始播，不用整篇等完，之后同一段会直接用临时缓存。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: ttsOn }" @click="ttsOn = !ttsOn"></button>
          </div>
        </div>

        <template v-if="ttsOn">
          <div class="set-row">
            <div class="txt">
              <b>音色</b>
              <span>普通话、粤语、台湾国语、东北话、陕西话和英文都在同一份列表里。</span>
            </div>
            <div class="ctl">
              <select class="select" v-model="ttsVoice">
                <option v-for="v in READ_ALOUD_VOICES" :key="v.id" :value="v.id">
                  {{ v.name }} · {{ v.lang }} · {{ v.gender }}
                </option>
              </select>
            </div>
          </div>

          <div class="set-row">
            <div class="txt">
              <b>语速</b>
              <span>负值慢一点，正值快一点，最高 6 倍速；超过 2 倍速的部分由播放器继续加速，不改系统音量。当前 {{ (1 + ttsRate / 100).toFixed(1) }}x。</span>
            </div>
            <div class="ctl">
              <input class="range" type="range" min="-50" max="500" step="10" v-model.number="ttsRate" />
              <span class="range-val">{{ (1 + ttsRate / 100).toFixed(1) }}x</span>
            </div>
          </div>

          <div class="set-row">
            <div class="txt">
              <b>预加载</b>
              <span>读到第 N 段时，后台已经在合成后面这几段，接续播放不会卡；段数越多越顺，但同时连线的语音请求也越多，更容易被限流。</span>
            </div>
            <div class="ctl">
              <select class="select" v-model.number="ttsPrefetch">
                <option v-for="n in TTS_PREFETCH_MAX" :key="n" :value="n">{{ n }} 段</option>
              </select>
            </div>
          </div>

          <div class="set-row">
            <div class="txt">
              <b>试听</b>
              <span>用上面这句固定短句听一下音色和语速；试听不落缓存，也不占文档的朗读额度。</span>
            </div>
            <div class="ctl">
              <button class="btn" @click="testTtsVoice">
                <Icon :name="ttsTesting ? 'pause' : 'volume'" size="sm" />{{ ttsTesting ? "停止" : "试听" }}
              </button>
            </div>
          </div>
        </template>

        <div class="set-note">
          <Icon name="info" size="sm" />
          这是个人自用通道，不是微软公开授权的正式 API：不承诺长期可用，也不要用在商用产品里。音频只落在系统临时目录
          <code>DesktopDocs\tts</code>，不会进文档库，也不会被 Git 备份；退出系统后可自行清理。关闭总开关后，「朗读」按钮和设置项都会消失。
        </div>
      </div>
    </div>
  </div>
</template>
