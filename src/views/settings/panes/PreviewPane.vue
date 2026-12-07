<script setup lang="ts">
import { computed, reactive } from "vue";
import Icon from "../../../components/Icon.vue";
import { app, toast } from "../../../lib/store";
import { saveSettings } from "../../../lib/api";
import {
  AMBIGUOUS_PREVIEW_EXT,
  DEFAULT_PREVIEW_EXT,
  PREVIEW_SETTING_KEY,
  RENDER_FORMATS,
  isReservedPreviewExt,
  type PreviewGroup,
  type RenderFormat,
} from "../../../lib/preview-defaults";

const PREVIEW_GROUPS: {
  id: PreviewGroup;
  name: string;
  desc: string;
  placeholder: string;
}[] = [
  {
    id: "audio",
    name: "音频",
    desc: "用卡片里的播放器打开；编码不支持时仍会提示播放失败。",
    placeholder: "mp3、wav、m4a",
  },
  {
    id: "video",
    name: "视频",
    desc: "MP4 / WebM 等直接播放，TS 会在打开前自动识别，不在这里配置。",
    placeholder: "mp4、mov、webm",
  },
  {
    id: "text",
    name: "纯文本",
    desc: "不加载语法语言包，按等宽纯文本显示。CSV / 字幕也默认放这里。",
    placeholder: "txt、md、csv",
  },
  {
    id: "code",
    name: "代码文本",
    desc: "用只读 CodeMirror 查看，按文件名自动加载语法高亮与行号。",
    placeholder: "css、js、vue",
  },
];

const previewMemoryMb = computed({
  get: () => app.settings.previewMemoryMb ?? 96,
  set: async (v: number) => {
    app.settings.previewMemoryMb = Number(v);
    await saveSettings(app.settings);
    toast(
      Number(v) === 0
        ? "所有附件都整份解密到内存"
        : `超过 ${v}MB 的附件改为落盘预览`
    );
  },
});

const previewDrafts = reactive<Record<PreviewGroup, string>>({
  audio: "",
  video: "",
  text: "",
  code: "",
});

/** 代码组默认有近百个扩展名，先折叠一部分，避免整页被标签铺满 */
const PREVIEW_CHIP_LIMIT = 18;
const previewExpanded = reactive<Record<PreviewGroup, boolean>>({
  audio: false,
  video: false,
  text: false,
  code: false,
});

function visiblePreviewList(group: PreviewGroup) {
  const list = previewList(group);
  return previewExpanded[group] ? list : list.slice(0, PREVIEW_CHIP_LIMIT);
}

function hiddenPreviewCount(group: PreviewGroup) {
  return Math.max(0, previewList(group).length - PREVIEW_CHIP_LIMIT);
}

function previewList(group: PreviewGroup) {
  const key = PREVIEW_SETTING_KEY[group];
  const list = app.settings[key];
  return Array.isArray(list) ? list : [...DEFAULT_PREVIEW_EXT[group]];
}

async function savePreviewList(group: PreviewGroup, list: string[]) {
  app.settings[PREVIEW_SETTING_KEY[group]] = [...new Set(list)];
  await saveSettings(app.settings);
}

function normalizeExt(raw: string) {
  return raw.trim().toLowerCase().replace(/^\.+/, "").replace(/[^a-z0-9+#_-]/g, "");
}

async function addPreviewExt(group: PreviewGroup) {
  const tokens = previewDrafts[group]
    .split(/[,，、\s]+/)
    .map(normalizeExt)
    .filter(Boolean);
  if (!tokens.length) {
    toast("先输入扩展名，例如 css 或 css,scss");
    return;
  }
  const list = [...previewList(group)];
  let added = 0;
  for (const ext of tokens) {
    if (isReservedPreviewExt(ext)) {
      toast(`.${ext} 是固定渲染型或自动识别格式，不能加入可配置组`);
      continue;
    }
    const other = PREVIEW_GROUPS.find(
      (g) => g.id !== group && previewList(g.id).includes(ext)
    );
    if (other) {
      toast(`.${ext} 已在「${other.name}」里，先移除再添加`);
      continue;
    }
    if (list.includes(ext)) continue;
    list.push(ext);
    added++;
  }
  if (!added) return;
  await savePreviewList(group, list);
  previewDrafts[group] = "";
  toast(`已加入 ${added} 个扩展名`);
}

async function removePreviewExt(group: PreviewGroup, ext: string) {
  await savePreviewList(
    group,
    previewList(group).filter((x) => x !== ext)
  );
}

async function resetPreviewGroup(group: PreviewGroup) {
  await savePreviewList(group, [...DEFAULT_PREVIEW_EXT[group]]);
  toast(`「${PREVIEW_GROUPS.find((g) => g.id === group)?.name ?? group}」已恢复默认`);
}

function renderExtLabel(f: RenderFormat) {
  return f.exts.map((e) => `.${e}`).join(" / ");
}
</script>

<template>
  <div class="hd">
    <h2>附件预览</h2>
    <p>按扩展名决定附件卡片用哪种预览方式。音频、视频、纯文本、代码文本可以调整；HTML、PDF、Word 等依赖内置渲染器的格式固定处理。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>预览内存上限</b>
        <span class="tag">{{ previewMemoryMb === 0 ? "全部内存" : `超过 ${previewMemoryMb}MB 落盘` }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>单个附件超过多少就不整份放内存</b>
            <span>
              不超过的整份解密到内存，切换、拖进度都快；超过的落到
              <code>%LOCALAPPDATA%\DesktopDocs\preview</code>，按需从磁盘读，锁定 / 退出 / 启动自动清。
              0 = 不限制。
            </span>
          </div>
          <div class="ctl">
            <select class="select" v-model.number="previewMemoryMb">
              <option :value="32">32 MB</option>
              <option :value="64">64 MB</option>
              <option :value="96">96 MB</option>
              <option :value="128">128 MB</option>
              <option :value="256">256 MB</option>
              <option :value="512">512 MB</option>
              <option :value="0">不限制</option>
            </select>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>可配置类型</b>
        <span class="tag">按扩展名 · 小写、不带点</span>
      </div>
      <div class="bd">
        <div v-for="g in PREVIEW_GROUPS" :key="g.id" class="preview-group">
          <div class="pg-head">
            <div class="pg-title">
              <b>{{ g.name }}</b>
              <span>{{ g.desc }}</span>
            </div>
            <div class="pg-tools">
              <span class="chip">{{ previewList(g.id).length }} 个</span>
              <button class="btn" @click="resetPreviewGroup(g.id)">恢复默认</button>
            </div>
          </div>
          <div class="preview-chips">
            <button
              v-for="ext in visiblePreviewList(g.id)"
              :key="ext"
              type="button"
              class="chip ext"
              :title="`移除 .${ext}`"
              @click="removePreviewExt(g.id, ext)"
            >
              {{ ext }}<span class="x">×</span>
            </button>
            <button
              v-if="hiddenPreviewCount(g.id) > 0"
              type="button"
              class="chip more"
              @click="previewExpanded[g.id] = !previewExpanded[g.id]"
            >
              {{ previewExpanded[g.id] ? "收起" : `还有 ${hiddenPreviewCount(g.id)} 个` }}
            </button>
            <span v-if="!previewList(g.id).length" class="preview-empty">还没有扩展名</span>
          </div>
          <div class="preview-add">
            <input
              class="db-input"
              v-model="previewDrafts[g.id]"
              :placeholder="g.placeholder"
              @keydown.enter.prevent="addPreviewExt(g.id)"
            />
            <button class="btn" @click="addPreviewExt(g.id)">添加</button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          可以一次粘贴多个扩展名，用逗号或空格分开；同一扩展名只能属于一组。点击扩展名标签即可移除。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>固定渲染型</b>
        <span class="tag">内置渲染器</span>
      </div>
      <div class="bd">
        <div class="preview-fixed">
          <span
            v-for="f in RENDER_FORMATS"
            :key="f.label"
            class="chip"
            :class="{ warn: !f.ready }"
          >
            {{ f.label }} · {{ renderExtLabel(f) }}<template v-if="!f.ready">（待支持）</template>
          </span>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          PDF、Word（.docx / .docm / .dotx）、HTML（.html / .htm / .xhtml）、Excel（.xlsx / .xls / .xlsm / .xlsb / .ods）、PowerPoint（.pptx / .pptm / .ppsx / .potx）、PSD / PSB、AI 均为内置渲染器；.ai 需要文件里带 PDF 兼容数据，PSD / PSB 只显示合成图。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>自动识别与其它</b>
        <span class="tag">不参与配置</span>
      </div>
      <div class="bd">
        <div class="preview-fixed">
          <span v-for="ext in AMBIGUOUS_PREVIEW_EXT" :key="ext" class="chip">
            .{{ ext }} · 自动识别
          </span>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          .ts / .m2ts / .mts 可能是 TypeScript 源码，也可能是 MPEG-TS 视频；打开前会读文件头判断，不能放进音频、视频或代码组。exe、dll、zip 等未列出的扩展名默认归“其它”，不提供预览。
          图片继续走正文图片节点：jpg、png、gif、svg、webp、bmp 等由浏览器原生能力显示，不参与这里的分组。
        </div>
      </div>
    </div>
  </div>
</template>
