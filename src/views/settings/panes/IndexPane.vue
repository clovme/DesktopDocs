<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import Icon from "../../../components/Icon.vue";
import { app, toast } from "../../../lib/store";
import {
  openExternal,
  rebuildSearchIndex,
  searchIndexStatus,
  setSearchIndexEnabled,
} from "../../../lib/api";
import type { SearchIndexStatus } from "../../../lib/types";
import { formatGitTime, formatSize } from "../format";

const idxState = ref<SearchIndexStatus | null>(null);
const idxError = ref("");
const idxBusy = ref(false);
let idxTimer: ReturnType<typeof setInterval> | null = null;

async function refreshIndexState() {
  try {
    idxState.value = await searchIndexStatus();
    idxError.value = "";
  } catch (err) {
    idxState.value = null;
    idxError.value = String(err);
  }
}

function startIndexPolling() {
  stopIndexPolling();
  void refreshIndexState();
  idxTimer = setInterval(() => void refreshIndexState(), 1000);
}

function stopIndexPolling() {
  if (idxTimer !== null) {
    clearInterval(idxTimer);
    idxTimer = null;
  }
}

const idxPercent = computed(() => {
  const st = idxState.value;
  if (!st || !st.total) return 0;
  return Math.min(100, Math.round((st.indexed / st.total) * 100));
});

const idxStateText = computed(() => {
  if (!app.settings.searchIndexEnabled) return "已关闭";
  if (idxError.value) return "读不到状态";
  const st = idxState.value;
  if (!st) return "正在读取…";
  if (st.building) return `正在建立 ${st.indexed}/${st.total}`;
  if (st.pending > 0) return `待补建 ${st.pending} 篇`;
  if (!st.total) return "还没有文档";
  if (!st.indexed) return "索引为空";
  if (st.indexed < st.total) return `部分完成 ${st.indexed}/${st.total}`;
  return "索引就绪";
});

const idxStateWarn = computed(() => {
  if (idxError.value) return true;
  const st = idxState.value;
  return !!st && st.total > 0 && st.indexed < st.total && !st.building && st.pending > 0;
});

async function toggleSearchIndex() {
  const next = !app.settings.searchIndexEnabled;
  try {
    await setSearchIndexEnabled(next);
    app.settings.searchIndexEnabled = next;
    await refreshIndexState();
    toast(
      next
        ? "全文索引已开启，后台会补齐还没建的文档"
        : "全文索引已关闭，搜索不再返回正文结果；已有索引文件保留",
    );
  } catch (err) {
    toast(String(err));
  }
}

async function rebuildIndex() {
  if (!app.settings.searchIndexEnabled) return toast("先打开全文索引");
  idxBusy.value = true;
  try {
    const total = await rebuildSearchIndex();
    toast(`索引已清空，后台开始重建 · ${total} 篇`);
    await refreshIndexState();
  } catch (err) {
    toast(String(err));
  } finally {
    idxBusy.value = false;
  }
}

async function openSub(path: string) {
  await openExternal(path);
}

onMounted(startIndexPolling);
onBeforeUnmount(stopIndexPolling);
</script>

<template>
  <div class="hd">
    <h2>索引</h2>
    <p>全文检索靠独立的倒排索引：标题、目录、标签和正文都会进去，但索引只是一份可重建的缓存，正文始终在 documents/ 里。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>全文索引</b>
        <span class="tag" :class="{ warn: idxStateWarn }">{{ idxStateText }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>启用全文索引</b>
            <span>关掉后不再建索引，Ctrl+K 搜正文直接返回空结果；已有索引文件留在磁盘上，重新打开只补建缺的部分。</span>
          </div>
          <div class="ctl">
            <button class="switch" :class="{ on: app.settings.searchIndexEnabled }" @click="toggleSearchIndex"></button>
          </div>
        </div>

        <div v-if="app.settings.searchIndexEnabled">
          <div v-if="idxState" class="usage-bar">
            <i :style="{ width: idxPercent + '%', background: 'var(--brand)' }"></i>
          </div>
          <div class="set-note" :class="{ 'warn-note': !!idxError }">
            <Icon name="info" size="sm" />
            <span v-if="idxError">读不到索引状态：{{ idxError }}</span>
            <span v-else-if="idxState?.building">
              正在建立 {{ idxState.indexed }} / {{ idxState.total }} 篇（{{ idxPercent }}%）。后台每轮最多处理 24 篇，写完自动停；不影响继续写作和保存。
            </span>
            <span v-else-if="idxState">
              已建 {{ idxState.indexed }} / {{ idxState.total }} 篇{{ idxState.pending ? `，还有 ${idxState.pending} 篇等后台补建` : "" }}{{ idxState.stale ? `，另有 ${idxState.stale} 条残留待清理` : "" }}。
            </span>
            <span v-else>正在读取索引状态…</span>
          </div>
        </div>

        <div class="set-row">
          <div class="txt">
            <b>重建索引</b>
            <span>清空现有索引，交给后台线程逐篇重建；命令立即返回，不会卡住界面。正文没变时指纹对得上，重建也会跳过。</span>
          </div>
          <div class="ctl">
            <button class="btn" :disabled="!app.settings.searchIndexEnabled || idxBusy || idxState?.building" @click="rebuildIndex">
              <Icon name="refresh" size="sm" />{{ idxBusy ? "处理中…" : "重建" }}
            </button>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>索引文件</b>
        <span class="tag">{{ idxState?.encrypted ? "SQLCipher 密文" : "未加密 / 无文件" }}</span>
      </div>
      <div class="bd">
        <div class="path-box">
          <div class="p">
            <Icon name="database" size="sm" />
            <span class="v">{{ idxState?.path || (app.settings.vaultPath ? app.settings.vaultPath + "\\.desktopdocs\\index\\search.db" : "还没有打开文档库") }}</span>
          </div>
          <button class="btn" @click="openSub('.desktopdocs/index')">打开目录</button>
        </div>
        <div class="set-row">
          <div class="txt"><b>大小</b><span>索引主文件加 WAL 的占用；文档多了会跟着长，但始终远小于正文和附件。</span></div>
          <div class="ctl"><span class="chip">{{ formatSize(idxState?.bytes || 0) }}</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>最后写入</b><span>后台对账每 500 ms 跑一次，只有真的要补建时才写文件。</span></div>
          <div class="ctl"><span class="chip">{{ formatGitTime((idxState?.updated || 0) * 1000) }}</span></div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>加密</b>
            <span v-if="idxState?.encrypted">整个 search.db 用 SQLCipher 加密，密钥单独存在主库 meta 里；主库设了密码时，这把钥匙也一起受保护。</span>
            <span v-else>当前索引文件不是密文。发布版会加密整个 search.db；开发构建不带 SQLCipher，索引保持明文。</span>
          </div>
          <div class="ctl">
            <span class="chip" :class="{ ok: idxState?.encrypted }">{{ idxState?.encrypted ? "已加密" : "明文" }}</span>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>随备份</b>
            <span>search.db 会跟着 Git 快照一起提交，恢复后不用重建；WAL 和 SHM 仍然不进仓库，靠 checkpoint 在备份前收干净。</span>
          </div>
          <div class="ctl">
            <span class="chip" :class="{ ok: app.settings.gitEnabled }">{{ app.settings.gitEnabled ? "随快照" : "未开备份" }}</span>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>其他</b><span class="tag">可重建缓存</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>索引了什么</b>
            <span>标题、目录、标签和正文。词项先按本库密钥做 HMAC-SHA256 再写进索引：中文逐字、英文 2–8 字符前缀，索引文件里看不到明文关键词。</span>
          </div>
          <div class="ctl"><span class="chip">标题 · 目录 · 标签 · 正文</span></div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          索引不是备份源：删掉或损坏都可以由后台按指纹重建。真正的正文在 <code>documents/</code>，备份也以那里和主库为准。
        </div>
      </div>
    </div>
  </div>
</template>
