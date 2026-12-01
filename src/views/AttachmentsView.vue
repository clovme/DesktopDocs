<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from "vue";
import Icon from "../components/Icon.vue";
import {
  app,
  activeAttachment,
  activeTab,
  askConfirm,
  insertAttachmentIntoActiveDoc,
  openDoc,
  refreshAttachments,
  toast,
  uploadAttachments,
} from "../lib/store";
import {
  attachmentDocs,
  attachmentGroups,
  deleteAttachment,
  openExternal,
  openAttachment,
  purgeOrphanAttachments,
  resolveAsset,
} from "../lib/api";
import type { Attachment, AttachmentDocGroup, DocRef } from "../lib/types";
import { fileIconSvg } from "../lib/file-icon";

type Filter = "all" | "image" | "doc" | "media" | "other" | "unused";
type Mode = "docPick" | "doc" | "file";

const filter = ref<Filter>("all");
const mode = ref<Mode>("docPick");
const q = ref("");
const thumbs = ref<Record<string, string>>({});
const groups = ref<AttachmentDocGroup[]>([]);
const groupsLoading = ref(true);

function refOf(a: { id?: string; rel: string; refs?: number }) {
  if (typeof a.refs === "number") return a.refs;
  return (a.id ? app.attachRefs[a.id] : app.attachRefs[a.rel]) ?? 0;
}

const byId = computed(() => {
  const out = new Map<string, Attachment>();
  for (const a of app.attachments) if (a.id) out.set(a.id, a);
  return out;
});

/** 从「文章 → 附件」反推每个附件实际被几篇文章用到；比后台异步计数更新 */
const groupRefs = computed(() => {
  const out = new Map<string, number>();
  for (const g of groups.value) {
    for (const id of g.ids) out.set(id, (out.get(id) ?? 0) + 1);
  }
  return out;
});

function countOf(a: Attachment) {
  const key = a.id || a.rel;
  return groupRefs.value.get(key) ?? refOf(a);
}

function passType(a: Attachment) {
  if (filter.value === "image") return a.kind === "image";
  if (filter.value === "doc") return a.kind === "pdf" || a.kind === "doc";
  if (filter.value === "media") return a.kind === "video" || a.kind === "audio";
  if (filter.value === "other") return a.kind === "other";
  return true;
}

function passQuery(a: Attachment) {
  const k = q.value.trim().toLowerCase();
  return !k || a.name.toLowerCase().includes(k);
}

const counts = computed(() => ({
  all: app.attachments.length,
  image: app.attachments.filter((a) => a.kind === "image").length,
  doc: app.attachments.filter((a) => a.kind === "pdf" || a.kind === "doc").length,
  media: app.attachments.filter((a) => a.kind === "video" || a.kind === "audio").length,
  other: app.attachments.filter((a) => a.kind === "other").length,
  shared: app.attachments.filter((a) => countOf(a) > 1).length,
  unused: app.attachments.filter((a) => countOf(a) === 0).length,
}));

const totalSize = computed(() => app.attachments.reduce((s, a) => s + a.size, 0));

const list = computed(() => {
  let out = app.attachments;
  if (filter.value === "image") out = out.filter((a) => a.kind === "image");
  if (filter.value === "doc") out = out.filter((a) => a.kind === "pdf" || a.kind === "doc");
  if (filter.value === "media") out = out.filter((a) => a.kind === "video" || a.kind === "audio");
  if (filter.value === "other") out = out.filter((a) => a.kind === "other");
  if (filter.value === "unused") out = out.filter((a) => countOf(a) === 0);
  if (q.value.trim()) {
    const k = q.value.trim().toLowerCase();
    out = out.filter((a) => a.name.toLowerCase().includes(k));
  }
  return out;
});

/** 一组文章里真正属于它的附件（保持附件库的倒序） */
function groupAttachments(g: AttachmentDocGroup) {
  const out: Attachment[] = [];
  const seen = new Set<string>();
  for (const id of g.ids) {
    const a = byId.value.get(id);
    if (!a || seen.has(a.path)) continue;
    seen.add(a.path);
    out.push(a);
  }
  return out;
}

/** 按文章视图：单篇独占的附件挂在文章下，跨文章的不在这里重复 */
const articleGroups = computed(() => {
  const k = q.value.trim().toLowerCase();
  return groups.value
    .map((g) => {
      const all = groupAttachments(g).filter(passType);
      const own = all.filter((a) => countOf(a) <= 1);
      const shared = all.filter((a) => countOf(a) > 1);
      const titleHit =
        !!k && (g.title.toLowerCase().includes(k) || g.path.toLowerCase().includes(k));
      const itemHit = !!k && own.some(passQuery);
      const show = own.length > 0 && (!k || titleHit || itemHit);
      return { group: g, atts: own, sharedCount: shared.length, show };
    })
    .filter((x) => x.show)
    .sort((a, b) => b.group.mtime - a.group.mtime);
});

/** 按文档查看：只列有附件的文档；共享附件也归到每篇文档下，不另做重复分组 */
const docGroups = computed(() => {
  const k = q.value.trim().toLowerCase();
  return groups.value
    .map((g) => {
      const atts = groupAttachments(g).filter(passType);
      const titleHit =
        !!k && (g.title.toLowerCase().includes(k) || g.path.toLowerCase().includes(k));
      const itemHit = !!k && atts.some(passQuery);
      const show = atts.length > 0 && (!k || titleHit || itemHit);
      const sharedCount = atts.filter((a) => countOf(a) > 1).length;
      return { group: g, atts, sharedCount, show };
    })
    .filter((x) => x.show)
    .sort((a, b) => b.group.mtime - a.group.mtime);
});

const pickedDocPath = ref("");
const orphanOpen = ref(false);

/** 选中的文档；被搜索过滤掉时退回第一篇 */
const activeDoc = computed(
  () =>
    docGroups.value.find((x) => x.group.path === pickedDocPath.value) ??
    docGroups.value[0] ??
    null,
);

function pickDoc(path: string) {
  pickedDocPath.value = path;
}

/** 跨文章共享：同一附件被多篇用到，集中放一组，避免每篇重复卡片 */
const sharedList = computed(() => {
  const k = q.value.trim().toLowerCase();
  const titleDocs = new Set<string>();
  if (k) {
    for (const g of groups.value) {
      if (g.title.toLowerCase().includes(k) || g.path.toLowerCase().includes(k)) {
        for (const id of g.ids) titleDocs.add(id);
      }
    }
  }
  return app.attachments
    .filter((a) => countOf(a) > 1)
    .filter(passType)
    .filter((a) => !k || passQuery(a) || (a.id ? titleDocs.has(a.id) : false));
});

/** 没有任何文章引用：放到最后一组，保留清理入口 */
const orphanList = computed(() =>
  app.attachments.filter((a) => countOf(a) === 0).filter(passType).filter(passQuery)
);

/** 按文件：有引用的照常铺网格，未引用的单独成组 */
const fileGridList = computed(() =>
  filter.value === "unused" ? list.value : list.value.filter((a) => countOf(a) > 0)
);
const fileOrphanList = computed(() => (filter.value === "unused" ? [] : orphanList.value));
const fileNoHit = computed(
  () =>
    !groupsLoading.value &&
    app.attachments.length > 0 &&
    fileGridList.value.length === 0 &&
    fileOrphanList.value.length === 0
);

const noHit = computed(
 () =>
    !groupsLoading.value &&
    app.attachments.length > 0 &&
    docGroups.value.length === 0 &&
    articleGroups.value.length === 0 &&
    sharedList.value.length === 0 &&
    orphanList.value.length === 0
);

watch(
  app.attachments,
  async (next) => {
    for (const a of next) {
      if (a.kind !== "image" || thumbs.value[a.rel]) continue;
      const url = await resolveAsset(a.rel);
      if (url) thumbs.value[a.rel] = url;
    }
  },
  { immediate: true, deep: true }
);

watch(mode, (next) => {
  if (next !== "file" && filter.value === "unused") filter.value = "all";
});

/** 点「未引用」跳到对应分组；按文件视图仍用筛选 */
async function jumpOrphans() {
  if (mode.value === "file") {
    filter.value = filter.value === "unused" ? "all" : "unused";
    return;
  }
  orphanOpen.value = true;
  await nextTick();
  document.getElementById("att-orphan")?.scrollIntoView({ behavior: "smooth", block: "start" });
}

async function loadGroups() {
  groupsLoading.value = true;
  try {
    groups.value = await attachmentGroups();
  } catch {
    groups.value = [];
    toast("读取文章归属失败");
  }
  groupsLoading.value = false;
}

onMounted(() => {
  void loadGroups();
});

async function pickAndUpload() {
  await uploadAttachments();
  await loadGroups();
}

const usedBy = computed(() => {
  const a = activeAttachment.value;
  if (!a) return 0;
  return countOf(a);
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

function badge(a: { name: string }) {
  const ext = a.name.split(".").pop() ?? "FILE";
  return ext.toUpperCase().slice(0, 5);
}

function metaOf(a: Attachment) {
  const n = countOf(a);
  if (mode.value !== "file" && n <= 1) return fmtSize(a.size);
  return n ? `${fmtSize(a.size)} · ${n} 篇引用` : fmtSize(a.size);
}

function openGroupDoc(path: string) {
  void openDoc(path, true, "read");
}

function jumpShared() {
  document.getElementById("att-shared")?.scrollIntoView({ behavior: "smooth", block: "start" });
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

async function insertToDoc() {
  const a = activeAttachment.value;
  if (!a) return;
  const ok = await insertAttachmentIntoActiveDoc(a);
  if (!ok) return;
  await refreshAttachments();
  await loadGroups();
  app.view = "workspace";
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
  await loadGroups();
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
  await loadGroups();
  toast(names.length ? `已清理 ${names.length} 个未引用附件` : "没有需要清理的附件");
}
</script>

<template>
  <div class="att-page">
    <div class="att-main">
      <div class="att-head">
        <div class="att-title">
          <h2>附件库</h2>
          <p>{{ counts.all }} 个文件 · {{ fmtSize(totalSize) }} · 按文档逐个展开，或按文件查类型</p>
        </div>
        <div class="spacer"></div>
        <div class="att-mode" role="tablist" aria-label="附件分组方式">
          <button :class="{ on: mode === 'docPick' }" @click="mode = 'docPick'">按文档</button>
          <button :class="{ on: mode === 'doc' }" @click="mode = 'doc'">依次展开</button>
          <button :class="{ on: mode === 'file' }" @click="mode = 'file'">按文件</button>
        </div>
        <div class="search">
          <Icon name="search" size="sm" />
          <input v-model="q" placeholder="搜索附件或文章…" />
        </div>
        <button class="btn primary" @click="pickAndUpload"><Icon name="plus" size="sm" />上传文件</button>
        <button class="icon-btn" title="打开附件文件夹" @click="openExternal('attachments')">
          <Icon name="folder" />
        </button>
      </div>

      <div class="att-chips">
        <button class="chip" :class="{ on: filter === 'all' }" @click="filter = 'all'">全部 {{ counts.all }}</button>
        <button class="chip" :class="{ on: filter === 'image' }" @click="filter = 'image'">图片 {{ counts.image }}</button>
        <button class="chip" :class="{ on: filter === 'doc' }" @click="filter = 'doc'">PDF/文档 {{ counts.doc }}</button>
        <button class="chip" :class="{ on: filter === 'media' }" @click="filter = 'media'">音视频 {{ counts.media }}</button>
        <button class="chip" :class="{ on: filter === 'other' }" @click="filter = 'other'">其他 {{ counts.other }}</button>
        <button
          class="chip"
          :class="{ on: mode === 'file' && filter === 'unused' }"
          :style="counts.unused ? 'color: var(--danger)' : ''"
          @click="jumpOrphans"
        >
          未引用 {{ counts.unused }}
        </button>
        <span v-if="mode === 'doc' && counts.shared" class="att-shared-note">
          <Icon name="link" size="sm" />{{ counts.shared }} 个跨文章共享
        </span>
        <button v-if="mode === 'file' && counts.unused" class="chip" style="color: var(--danger)" @click="purgeOrphans">
          <Icon name="trash" size="sm" />清理未引用
        </button>
        <div class="spacer"></div>
        <span style="font-size: 11px; color: var(--text-3)">
          {{
            mode === "docPick"
              ? "点一篇文档展开它的附件"
              : mode === "doc"
                ? "最近修改的文章优先"
                : "按修改时间倒序"
          }}
        </span>
      </div>

      <div v-if="groupsLoading" class="att-loading">
        <Icon name="refresh" size="sm" />正在整理文章归属…
      </div>

      <div v-else-if="!app.attachments.length" class="empty-state">
        <Icon name="inbox" />
        <p>附件库还是空的。<br />上传图片或文件，粘贴进正文后会自动记到对应文章下。</p>
        <button class="btn primary" @click="pickAndUpload"><Icon name="plus" size="sm" />上传文件</button>
      </div>

      <div v-else-if="mode === 'docPick'" class="att-groups">
        <section
          v-for="x in docGroups"
          :key="x.group.path"
          class="att-group att-fold"
          :class="{ open: activeDoc?.group.path === x.group.path }"
        >
          <div class="att-group-hd clickable" @click="pickDoc(x.group.path)">
            <Icon class="gh-caret" name="arrowRight" size="sm" />
            <span class="gh-ic doc"><Icon name="file" size="sm" /></span>
            <div class="gh-txt">
              <b>{{ x.group.title }}</b>
              <span>{{ x.group.path }}</span>
            </div>
            <span class="gh-count">{{ x.atts.length }} 个</span>
            <span v-if="x.sharedCount" class="gh-tag">{{ x.sharedCount }} 个共享</span>
            <button class="gh-open" title="打开这篇文章" @click.stop="openGroupDoc(x.group.path)">
              <Icon name="arrowRight" size="sm" />
            </button>
          </div>
          <div v-if="activeDoc?.group.path === x.group.path" class="att-grid">
            <div
              v-for="a in x.atts"
              :key="a.path"
              class="att-card"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <section
          v-if="orphanList.length"
          id="att-orphan"
          class="att-group att-orphan att-fold"
          :class="{ open: orphanOpen }"
        >
          <div class="att-group-hd clickable" @click="orphanOpen = !orphanOpen">
            <Icon class="gh-caret" name="arrowRight" size="sm" />
            <span class="gh-ic"><Icon name="inbox" size="sm" /></span>
            <div class="gh-txt">
              <b>未引用附件</b>
              <span>没有文章用到，确认后可清理</span>
            </div>
            <span class="gh-count">{{ orphanList.length }} 个</span>
            <button class="gh-shared danger" @click.stop="purgeOrphans">清理</button>
          </div>
          <div v-if="orphanOpen" class="att-grid">
            <div
              v-for="a in orphanList"
              :key="a.path"
              class="att-card unused"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
                <span class="ubadge">未引用</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <div v-if="!groupsLoading && !docGroups.length && !orphanList.length" class="att-no-hit">
          没有匹配的文档或附件
        </div>

        <div class="att-drop att-drop-bottom" @click="pickAndUpload">
          <Icon name="plus" size="sm" />
          把图片或文件导入附件库，或 <b>点击选择</b> · 单文件上限 200 MB
        </div>
      </div>

      <div v-else-if="mode === 'doc'" class="att-groups">
        <section v-if="sharedList.length" id="att-shared" class="att-group att-shared">
          <div class="att-group-hd">
            <span class="gh-ic"><Icon name="link" size="sm" /></span>
            <div class="gh-txt">
              <b>跨文章共享</b>
              <span>同一份附件被多篇文章使用，不重复塞进每篇</span>
            </div>
            <span class="gh-count">{{ sharedList.length }} 个</span>
          </div>
          <div class="att-grid">
            <div
              v-for="a in sharedList"
              :key="a.path"
              class="att-card"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <section v-for="x in articleGroups" :key="x.group.path" class="att-group">
          <div class="att-group-hd">
            <span class="gh-ic doc"><Icon name="file" size="sm" /></span>
            <div class="gh-txt">
              <b>{{ x.group.title }}</b>
              <span>{{ x.group.path }}</span>
            </div>
            <span class="gh-count">{{ x.atts.length }} 个</span>
            <button v-if="x.sharedCount" class="gh-shared" @click="jumpShared">另有 {{ x.sharedCount }} 个共享</button>
            <button class="gh-open" title="打开这篇文章" @click="openGroupDoc(x.group.path)">
              <Icon name="arrowRight" size="sm" />
            </button>
          </div>
          <div class="att-grid">
            <div
              v-for="a in x.atts"
              :key="a.path"
              class="att-card"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <section v-if="orphanList.length" id="att-orphan" class="att-group att-orphan">
          <div class="att-group-hd">
            <span class="gh-ic"><Icon name="inbox" size="sm" /></span>
            <div class="gh-txt">
              <b>未引用附件</b>
              <span>没有文章用到，确认后可清理</span>
            </div>
            <span class="gh-count">{{ orphanList.length }} 个</span>
            <button class="gh-shared danger" @click="purgeOrphans">清理</button>
          </div>
          <div class="att-grid">
            <div
              v-for="a in orphanList"
              :key="a.path"
              class="att-card unused"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
                <span class="ubadge">未引用</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <div v-if="noHit" class="att-no-hit">没有匹配的附件或文章</div>

        <div class="att-drop att-drop-bottom" @click="pickAndUpload">
          <Icon name="plus" size="sm" />
          把图片或文件导入附件库，或 <b>点击选择</b> · 单文件上限 200 MB
        </div>
      </div>

      <div v-else class="att-file">
        <div v-if="fileGridList.length" class="att-grid">
          <div
            v-for="a in fileGridList"
            :key="a.path"
            class="att-card"
            :class="{ on: app.activeAttach === a.path }"
            @click="app.activeAttach = a.path"
          >
            <div class="thumb" :class="`k-${a.kind}`">
              <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
              <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
              <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
            </div>
            <div class="meta">
              <b>{{ a.name }}</b>
              <span>{{ metaOf(a) }}</span>
            </div>
          </div>
        </div>

        <section v-if="fileOrphanList.length" id="att-orphan" class="att-group att-orphan">
          <div class="att-group-hd">
            <span class="gh-ic"><Icon name="inbox" size="sm" /></span>
            <div class="gh-txt">
              <b>未引用附件</b>
              <span>没有文章用到，确认后可清理</span>
            </div>
            <span class="gh-count">{{ fileOrphanList.length }} 个</span>
            <button class="gh-shared danger" @click="purgeOrphans">清理</button>
          </div>
          <div class="att-grid">
            <div
              v-for="a in fileOrphanList"
              :key="a.path"
              class="att-card unused"
              :class="{ on: app.activeAttach === a.path }"
              @click="app.activeAttach = a.path"
            >
              <div class="thumb" :class="`k-${a.kind}`">
                <img v-if="thumbs[a.rel]" :src="thumbs[a.rel]" :alt="a.name" />
                <span v-else class="file-type-ic" v-html="fileIconSvg(a.name)"></span>
                <span v-if="thumbs[a.rel]" class="tbadge">{{ badge(a) }}</span>
                <span class="ubadge">未引用</span>
              </div>
              <div class="meta">
                <b>{{ a.name }}</b>
                <span>{{ metaOf(a) }}</span>
              </div>
            </div>
          </div>
        </section>

        <div v-if="fileNoHit" class="att-no-hit">
          {{ filter === "unused" ? "没有未引用附件" : "没有匹配的附件" }}
        </div>

        <div class="att-drop att-drop-bottom" @click="pickAndUpload">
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
          <span v-else class="file-type-ic" v-html="fileIconSvg(activeAttachment.name)"></span>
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
          <button
            class="primary"
            :disabled="!activeTab"
            title="插到当前文档光标处；编辑器不在时接到文末"
            @click="insertToDoc"
          >
            <Icon name="clip" size="sm" />
            <b>插入当前文档</b>
            <span>{{ activeTab ? `《${activeTab.title}》` : "先打开一篇文档" }}</span>
          </button>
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
            附件以 <b style="font-family: var(--mono)">&lt;id&gt;</b> 为名存放在数据文件夹的
            <b style="font-family: var(--mono)">attachments/年/月/日</b> 下，库里只存路径；正文里图片写
            <b style="font-family: var(--mono)">![说明](docimg://@id)</b>，其他文件写
            <b style="font-family: var(--mono)">[文件名](docimg://@id)</b>。图片按图片显示，其他文件显示成附件卡片。移动或改名都不会断链；删除文档时，只被它引用的附件会被一并清掉。
          </span>
        </div>
      </div>
      <div v-else class="bd" style="display: grid; place-content: center; color: var(--text-3); font-size: 11.5px; text-align: center">
        选一个附件查看详情
      </div>
    </div>
  </div>
</template>
