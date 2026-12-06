<script setup lang="ts">
import { computed, onMounted } from "vue";
import Icon from "../../../components/Icon.vue";
import { fontsOfKind } from "../../../lib/fonts";
import { look } from "../useLook";
import { ensureFonts } from "../useFonts";

const editorFont = look("editorFont");
const editorSize = look("editorSize");
const editorLineHeight = look("editorLineHeight");
const editorWidth = look("editorWidth");
const editorParaGap = look("editorParaGap");
const editorIndent = look("editorIndent");
const editorMono = look("editorMono");
const autosaveSeconds = look("autosaveSeconds");
const spellcheck = look("spellcheck");

const textFonts = computed(() => fontsOfKind("serif", "kai", "sans"));
const monoFonts = computed(() => fontsOfKind("mono"));

const take = (list: { id: string; name: string; desc?: string }[], id: string) =>
  list.find((f) => f.id === id)?.name ?? "缺失";

const editorFontName = computed(() =>
  editorFont.value === "system" ? "系统宋体" : take(textFonts.value, editorFont.value),
);
const editorMonoName = computed(() =>
  editorMono.value === "system" ? "系统等宽" : take(monoFonts.value, editorMono.value),
);

const lineHeightLabel = computed(() => editorLineHeight.value.toFixed(2).replace(/0$/, ""));
const widthLabel = computed(() => (editorWidth.value ? `${editorWidth.value} px` : "铺满窗口"));

onMounted(ensureFonts);
</script>

<template>
  <div class="hd">
    <h2>编辑器</h2>
    <p>正文的字体、字号、行距、栏宽与缩进，只影响阅读与写作正文，不改界面。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>正文排版</b>
        <span class="tag">{{ editorFontName }} · {{ editorSize }} px · {{ lineHeightLabel }} 行高</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>正文字体</b><span>默认思源宋体，长篇阅读更稳；霞鹜文楷更接近手写。</span></div>
          <div class="ctl">
            <select class="select" v-model="editorFont">
              <option value="system">系统宋体</option>
              <option v-for="f in textFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>正文字号</b><span>标题与行距会随字号一起缩放。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="editorSize">
              <option :value="14">14 px</option>
              <option :value="15">15 px</option>
              <option :value="16">16 px · 默认</option>
              <option :value="17">17 px</option>
              <option :value="18">18 px</option>
              <option :value="20">20 px</option>
              <option :value="22">22 px</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>行高</b><span>中文正文 1.8 左右比较舒服，行距越小单屏信息越多。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="editorLineHeight">
              <option :value="1.6">1.60 · 紧凑</option>
              <option :value="1.7">1.70</option>
              <option :value="1.85">1.85 · 默认</option>
              <option :value="2">2.00</option>
              <option :value="2.2">2.20 · 宽松</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>段间距</b><span>段落之间的空白，与行高叠加生效。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="editorParaGap">
              <option :value="8">8 px · 紧凑</option>
              <option :value="12">12 px</option>
              <option :value="14">14 px · 默认</option>
              <option :value="18">18 px</option>
              <option :value="22">22 px · 宽松</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>正文栏宽</b><span>当前 {{ widthLabel }}；窄栏更利阅读，铺满可用整块窗口。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="editorWidth">
              <option :value="640">640 px · 窄</option>
              <option :value="700">700 px</option>
              <option :value="760">760 px</option>
              <option :value="860">860 px · 默认</option>
              <option :value="960">960 px · 宽</option>
              <option :value="0">铺满窗口</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>段首缩进</b><span>每个正文段落首行缩进两个字符，图片段与引用不动。</span></div>
          <div class="ctl">
            <button class="switch" :class="{ on: editorIndent }" @click="editorIndent = !editorIndent"></button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>代码字体</b><span>代码块与行内代码使用的等宽字体。</span></div>
          <div class="ctl">
            <select class="select" v-model="editorMono">
              <option value="system">系统等宽</option>
              <option v-for="f in monoFonts" :key="f.id" :value="f.id">{{ f.name }}</option>
            </select>
          </div>
        </div>

        <div class="look-sample" :data-indent="editorIndent ? 'on' : 'off'">
          <div class="lp-label">预览 · {{ editorFontName }} {{ editorSize }}px / {{ editorMonoName }}</div>
          <div class="lp-body">
            <p class="lp-h1">一级标题的样式</p>
            <p>正文段落会按上面的字体、字号、行高与段间距排版。中文默认两字一缩进时，正文的第一行会退后两个字符。The quick brown fox jumps over 13 lazy dogs.</p>
            <p>第二段用来确认段间距是否合适，<strong>加粗</strong>与<em>斜体</em>都还是会跟着字号缩放。</p>
            <blockquote><p>引用段落的字号略小，颜色更淡。</p></blockquote>
            <code>const width = paper.maxWidth;</code>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>编辑行为</b></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>自动保存</b><span>停止输入后多久写回数据库；关掉后就只按 Ctrl+S 保存。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="autosaveSeconds">
              <option :value="0">关闭</option>
              <option :value="1">1 秒</option>
              <option :value="2">2 秒 · 默认</option>
              <option :value="3">3 秒</option>
              <option :value="5">5 秒</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>拼写检查</b><span>给正文加系统拼写检查（中文文档基本用不到，英文写作时再开）。</span></div>
          <div class="ctl">
            <button class="switch" :class="{ on: spellcheck }" @click="spellcheck = !spellcheck"></button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          粘贴图片会自动存进附件库、正文里只留引用，这条行为始终开启，不受这里的设置影响。
        </div>
      </div>
    </div>
  </div>
</template>
