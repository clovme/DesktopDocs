<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import Icon from "./Icon.vue";
import type { SearchHit, TreeNode } from "../lib/types";
import { searchDocs, rebuildSearchIndex } from "../lib/api";
import {
  app,
  exportDocAsHtml,
  exportDocAsPdf,
  lockNow,
  newDoc,
  newMindDoc,
  openDoc,
  openLocalMarkdown,
  openSettings,
  toast,
  toggleTheme,
} from "../lib/store";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ (e: "close"): void }>();

const q = ref("");
const idx = ref(0);
const input = ref<HTMLInputElement | null>(null);
const results = ref<SearchHit[]>([]);
const indexed = ref(0);
const totalDocs = ref(0);
const indexing = ref(false);
const indexEnabled = ref(true);
const tookMs = ref(0);
const searching = ref(false);
const searchError = ref("");
let searchTimer: number | undefined;
let searchSeq = 0;

interface Item {
  id: string;
  label: string;
  hint?: string;
  snippet?: string;
  tags?: string[];
  icon: string;
  kind: "doc" | "action";
  /** 分组标题只挂在每组第一项上 */
  head?: string;
  run: () => void | Promise<void>;
}

function flatten(n: TreeNode | null, out: TreeNode[] = []): TreeNode[] {
  if (!n) return out;
  for (const c of n.children) {
    if (c.isDir) flatten(c, out);
    else out.push(c);
  }
  return out;
}

const docs = computed(() => flatten(app.tree));

const actions = computed<Item[]>(() => [
  { id: "a-new", label: "新建文档", hint: "Ctrl N", icon: "plus", kind: "action", run: () => newDoc() },
  { id: "a-mind", label: "新建脑图", hint: "独立脑图文档", icon: "mindmap", kind: "action", run: () => newMindDoc() },
  { id: "a-md", label: "打开桌面上的 Markdown", hint: "Ctrl O · 新窗口编辑", icon: "fileAdd", kind: "action", run: () => openLocalMarkdown() },
  { id: "a-att", label: "打开附件库", hint: "Ctrl Shift A", icon: "clip", kind: "action", run: () => { app.view = "attachments"; } },
  { id: "a-set", label: "打开设置", hint: "Ctrl ,", icon: "settings", kind: "action", run: () => openSettings() },
  { id: "a-theme", label: "切换明暗主题", hint: "", icon: "moon", kind: "action", run: () => toggleTheme() },
  { id: "a-html", label: "当前文档导出 HTML", hint: "图片内联，单文件", icon: "export", kind: "action", run: () => exportDocAsHtml() },
  { id: "a-pdf", label: "当前文档导出 PDF", hint: "A4 排版", icon: "export", kind: "action", run: () => exportDocAsPdf() },
  { id: "a-index", label: "重建全文索引", hint: indexEnabled.value ? `${indexed.value} 篇` : "索引已关闭", icon: "refresh", kind: "action", run: reindex },
  { id: "a-lock", label: "锁定文档库", hint: "", icon: "lock", kind: "action", run: () => lockNow() },
]);

async function reindex() {
  toast("正在转入后台重建…");
  try {
    const total = await rebuildSearchIndex();
    indexed.value = 0;
    totalDocs.value = total;
    indexing.value = true;
    toast(`索引已清空，后台开始重建 · ${total} 篇`);
  } catch (e) {
    toast("重建索引失败：" + String(e instanceof Error ? e.message : e));
  }
}

const items = computed<Item[]>(() => {
  const k = q.value.trim().toLowerCase();
  let docItems: Item[];
  if (k) {
    docItems = results.value.map((d) => ({
      id: d.path,
      label: d.title || d.name.replace(/\.md$/i, ""),
      hint: d.folder || "根目录",
      snippet: d.snippet,
      tags: d.tags,
      icon: "file",
      kind: "doc",
      run: () => openDoc(d.path),
    }));
  } else {
    docItems = docs.value.slice(0, 8).map((d) => ({
      id: d.path,
      label: d.name.replace(/\.md$/i, ""),
      hint: d.path.replace(/\.md$/i, ""),
      icon: "file",
      kind: "doc",
      run: () => openDoc(d.path),
    }));
  }
  const actItems = actions.value.filter((a) => !k || a.label.toLowerCase().includes(k));
  if (docItems.length) docItems[0] = { ...docItems[0], head: k ? `正文命中 · ${docItems.length}` : "最近文档" };
  if (actItems.length) actItems[0] = { ...actItems[0], head: "命令" };
  return [...docItems, ...actItems];
});

function scheduleSearch() {
  window.clearTimeout(searchTimer);
  const k = q.value.trim();
  if (!k) {
    searchSeq += 1;
    searching.value = false;
    searchError.value = "";
    results.value = [];
    tookMs.value = 0;
    return;
  }
  const seq = ++searchSeq;
  searching.value = true;
  searchError.value = "";
  searchTimer = window.setTimeout(async () => {
    try {
      const r = await searchDocs(k, 24);
      if (seq !== searchSeq) return;
      results.value = r.hits;
      indexed.value = r.indexed;
      totalDocs.value = r.total;
      indexing.value = r.indexing;
      indexEnabled.value = r.enabled;
      tookMs.value = r.tookMs;
    } catch (e) {
      if (seq !== searchSeq) return;
      results.value = [];
      searchError.value = "检索失败：" + String(e instanceof Error ? e.message : e);
    } finally {
      if (seq === searchSeq) searching.value = false;
    }
  }, 160);
}

watch(q, scheduleSearch);

watch(
  () => props.open,
  async (v) => {
    if (v) {
      window.clearTimeout(searchTimer);
      searchSeq += 1;
      searching.value = false;
      q.value = "";
      results.value = [];
      idx.value = 0;
      searchError.value = "";
      tookMs.value = 0;
      await nextTick();
      input.value?.focus();
      try {
        const r = await searchDocs("", 0);
        indexed.value = r.indexed;
        totalDocs.value = r.total;
        indexing.value = r.indexing;
        indexEnabled.value = r.enabled;
      } catch {
        /* 索引统计失败不影响搜索 */
      }
    }
  }
);

watch(items, () => (idx.value = 0));

function run(it?: Item) {
  const target = it ?? items.value[idx.value];
  if (!target) return;
  void target.run();
  emit("close");
}

function onKey(e: KeyboardEvent) {
  if (e.key === "Escape") {
    emit("close");
    return;
  }
  if (e.key === "ArrowDown") {
    e.preventDefault();
    idx.value = Math.min(idx.value + 1, items.value.length - 1);
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    idx.value = Math.max(idx.value - 1, 0);
  } else if (e.key === "Enter") {
    e.preventDefault();
    run();
  }
}

onMounted(() => input.value?.focus());
onBeforeUnmount(() => window.clearTimeout(searchTimer));
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="overlay" @click.self="emit('close')">
      <div class="palette fade-up">
        <div class="palette-input">
          <Icon name="search" size="sm" />
          <input
            ref="input"
            v-model="q"
            placeholder="搜索标题、标签或正文…"
            @keydown="onKey"
          />
          <span v-if="searching" class="palette-spin">索引中</span>
          <span v-else class="kbd">Esc</span>
        </div>
        <div class="palette-list">
          <template v-for="(it, i) in items" :key="it.id">
            <div v-if="it.head" class="palette-head">{{ it.head }}</div>
            <button
              class="palette-item"
              :class="{ on: i === idx, doc: it.kind === 'doc' }"
              @mouseenter="idx = i"
              @click="run(it)"
            >
              <Icon :name="it.icon" size="sm" />
              <div class="pi-body">
                <div class="pi-top">
                  <span class="t">{{ it.label }}</span>
                  <span v-if="it.hint" class="h">{{ it.hint }}</span>
                </div>
                <span v-if="it.snippet" class="snip">{{ it.snippet }}</span>
                <span v-if="it.tags && it.tags.length" class="hit-tags">
                  <span v-for="t in it.tags.slice(0, 4)" :key="t" class="hit-tag">#{{ t }}</span>
                </span>
              </div>
            </button>
          </template>
          <div v-if="!items.length" class="palette-empty">
            {{ searching ? "正在翻全文索引…" : searchError || "没有匹配的内容" }}
          </div>
        </div>
        <div class="palette-foot">
          <span v-if="searchError" class="err">{{ searchError }}</span>
          <span v-else-if="!indexEnabled">全文索引已关闭 · 在设置 → 索引里打开</span>
          <span v-else-if="indexing">后台建索引 · {{ indexed }}/{{ totalDocs }} 篇</span>
          <span v-else>全文索引 · {{ indexed }} 篇<template v-if="tookMs"> · {{ tookMs }} ms</template></span>
          <span class="foot-keys"><span class="kbd">↑</span><span class="kbd">↓</span> 选择</span>
          <span><span class="kbd">Enter</span> 打开</span>
        </div>
      </div>
    </div>
  </Teleport>
</template>
