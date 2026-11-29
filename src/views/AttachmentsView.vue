<script setup lang="ts">
import { computed, ref, watch } from "vue";
import Icon from "../components/Icon.vue";
import {
  app,
  activeAttachment,
  askConfirm,
  openDoc,
  refreshAttachments,
  toast,
  uploadAttachments,
} from "../lib/store";
import {
  attachmentDocs,
  deleteAttachment,
  openExternal,
  openAttachment,
  purgeOrphanAttachments,
  resolveAsset,
} from "../lib/api";
import type { DocRef } from "../lib/types";

const filter = ref<"all" | "image" | "doc" | "media" | "other" | "unused">("all");
const q = ref("");
const thumbs = ref<Record<string, string>>({});

function refOf(a: { id?: string; rel: string; refs?: number }) {
  if (typeof a.refs === "number") return a.refs;
  return (a.id ? app.attachRefs[a.id] : app.attachRefs[a.rel]) ?? 0;
}

const counts = computed(() => ({
  all: app.attachments.length,
  image: app.attachments.filter((a) => a.kind === "image").length,
  doc: app.attachments.filter((a) => a.kind === "pdf" || a.kind === "doc").length,
  media: app.attachments.filter((a) => a.kind === "video" || a.kind === "audio").length,
  other: app.attachments.filter((a) => a.kind === "other").length,
  unused: app.attachments.filter((a) => refOf(a) === 0).length,
}));

const totalSize = computed(() => app.attachments.reduce((s, a) => s + a.size, 0));

const list = computed(() => {
  let out = app.attachments;
  if (filter.value === "image") out = out.filter((a) => a.kind === "image");
  if (filter.value === "doc") out = out.filter((a) => a.kind === "pdf" || a.kind === "doc");
  if (filter.value === "media") out = out.filter((a) => a.kind === "video" || a.kind === "audio");
  if (filter.value === "other") out = out.filter((a) => a.kind === "other");
  if (filter.value === "unused") out = out.filter((a) => refOf(a) === 0);
  if (q.value.trim()) {
    const k = q.value.trim().toLowerCase();
    out = out.filter((a) => a.name.toLowerCase().includes(k));
  }
  return out;
});

watch(
  app.attachments,
  async (list) => {
    for (const a of list) {
      if (a.kind !== "image" || thumbs.value[a.rel]) continue;
      const url = await resolveAsset(a.rel);
      if (url) thumbs.value[a.rel] = url;
    }
  },
  { immediate: true, deep: true }
);

const usedBy = computed(() => {
  const a = activeAttachment.value;
  if (!a) return 0;
  return refOf(a);
});

function fmtSize(n: number) {
  if (n > 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n > 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
}
function fmtDate(t: number) {
  if (!t) return "—";
  return new Date(t * 1000).toLocaleString("zh-CN", { hour12: false }).slice(0, 16);
}
function kindLabel(k: string) {
  return (
    { image: "图片", video: "视频", audio: "音频", pdf: "PDF", doc: "文档", other: "文件" } as Record<string, string>
  )[k] ?? k;
}

function badge(a: { name: string; kind: string }) {
  if (a.kind === "pdf") return "PDF";
  if (a.kind === "video") return "MP4";
  if (a.kind === "audio") return "AUDIO";
  if (a.kind === "other") {
    const ext = a.name.split(".").pop() ?? "FILE";
    return ext.toUpperCase().slice(0, 5);
  }
  return "DOC";
}

function iconOf(kind: string) {
  if (kind === "image") return "img";
  if (kind === "video" || kind === "audio") return "film";
  if (kind === "pdf" || kind === "doc") return "file";
  return "inbox";
}

const refDocs = ref<DocRef[]>([]);
const refsOpen = ref(false);
const refsBusy = ref(false);

watch(activeAttachment, () => {
  refsOpen.value = false;
  refDocs.value = [];
});

/** 展开「哪些文档引用了它」，点条目直接跳过去 */
async function toggleRefs() {
  const a = activeAttachment.value;
  if (!a) return;
  if (refsOpen.value) {
    refsOpen.value = false;
    return;
  }
  refsBusy.value = true;
  try {
    refDocs.value = await attachmentDocs(a.id ?? "", a.name);
  } catch {
    refDocs.value = [];
  }
  refsBusy.value = false;
  refsOpen.value = true;
  if (!refDocs.value.length) toast("还没有文档引用这个附件");
}

async function openRefDoc(path: string) {
  await openDoc(path, true, "read");
}

async function copyPath() {
  const a = activeAttachment.value;
  if (!a) return;
  await navigator.clipboard.writeText(a.rel);
  toast("引用已复制");
}

async function del() {
  const a = activeAttachment.value;
  if (!a) return;
  const ok = await askConfirm({
    title: "删除附件",
    message: `「${a.name}」删除后，引用处会变成空链接。`,
    ok: "删除",
    danger: true,
  });
  if (!ok) return;
  await deleteAttachment(a.path);
  app.activeAttach = "";
  await refreshAttachments();
  toast("已删除附件");
}

/** 一键清掉所有零引用的附件（图片文件一起删） */
async function purgeOrphans() {
  if (!counts.value.unused) return;
  const ok = await askConfirm({
    title: "清理未引用附件",
    message: `将删除 ${counts.value.unused} 个没有任何文档引用的附件，磁盘文件一起清掉，不可撤销。`,
    ok: "清理",
    danger: true,
  });
  if (!ok) return;
  const names = await purgeOrphanAttachments();
  if (app.activeAttach && !app.attachments.some((x) => x.path === app.activeAttach)) app.activeAttach = "";
  await refreshAttachments();
  toast(names.length ? `已清理 ${names.length} 个未引用附件` : "没有需要清理的附件");
}
</script>

<template>
  <div class="att-page">
    <div class="att-main">
      <div class="att-head">
        <div class="att-title">
          <h2>附件库</h2>
          <p>{{ counts.all }} 个文件 · {{ fmtSize(totalSize) }} · 图片、PDF、音视频统一管理</p>
        </div>
        <div class="spacer"></div>
        <div class="search">
          <Icon name="search" size="sm" />
          <input v-model="q" placeholder="搜索附件…" />
        </div>
        <button class="btn primary" @click="uploadAttachments"><Icon name="plus" size="sm" />上传文件</button>
        <button class="icon-btn" title="打开附件文件夹" @click="openExternal('attachments')">
          <Icon name="folder" />
        </button>
      </div>

      <div class="att-chips">
        <button class="chip" :class="{ on: filter === 'all' }" @click="filter = 'all'">全部 {{ counts.all }}</button>
        <button class="chip" :class="{ on: filter === 'image' }" @click="filter = 'image'">图片 {{ counts.image }}</button>
        <button class="chip" :class="{ on: filter === 'doc' }" @click="filter = 'doc'">文档 {{ counts.doc }}</button>
        <button class="chip" :class="{ on: filter === 'media' }" @click="filter = 'media'">音视频 {{ counts.media }}</button>
        <button class="chip" :class="{ on: filter === 'other' }" @click="filter = 'other'">其他 {{ counts.other }}</button>
        <button
          class="chip"
          :class="{ on: filter === 'unused' }"
          :style="counts.unused ? 'color: var(--danger)' : ''"
          @click="filter = filter === 'unused' ? 'all' : 'unused'"
        >
          未引用 {{ counts.unused }}
        </button>
        <button v-if="counts.unused" class="chip" style="color: var(--danger)" @click="purgeOrphans">
          <Icon name="trash" size="sm" />清理未引用
        </button>
        <div class="spacer"></div>
        <span style="font-size: 11px; color: var(--text-3)">按修改时间倒序</span>
      </div>

      <div class="att-grid">
        <div
          v-for="a in list"
          :key="a.path"
          class="att-card"
          :class="{ on: app.activeAttach === a.path, unused: refOf(a) === 0 }"
          @click="app.activeAttach = a.path"
        >
          <div class="thumb" :class="`k-${a.kind}`">
            <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
            <Icon v-else class="ic" :name="iconOf(a.kind)" />
            <span v-if="!thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
            <span v-if="refOf(a) === 0" class="ubadge">未引用</span>
          </div>
          <div class="meta">
            <b>{{ a.name }}</b>
            <span>{{ fmtSize(a.size) }}<template v-if="refOf(a)"> · {{ refOf(a) }} 篇引用</template></span>
          </div>
        </div>

        <div class="att-drop" @click="uploadAttachments">
          <Icon name="plus" size="sm" />
          把图片或文件导入附件库，或 <b>点击选择</b> · 单文件上限 200 MB
        </div>
      </div>
    </div>

    <div class="att-detail">
      <div class="hd"><Icon name="img" size="sm" />附件详情</div>
      <div v-if="activeAttachment" class="bd">
        <div class="att-preview">
          <img v-if="thumbs[activeAttachment.rel]" :src="thumbs[activeAttachment.rel]" alt="" />
          <span v-else>{{ badge(activeAttachment) }} 文件</span>
        </div>

        <h3>{{ activeAttachment.name }}</h3>
        <div class="sub">
          {{ kindLabel(activeAttachment.kind) }} · {{ fmtSize(activeAttachment.size) }}
        </div>

        <div class="att-kv">
          <div class="row"><span class="k">修改于</span><span class="v">{{ fmtDate(activeAttachment.mtime) }}</span></div>
          <div class="row"><span class="k">位置</span><span class="v">{{ activeAttachment.rel }}</span></div>
          <div class="row refs" :class="{ open: refsOpen }" @click="toggleRefs">
            <span class="k">引用</span>
            <span class="v">
              {{ refsBusy ? "读取中…" : usedBy ? `${usedBy} 篇文档` : "未被引用" }}
              <span v-if="usedBy" class="caret">{{ refsOpen ? "收起" : "查看" }}</span>
            </span>
          </div>
        </div>

        <div v-if="refsOpen" class="ref-list">
          <button v-for="d in refDocs" :key="d.path" class="ref-item" :title="d.path" @click="openRefDoc(d.path)">
            <Icon name="file" size="sm" />
            <span class="rt">{{ d.title }}</span>
            <span class="rp">{{ d.path }}</span>
          </button>
          <div v-if="!refDocs.length" class="ref-empty">还没有文档引用它</div>
        </div>

        <div class="att-acts">
          <button @click="openAttachment(activeAttachment.rel)">
            <Icon name="eye" size="sm" />
            <b>打开原文件</b>
            <span>系统默认程序</span>
          </button>
          <button @click="copyPath">
            <Icon name="link" size="sm" />
            <b>复制引用</b>
            <span>docimg:// 写法</span>
          </button>
          <button class="danger" @click="del">
            <Icon name="trash" size="sm" />
            <b>删除附件</b>
          </button>
        </div>

        <div class="att-tip">
          <Icon name="info" size="sm" />
          <span>
            图片以 <b style="font-family: var(--mono)">&lt;id&gt;</b> 为名存放在数据文件夹的
            <b style="font-family: var(--mono)">attachments/images/年/月/日</b> 下，库里只存路径；文档写作
            <b style="font-family: var(--mono)">docimg://@id</b>，移动或改名都不会断链。删除文档时，只被它引用的附件会被一并清掉。
          </span>
        </div>
      </div>
      <div v-else class="bd" style="display: grid; place-content: center; color: var(--text-3); font-size: 11.5px; text-align: center">
        选一个附件查看详情
      </div>
    </div>
  </div>
</template>
