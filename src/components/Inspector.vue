<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import Icon from "./Icon.vue";
import {
  app,
  activeTab,
  findNode,
  saveDocTags,
  toggleDocApi,
  toggleDocApiCopy,
  toggleDocApiDownload,
  toggleDocStar,
  togglePanel,
} from "../lib/store";
import { resolveAsset } from "../lib/api";
import { fileIconSvg } from "../lib/file-icon";

const tab = ref<"outline" | "props" | "attach">("outline");

const node = computed(() => (activeTab.value ? findNode(activeTab.value.path) : null));

/** 脑图文档没有 Markdown 标题，大纲面板要换一句话，别让人以为文档坏了 */
const isMind = computed(() => /\.mindmap$/i.test(activeTab.value?.path ?? ""));

/** 接口分享三档：没开放 / 纯只读 / 可拷正文 / 可拷正文还能下文件 */
const permNote = computed(() => {
  const n = node.value;
  if (!n?.api) return "现在没开放调用：外部脚本连不上，也拿不到任何东西。";
  if (!n.apiCopy) return "当前：只读。外部能看正文，但不能复制、不能下载，图片也不给。";
  if (!n.apiDownload) return "当前：可拷贝。正文能看也能复制，图片和原文件不给。";
  return "当前：可拷贝 + 可下载。正文、原文件和图片都能拿走，拿走的是副本，改动不会同步回来。";
});

function flipApi() {
  const n = node.value;
  if (n) toggleDocApi(n.path);
}
function flipCopy() {
  const n = node.value;
  if (n?.api) toggleDocApiCopy(n.path, !n.apiCopy);
}
function flipDownload() {
  const n = node.value;
  if (n?.api) toggleDocApiDownload(n.path, !n.apiDownload);
}

const stats = computed(() => {
  const md = activeTab.value?.content ?? "";
  const plain = md.replace(/```[\s\S]*?```/g, "").replace(/[#>*_`~\-\[\]()!]/g, " ");
  const cjk = (plain.match(/\p{Script=Han}/gu) ?? []).length;
  const words = plain.split(/\s+/).filter((w) => w && !/\p{Script=Han}/u.test(w)).length;
  return { words: cjk + words, lines: md.split("\n").length, chars: md.length };
});

const refs = computed(() => {
  const md = activeTab.value?.content ?? "";
  const out: { rel: string; id: string; name: string }[] = [];
  const ids = new Set<string>();
  // 库内规范形式 docimg://@id、WebView 地址 http://docimg.localhost/att/id，两种都认
  const re = /docimg:\/\/@?([A-Za-z0-9_-]+)|(?:docimg\.localhost|docimg:\/\/localhost)\/att\/([A-Za-z0-9_-]+)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(md))) {
    const id = m[1] ?? m[2];
    if (id) ids.add(id);
  }
  // 老写法 attachments/<文件名> 也折算回 id
  const reName = /attachments\/([^\s)"']+)/g;
  while ((m = reName.exec(md))) {
    const a = app.attachments.find((x) => x.name === m![1]);
    if (a?.id) ids.add(a.id);
  }
  for (const id of ids) {
    const a = app.attachments.find((x) => x.id === id);
    if (!a) continue;
    out.push({ rel: `docimg://@${id}`, id, name: a.name });
  }
  return out;
});

/** 大纲按 Markdown 的 #~###### 六层生成，跳转也必须认全六层，
 *  只查 h1~h3 会让带四级标题的文档「点第三章跳到第四章」 */
const HEAD_SEL = "h1,h2,h3,h4,h5,h6";

function normText(s: string | null | undefined) {
  return (s ?? "").replace(/\s+/g, " ").trim();
}

function jump(i: number) {
  const heads = Array.from(
    document.querySelectorAll(`.paper .ProseMirror ${HEAD_SEL}`)
  ) as HTMLElement[];
  const want = app.outline[i];
  if (!heads.length || !want) return;
  // 先按序号，序号对不上就按标题文字兜底（同名取第一个）
  let node = heads[i];
  if (!node || normText(node.textContent) !== normText(want.text)) {
    const byText = heads.find((h) => normText(h.textContent) === normText(want.text));
    if (byText) node = byText;
  }
  node?.scrollIntoView({ behavior: "smooth", block: "start" });
}

/* 换文档时把大纲面板滚回顶部，否则上一篇翻到一半的偏移会留在下一篇 */
const bodyEl = ref<HTMLElement | null>(null);

watch(
  () => activeTab.value?.path,
  async () => {
    await nextTick();
    if (bodyEl.value) bodyEl.value.scrollTop = 0;
  }
);

function fmt(t: number) {
  if (!t) return "—";
  return new Date(t * 1000).toLocaleDateString("zh-CN");
}

/* ---------- 标签与星标 ---------- */

const tagInput = ref("");
const nodeTags = computed(() => node.value?.tags ?? []);
const starred = computed(() => !!node.value?.starred);

async function addTag() {
  const v = tagInput.value.trim().replace(/^#/, "");
  tagInput.value = "";
  if (!v || !node.value) return;
  if (nodeTags.value.includes(v)) return;
  await saveDocTags(node.value.path, [...nodeTags.value, v]);
}

async function delTag(t: string) {
  if (!node.value) return;
  await saveDocTags(
    node.value.path,
    nodeTags.value.filter((x) => x !== t)
  );
}

function starDoc() {
  if (node.value) toggleDocStar(node.value.path);
}

function attachOf(rel: string) {
  return app.attachments.find((a) => a.rel === rel);
}
const thumbs = ref<Record<string, string>>({});

watch(
  refs,
  async (list) => {
    for (const r of list) {
      if (thumbs.value[r.rel]) continue;
      if (attachOf(r.rel)?.kind !== "image") continue;
      const url = await resolveAsset(r.rel);
      if (url) thumbs.value[r.rel] = url;
    }
  },
  { immediate: true }
);
</script>

<template>
  <aside class="inspector">
    <div class="ins-tabs">
      <button :class="{ on: tab === 'outline' }" @click="tab = 'outline'">
        <Icon name="list" size="sm" />大纲
      </button>
      <button :class="{ on: tab === 'props' }" @click="tab = 'props'">
        <Icon name="info" size="sm" />属性
      </button>
      <button :class="{ on: tab === 'attach' }" @click="tab = 'attach'">
        <Icon name="clip" size="sm" />附件
      </button>
      <div class="spacer"></div>
      <button class="icon-btn panel-btn" title="收起面板" @click="togglePanel('inspector')">
        <Icon name="panel" size="sm" />
      </button>
    </div>

    <div ref="bodyEl" class="ins-body">
      <template v-if="tab === 'outline'">
        <div class="ins-sec">
          <h4>文档结构</h4>
          <div v-if="app.outline.length">
            <div
              v-for="(o, i) in app.outline"
              :key="o.id"
              class="outline-item"
              :class="{ 'lv2': o.level === 2, 'lv3': o.level >= 3, on: i === 0 }"
              @click="jump(i)"
            >
              {{ o.text }}
            </div>
          </div>
          <div v-else class="outline-empty">
            {{ isMind ? "脑图不按标题列大纲，结构直接在画布上看。" : "这篇文档还没有标题。" }}
          </div>
        </div>

        <div class="ins-sec">
          <h4>反向链接</h4>
          <div class="outline-empty">暂无其他文档引用本篇。</div>
        </div>
      </template>

      <template v-else-if="tab === 'props'">
        <div class="ins-sec">
          <div class="sec-head">
            <h4>属性</h4>
            <button
              v-if="node"
              class="star-btn"
              :class="{ on: starred }"
              :title="starred ? '取消星标' : '加星标'"
              @click="starDoc"
            >
              <Icon name="star" size="sm" />
            </button>
          </div>
          <div class="kv"><span class="k">位置</span><span class="v">{{ activeTab?.path.replace(/\.md$/i, "") ?? "—" }}</span></div>
          <div class="kv"><span class="k">字数</span><span class="v">{{ stats.words.toLocaleString() }}</span></div>
          <div class="kv"><span class="k">行数</span><span class="v">{{ stats.lines }}</span></div>
          <div class="kv"><span class="k">字符</span><span class="v">{{ stats.chars.toLocaleString() }}</span></div>
          <div class="kv"><span class="k">修改</span><span class="v">{{ fmt(node?.mtime ?? 0) }}</span></div>
          <div class="kv"><span class="k">大小</span><span class="v">{{ node ? `${(node.size / 1024).toFixed(1)} KB` : "—" }}</span></div>
        </div>
        <div class="ins-sec">
          <h4>标签</h4>
          <div class="tag-edit">
            <span
              v-for="t in nodeTags"
              :key="t"
              class="chip on tag-chip"
              :title="`点击移除标签「${t}」`"
              @click="delTag(t)"
            >
              {{ t }}
              <span class="tag-x"><Icon name="close" size="sm" /></span>
            </span>
            <input
              v-model="tagInput"
              class="tag-input"
              placeholder="输入后回车"
              :disabled="!node"
              @keydown.enter.prevent="addTag"
              @keydown.esc.prevent="tagInput = ''"
              @blur="addTag"
            />
          </div>
          <div v-if="node && !nodeTags.length" class="outline-empty">还没有标签，输入后回车就能加上。</div>
        </div>
        <div v-if="app.settings.apiEnabled && node && !node.isDir" class="ins-sec">
          <h4>接口分享</h4>
          <div class="perm-row">
            <div class="txt">
              <b>可被外部调用</b>
              <span>把这篇文章列入接口列表</span>
            </div>
            <button class="switch" :class="{ on: node.api }" @click="flipApi"></button>
          </div>
          <div class="perm-row" :class="{ off: !node.api }">
            <div class="txt">
              <b>允许拷贝</b>
              <span>能看也能复制正文；关掉就只能看</span>
            </div>
            <button
              class="switch"
              :class="{ on: node.apiCopy }"
              :disabled="!node.api"
              @click="flipCopy"
            ></button>
          </div>
          <div class="perm-row" :class="{ off: !node.api }">
            <div class="txt">
              <b>允许下载</b>
              <span>连原文件与图片一起；关掉是纯只读</span>
            </div>
            <button
              class="switch"
              :class="{ on: node.apiDownload }"
              :disabled="!node.api"
              @click="flipDownload"
            ></button>
          </div>
          <div class="perm-note">{{ permNote }}</div>
        </div>
      </template>

      <template v-else>
        <div class="ins-sec">
          <h4>本篇引用 · {{ refs.length }}</h4>
          <div v-if="refs.length" class="ins-thumbs">
            <div
              v-for="r in refs"
              :key="r.rel"
              class="ins-thumb"
              :title="r.name"
              @click="app.view = 'attachments'; app.activeAttach = r.rel"
            >
              <img v-if="thumbs[r.rel]" :src="thumbs[r.rel]" alt="" />
              <span v-else class="file-type-ic" v-html="fileIconSvg(r.name)"></span>
            </div>
          </div>
          <div v-else class="outline-empty">这篇文档还没有引用附件。</div>
        </div>
        <div class="ins-sec">
          <button class="btn" style="width: 100%" @click="app.view = 'attachments'">
            <Icon name="clip" size="sm" />打开附件库
          </button>
        </div>
      </template>
    </div>
  </aside>
</template>
