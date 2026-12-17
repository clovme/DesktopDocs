<script setup lang="ts">
import { computed, onMounted } from "vue";
import Icon from "../../../components/Icon.vue";
import { app, toast } from "../../../lib/store";
import { pickImage, saveSettings } from "../../../lib/api";
import { fontLibrary, fontsOfKind } from "../../../lib/fonts";
import { look } from "../useLook";
import { ensureFonts, fontsDir, openFontsDir } from "../useFonts";

const theme = computed({
  get: () => app.settings.theme,
  set: async (v: "light" | "dark") => {
    app.settings.theme = v;
    document.documentElement.dataset.theme = v;
    await saveSettings(app.settings);
  },
});

const blockTheme = look("blockTheme");
const uiFont = look("uiFont");
const uiSize = look("uiSize");
const accent = look("accent");
const bgImage = look("bgImage");
const bgOpacity = look("bgOpacity");
const bgBlur = look("bgBlur");
const bgDim = look("bgDim");
const bgFit = look("bgFit");

const bgName = computed(() => (bgImage.value ? bgImage.value.replace(/^.*[\\/]/, "") : ""));

const ACCENTS = [
  { id: "violet", name: "雾紫", color: "#5f53d6" },
  { id: "blue", name: "静谧蓝", color: "#2f6fed" },
  { id: "teal", name: "青瓷", color: "#0f9384" },
  { id: "amber", name: "琥珀", color: "#b4701b" },
  { id: "rose", name: "绛红", color: "#cf3f68" },
] as const;

const sansFonts = computed(() => fontsOfKind("sans", "display"));

const take = (list: { id: string; name: string; desc?: string }[], id: string) =>
  list.find((f) => f.id === id)?.name ?? "缺失";

const uiFontName = computed(() =>
  uiFont.value === "system" ? "系统默认" : take(sansFonts.value, uiFont.value),
);

async function pickBg() {
  const p = await pickImage("选择背景图片");
  if (!p) return;
  bgImage.value = p;
  toast("背景已应用");
}

function clearBg() {
  bgImage.value = "";
  toast("已恢复纯色背景");
}

onMounted(ensureFonts);
</script>

<template>
  <div class="hd">
    <h2>外观</h2>
    <p>配色、界面字体与字号。界面默认用本机的微软雅黑 UI，也可换成随包分发的思源黑体、鸿蒙黑体等。改动即时生效，也会立刻写进设置。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t"><b>主题</b><span class="tag">{{ theme === "dark" ? "炭黑" : "纸白" }}</span></div>
      <div class="bd">
        <div class="theme-row">
          <button class="theme-tile" :class="{ on: theme === 'light' }" @click="theme = 'light'">
            <span class="sw light"><i></i></span>
            <b>纸白</b>
            <em>默认，接近纸张底色</em>
          </button>
          <button class="theme-tile" :class="{ on: theme === 'dark' }" @click="theme = 'dark'">
            <span class="sw dark"><i></i></span>
            <b>炭黑</b>
            <em>夜间使用，正文不刺眼</em>
          </button>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>内容块主题</b><span class="tag">{{ blockTheme === "dark" ? "深色" : "浅色" }}</span></div>
      <div class="bd">
        <div class="theme-row">
          <button class="theme-tile" :class="{ on: blockTheme === 'light' }" @click="blockTheme = 'light'">
            <span class="sw light"><i></i></span>
            <b>浅色</b>
            <em>代码、公式、图表卡片用浅底</em>
          </button>
          <button class="theme-tile" :class="{ on: blockTheme === 'dark' }" @click="blockTheme = 'dark'">
            <span class="sw dark"><i></i></span>
            <b>深色</b>
            <em>默认，代码和图表卡片用深底</em>
          </button>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          只影响正文里的代码块、公式卡和图表卡，不改变界面与正文的纸白 / 炭黑主题。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>界面字体</b><span class="tag">{{ uiFontName }}</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>字体</b><span>侧栏、菜单、设置面板等界面文字的字体。</span></div>
          <div class="ctl">
            <select class="select" v-model="uiFont">
              <option value="system">系统默认</option>
              <option v-for="f in sansFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>界面字号</b><span>13 px 为默认；更大的字号会按比例放大整个界面。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="uiSize">
              <option :value="12">12 px · 紧凑</option>
              <option :value="13">13 px · 默认</option>
              <option :value="14">14 px · 舒适</option>
              <option :value="15">15 px · 大</option>
            </select>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>强调色</b><span class="tag">按钮、链接、选中态</span></div>
      <div class="bd">
        <div class="accent-row">
          <button
            v-for="a in ACCENTS"
            :key="a.id"
            class="swatch"
            :class="{ on: accent === a.id }"
            :style="{ '--c': a.color }"
            @click="accent = a.id"
          >
            <span class="dot"></span>
            <b>{{ a.name }}</b>
            <Icon v-if="accent === a.id" name="check" size="sm" />
          </button>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          强调色只换品牌色（按钮、链接、勾选、光标），纸张底色与文字色跟随主题，不影响正文阅读对比度。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>自定义背景</b><span class="tag">{{ bgImage ? bgName : "未设置" }}</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>背景图片</b><span>选一张本地图片铺在窗口最底层；开启后标题栏、导航树、正文会变成半透明。</span>
          </div>
          <div class="ctl">
            <button class="btn" @click="pickBg"><Icon name="img" size="sm" />选择图片</button>
            <button v-if="bgImage" class="btn" @click="clearBg">清除</button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>不透明度</b><span>图片整体的浓淡，越低越像底色。当前 {{ bgOpacity }}%。</span></div>
          <div class="ctl">
            <input class="range" type="range" min="0" max="100" step="1" v-model.number="bgOpacity" :disabled="!bgImage" />
            <span class="range-val">{{ bgOpacity }}%</span>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>模糊</b><span>背景虚化程度，模糊一点正文更好读。当前 {{ bgBlur }} px。</span></div>
          <div class="ctl">
            <input class="range" type="range" min="0" max="40" step="1" v-model.number="bgBlur" :disabled="!bgImage" />
            <span class="range-val">{{ bgBlur }} px</span>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>蒙层</b><span>再盖一层主题底色，越大图片越淡。当前 {{ bgDim }}%。</span></div>
          <div class="ctl">
            <input class="range" type="range" min="0" max="100" step="1" v-model.number="bgDim" :disabled="!bgImage" />
            <span class="range-val">{{ bgDim }}%</span>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>填充方式</b><span>窗口比例和图片不一致时，图片怎么摆。</span></div>
          <div class="ctl">
            <select class="select" v-model="bgFit" :disabled="!bgImage">
              <option value="cover">铺满（裁切）</option>
              <option value="contain">完整显示（留边）</option>
              <option value="tile">平铺</option>
            </select>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          只记路径不搬文件，也不会写进数据库；原图被删或挪走后背景会自动失效。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>字体库</b><span class="tag">{{ fontLibrary.length }} 个字体族</span></div>
      <div class="bd">
        <div class="path-box">
          <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ fontsDir || "程序目录/fonts" }}</span></div>
          <button class="btn" @click="openFontsDir"><Icon name="export" size="sm" />打开目录</button>
        </div>
        <div class="font-list">
          <div v-for="f in fontLibrary" :key="f.id" class="font-line">
            <span class="nm" :style="{ fontFamily: `'dd-${f.id}', var(--${f.kind === 'mono' ? 'mono' : f.kind === 'sans' ? 'sans' : 'serif'})` }">
              {{ f.name }}
            </span>
            <span class="ds">{{ f.desc }}</span>
            <span class="chip">{{ f.files.length }} 款字重</span>
          </div>
          <div v-if="!fontLibrary.length" class="set-note warn-note">
            <Icon name="info" size="sm" />
            没读到字体库：开发版请确认 src-tauri/resources/fonts 存在，安装版请确认程序目录下有 fonts 文件夹。
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          字体随安装包一起分发，安装在程序目录的 fonts 里：思源黑体、思源宋体、霞鹜文楷、JetBrains Mono（OFL 开源）；鸿蒙黑体（华为免费商用协议，原样分发）；Ubuntu 与 Ubuntu Mono（OFL）。微软雅黑（Microsoft YaHei UI）不随包分发，直接用这台电脑已装的。
        </div>
      </div>
    </div>
  </div>
</template>
