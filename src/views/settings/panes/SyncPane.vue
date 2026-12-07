<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import Icon from "../../../components/Icon.vue";
import {
  app,
  askConfirm,
  purgeCloudBackups,
  refreshGit,
  saveGitRemote,
  snapshotNow,
  switchVault,
  toast,
} from "../../../lib/store";
import {
  gitRestoreSnapshot,
  gitSnapshots,
  openExternal,
  pickFolder,
  saveSettings,
} from "../../../lib/api";
import type { SnapshotInfo } from "../../../lib/types";
import { gitStateText, gitStateWarn } from "../useGitState";

const gitRemoteDraft = ref(app.settings.gitRemote);

const gitAutoCommit = computed({
  get: () => !!app.settings.gitAutoCommit,
  set: async (v: boolean) => {
    app.settings.gitAutoCommit = v;
    await saveSettings(app.settings);
    toast(v ? "会按间隔自动打快照" : "已关掉自动备份");
  },
});

const gitAutoPush = computed({
  get: () => !!app.settings.gitAutoPush,
  set: async (v: boolean) => {
    app.settings.gitAutoPush = v;
    await saveSettings(app.settings);
    toast(v ? "快照生成后会推到远端" : "只在本机打快照，不推送");
  },
});

const gitKeepSnapshots = computed({
  get: () => app.settings.gitKeepSnapshots ?? 30,
  set: async (v: number) => {
    app.settings.gitKeepSnapshots = Number(v);
    await saveSettings(app.settings);
    toast(Number(v) === 0 ? "不清理旧快照，仓库会一直变大" : `只保留最近 ${v} 个快照，旧的本地和远端一起删`);
  },
});

const gitSyncMinutes = computed({
  get: () => app.settings.gitSyncMinutes,
  set: async (v: number) => {
    app.settings.gitSyncMinutes = Number(v);
    await saveSettings(app.settings);
    toast(Number(v) === 0 ? "不自动推远端，只在手动点「立即备份」时推" : `每 ${v} 分钟把新快照推一次`);
  },
});

async function reloadGit() {
  await refreshGit();
}

/** 只清云端（本地快照与文件都不动） */
async function purgeCloud() {
  await purgeCloudBackups();
}

/** 连本机快照一起清（模板里直接传参会被当成事件对象，所以包一层） */
async function purgeAll() {
  await purgeCloudBackups(true);
}

async function applyRemote() {
  await saveGitRemote(gitRemoteDraft.value);
}

async function openSub(path: string) {
  await openExternal(path);
}

/* ------------------------------ 从快照恢复 ------------------------------ */

const snaps = ref<SnapshotInfo[]>([]);
const snapTag = ref("");
const snapBusy = ref(false);
const restoredPath = ref("");

/** 秒级时间戳 → 本地时间文本 */
function fmtTime(sec: number) {
  if (!sec) return "";
  const d = new Date(sec * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

async function loadSnapshots() {
  if (!app.git.installed) {
    snaps.value = [];
    return;
  }
  try {
    snaps.value = await gitSnapshots();
    // 之前选的快照没了就退回到最新的一个
    if (!snaps.value.some((s) => s.tag === snapTag.value)) {
      snapTag.value = snaps.value[0]?.tag ?? "";
    }
  } catch {
    snaps.value = [];
  }
}

/** 恢复到用户选的空文件夹：不碰当前正在用的数据文件夹 */
async function restoreSnapshot() {
  if (!snapTag.value) {
    toast("先选一个快照");
    return;
  }
  const dir = await pickFolder("选择恢复到的空文件夹");
  if (!dir) return;
  const ok = await askConfirm({
    title: "从快照恢复",
    message: `会把 ${snapTag.value} 完整恢复到：\n${dir}\n\n当前正在用的数据文件夹不会被改动；恢复完成后可以再一键切换过去。`,
    ok: "开始恢复",
  });
  if (!ok) return;
  snapBusy.value = true;
  try {
    restoredPath.value = await gitRestoreSnapshot(snapTag.value, dir);
    toast("恢复完成");
  } catch (e) {
    toast(`恢复失败：${e}`);
  } finally {
    snapBusy.value = false;
  }
}

/** 切换到刚恢复出来的文件夹（加密库会让你重新输数据库密码） */
async function goRestored() {
  const p = restoredPath.value;
  if (!p) return;
  restoredPath.value = "";
  await switchVault(p);
}

onMounted(() => {
  void refreshGit();
  void loadSnapshots();
});
</script>

<template>
  <div class="hd">
    <h2>备份</h2>
    <p>每次备份 = 一个孤儿提交 + 一个标签（<code>snap-时间</code>），不推进任何分支：没有版本、没有合并、也不会冲突。数据文件夹里全是密文，远端拿到手也没有钥匙。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t">
        <b>Git 仓库</b>
        <span class="tag">{{ app.settings.gitEnabled ? (app.git.isRepo ? "已连接" : "仓库异常") : "未启用" }}</span>
      </div>
      <div class="bd">
        <div class="path-box">
          <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ app.settings.vaultPath || "未选择数据文件夹" }}</span></div>
          <button class="btn" @click="openSub('')"><Icon name="export" size="sm" />打开</button>
          <button class="btn" @click="reloadGit"><Icon name="sync" size="sm" />刷新状态</button>
        </div>
        <div class="set-row">
          <div class="txt"><b>仓库地址</b><span>改地址只动远端配置，不会覆盖工作区里已有的文件。</span></div>
          <div class="ctl col">
            <input
              class="git-in"
              v-model="gitRemoteDraft"
              placeholder="https://github.com/clovme/docs.git"
              @keyup.enter="applyRemote"
            />
            <button class="btn" @click="applyRemote">保存</button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>环境</b><span>{{ app.git.installed ? app.git.version : "这台机器没检测到 git，备份用不了" }}</span></div>
          <div class="ctl"><span class="chip">快照模式</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>快照</b><span>每个快照都是一份独立、不可变的东西；远端不会因为多台机器写入而打架。</span></div>
          <div class="ctl">
            <span class="chip">{{ app.git.snapshots }} 个快照</span>
            <span class="chip">{{ app.git.latestTag || "还没有快照" }}</span>
            <span class="chip" :class="{ warn: gitStateWarn }">{{ gitStateText }}</span>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>立即备份</b><span>先在本机提交（清掉「未提交」计数），有变化才生成新快照；开了推送再推上去，内容没变就跳过。</span></div>
          <div class="ctl">
            <button class="btn" :disabled="app.git.busy" @click="snapshotNow"><Icon name="cloudSync" size="sm" />
              {{ app.git.busy ? "处理中…" : "立即备份" }}
            </button>
          </div>
        </div>
        <div v-if="!app.settings.gitEnabled" class="set-note">
          <Icon name="info" size="sm" />
          这个数据文件夹还没接 git。走一次「存储与数据 › 重新引导」就能选位置并克隆仓库。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>自动备份</b>
        <span class="tag">{{ app.settings.gitSyncMinutes ? `每 ${app.settings.gitSyncMinutes} 分钟` : "仅手动" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>自动提交</b><span>数据文件夹里有改动就先在本机提交一次（30 秒最多一次），不去碰网络；提交也顺便当作变化检测。</span></div>
          <div class="ctl"><button class="switch" :class="{ on: gitAutoCommit }" @click="gitAutoCommit = !gitAutoCommit"></button></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>推到远端</b><span>只推标签，不推分支；推之前不 fetch、不比对，永远不会有「被抢先」这回事。离线时会自动跳过，不会刷报错。</span></div>
          <div class="ctl"><button class="switch" :class="{ on: gitAutoPush }" @click="gitAutoPush = !gitAutoPush"></button></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>保留快照</b><span>超过这个数量就删最旧的：本地标签、远端标签一起删，再 gc 掉对象。0 = 不清理。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="gitKeepSnapshots">
              <option :value="10">保留 10 个</option>
              <option :value="20">保留 20 个</option>
              <option :value="30">保留 30 个</option>
              <option :value="50">保留 50 个</option>
              <option :value="0">不清理</option>
            </select>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>推送间隔</b><span>每到一个间隔点才看远端：有没推过的新快照就推一次，没有就跳过，不推空快照。</span></div>
          <div class="ctl">
            <select class="select" v-model.number="gitSyncMinutes">
              <option :value="0">仅手动</option>
              <option :value="5">每 5 分钟</option>
              <option :value="10">每 10 分钟</option>
              <option :value="30">每 30 分钟</option>
              <option :value="60">每 60 分钟</option>
              <option :value="180">每 3 小时</option>
            </select>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          {{ app.git.lastMsg || "还没有备份记录。改动会在下一个间隔点打成快照。" }}
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>从快照恢复</b>
        <span class="tag">{{ snaps.length ? `${snaps.length} 个可选` : "暂无快照" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>选一个快照</b>
            <span>恢复会把整份内容克隆到一个空文件夹：当前正在用的数据文件夹原样不动，确认内容没问题再切换过去。</span>
          </div>
          <div class="ctl col">
            <select class="select" v-model="snapTag" :disabled="snapBusy || !snaps.length">
              <option v-if="!snaps.length" value="">还没有快照</option>
              <option v-for="s in snaps" :key="s.tag" :value="s.tag">
                {{ s.tag }}{{ s.time ? ` · ${fmtTime(s.time)}` : "" }}
              </option>
            </select>
            <button class="btn" :disabled="snapBusy || !snaps.length" @click="restoreSnapshot">
              <Icon name="export" size="sm" />{{ snapBusy ? "恢复中…" : "恢复到空文件夹" }}
            </button>
            <button class="btn" :disabled="snapBusy" @click="loadSnapshots">
              <Icon name="sync" size="sm" />刷新快照
            </button>
          </div>
        </div>
        <div v-if="restoredPath" class="set-row">
          <div class="txt">
            <b>恢复完成</b>
            <span>{{ restoredPath }}</span>
          </div>
          <div class="ctl">
            <button class="btn" @click="goRestored"><Icon name="folder" size="sm" />切换到这个文件夹</button>
            <button class="btn" @click="openSub(restoredPath)"><Icon name="export" size="sm" />打开</button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          有远端时从远端拿快照，没有远端就从当前数据文件夹的本地标签恢复；恢复出来的加密库需要重新输数据库密码。
        </div>
      </div>
    </div>

    <div class="set-card danger-card">
      <div class="t">
        <b>清空云端备份</b>
        <span class="tag warn">只动云端</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>清空远端所有快照</b>
            <span>只删远端仓库里的 <code>snap-*</code> 标签：本机的文档、库和本地快照一个都不动。清完云端从零开始，下一次备份会把当前内容整份推上去，成为云端的第一份 —— 想从干净状态重测一遍就点它。</span>
          </div>
          <div class="ctl">
            <button
              class="btn danger"
              :disabled="app.git.busy || !app.git.isRepo || !app.git.remote"
              @click="purgeCloud"
            >
              <Icon name="trash" size="sm" />{{ app.git.busy ? "处理中…" : "清空云端备份" }}
            </button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>连本地快照一起清</b>
            <span>云端和本机的 <code>snap-*</code> 标签全删、提交历史归零，只留工作区里的文件与 <code>library.db</code>。下一次备份重新打一份完整的第一份 —— 想要「像个全新库」那样重测，就用这个。</span>
          </div>
          <div class="ctl">
            <button
              class="btn danger"
              :disabled="app.git.busy || !app.git.isRepo || !app.git.remote"
              @click="purgeAll"
            >
              <Icon name="trash" size="sm" />{{ app.git.busy ? "处理中…" : "清空全部快照" }}
            </button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          本地数据不受影响；删掉的云端快照找不回来。远端仓库还有别的机器在用的话，先想清楚。
        </div>
      </div>
    </div>
  </div>
</template>
