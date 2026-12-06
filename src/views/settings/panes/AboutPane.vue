<script setup lang="ts">
import { onMounted, ref } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import Icon from "../../../components/Icon.vue";
import { app, refreshGit, toast } from "../../../lib/store";
import { revealPath } from "../../../lib/api";
import { copyText } from "../../../lib/clipboard";
import { APP_NAME } from "../../../lib/brand";
import { fontLibrary } from "../../../lib/fonts";
import { formatGitTime as fmtGitTime, formatSize as fmtSize } from "../format";
import { gitStateText, gitStateWarn } from "../useGitState";
import { ensureFonts, openFontsDir } from "../useFonts";

const appVersion = ref("0.1.0");

async function revealVault() {
  if (!app.settings.vaultPath) return toast("还没有打开文档库");
  await revealPath(app.settings.vaultPath).catch(() => toast("打不开这个文件夹"));
}

/** 反馈问题时贴这段就够，不夹任何正文内容 */
async function copyDiag() {
  const lines = [
    `文档笔记 v${appVersion.value}（${app.secure ? "加密版" : "开发版"}）`,
    `平台：${navigator.userAgent.match(/Windows NT [0-9.]+/)?.[0] || "Windows"}`,
    `文档库：${app.settings.vaultPath || "（未打开）"}`,
    `规模：${app.stats.docs} 篇文档 / ${app.stats.attachments} 个附件 / ${fmtSize(app.stats.size)}`,
    `保护：数据库${app.secure ? "已加密" : "未加密"}，访问密码${app.hasKey ? "已设" : "未设"}，密保${app.hasRecovery ? "已设" : "未设"}`,
    app.settings.gitEnabled
      ? `备份：已启用，${app.git.snapshots} 个快照，最近 ${app.git.latestTag || "无"}，远端 ${app.settings.gitRemote || "未配置"}`
      : "备份：未启用",
  ];
  const ok = await copyText(lines.join("\n"));
  toast(ok ? "版本信息已复制" : "复制失败，可以手动截图");
}

onMounted(async () => {
  appVersion.value = await getVersion().catch(() => "0.1.0");
  await ensureFonts();
  await refreshGit();
});
</script>

<template>
  <div class="hd">
    <h2>关于</h2>
    <p>本地优先的写作工具：文档在自己电脑的一个文件夹里，明文结构、可选加密、可选 Git 备份，哪天不用了直接拿文件夹走人。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t"><b>{{ APP_NAME }}</b><span class="tag">v{{ appVersion }}</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>技术栈</b><span>Tauri 2 · Rust · Vue 3 · TypeScript · Vite · Milkdown / ProseMirror · SQLite</span></div>
          <div class="ctl"><button class="btn" @click="copyDiag">复制版本信息</button></div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          单文件安装、无账号、无云服务。所有文档都留在自己的文件夹里，备份只发生在你自己的 Git 远端之间。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>怎么用</b><span class="tag">四步就能写起来</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>建文档</b><span>左侧目录树右键「新建文档」；电脑里现成的 <code>.md</code> 用 Ctrl+Shift+O 导入，原文件会被收进库里。</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>写正文</b><span>Markdown 所见即所得：标题、列表、表格、代码块都能直接敲；默认停笔两秒自动保存，Ctrl+S 立刻存一次。</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>插图和附件</b><span>截图直接粘贴进正文，图片自动进附件库、正文只留引用；同一张图在多篇文档里引用不会重复占空间，没人引用的会标灰。</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>找东西</b><span>Ctrl+K 命令面板搜文档和标签，右侧属性栏还能加标签、打星标，按标签筛出同一类笔记。</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>带走</b><span>单篇可以导出成 <code>.md</code>、单文件 HTML 或 PDF；整库能在「存储与数据」里一键导出成普通 Markdown 加附件。想跨机器备份或换机器就接一个自己的 Git 远端，不用它也能一直单机写。</span></div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          键位都在「快捷键」页里，那里改起来更直观。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>当前文档库</b>
        <span class="tag">{{ app.stats.docs }} 篇 · {{ app.stats.attachments }} 个附件</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>文件夹</b>
            <span>{{ app.settings.vaultPath || "还没有打开文档库" }}</span>
          </div>
          <div class="ctl">
            <button class="btn" :disabled="!app.settings.vaultPath" @click="revealVault">打开文件夹</button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>占用</b>
            <span>{{ fmtSize(app.stats.size) }} · 正文、附件、索引与缓存都算在里面{{ app.stats.drafts ? `，另有 ${app.stats.drafts} 份未保存草稿` : "" }}</span>
          </div>
          <div class="ctl"><span class="chip">本地</span></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>保护</b><span>数据库加密、入口密码、密保问题三件事，互不影响。</span></div>
          <div class="ctl">
            <span class="chip" :class="{ ok: app.secure }">库{{ app.secure ? "已加密" : "未加密" }}</span>
            <span class="chip" :class="{ ok: app.hasKey }">访问密码{{ app.hasKey ? "已设" : "未设" }}</span>
            <span class="chip" :class="{ ok: app.hasRecovery }">密保{{ app.hasRecovery ? "已设" : "未设" }}</span>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>备份</b>
        <span class="tag">{{ app.settings.gitEnabled ? (app.git.isRepo ? "已启用" : "仓库异常") : "未启用" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>远端</b>
            <span>{{ app.settings.gitRemote || "还没配远端仓库，现在只在本地存" }}</span>
          </div>
          <div class="ctl"><span class="chip">{{ app.git.latestTag || "还没有快照" }}</span></div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>快照</b>
            <span>{{ app.git.snapshots }} 个，只保留最近 {{ app.settings.gitKeepSnapshots || 30 }} 个（0 = 不清理）</span>
          </div>
          <div class="ctl"><span class="chip" :class="{ warn: gitStateWarn }">{{ gitStateText }}</span></div>
        </div>
        <div class="set-row">
          <div class="txt">
            <b>上次备份</b>
            <span>{{ app.git.lastMsg || (app.git.lastAt ? "备份完成，没有需要报告的事" : "还没跑过备份") }}</span>
          </div>
          <div class="ctl">
            <span class="chip" :class="{ warn: !app.git.lastOk }">{{ fmtGitTime(app.git.lastAt) }}</span>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>字体与许可</b><span class="tag">{{ fontLibrary.length }} 个字体族</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>随包分发</b><span>思源黑体、思源宋体、霞鹜文楷、JetBrains Mono、鸿蒙黑体、Ubuntu、Ubuntu Mono。</span></div>
          <div class="ctl"><button class="btn" @click="openFontsDir">打开字体目录</button></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>用本机的</b><span>微软雅黑（Microsoft YaHei UI）、宋体、楷体、Consolas 不进安装包，直接用这台电脑系统里装的那份。</span></div>
          <div class="ctl"><span class="chip">系统字体</span></div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          思源黑体 / 思源宋体 / 霞鹜文楷 / JetBrains Mono 为 SIL Open Font License 1.1；鸿蒙黑体按 HarmonyOS 字体许可原样分发；Ubuntu 与 Ubuntu Mono 为 Ubuntu Font Licence。许可全文都在字体目录里。
        </div>
      </div>
    </div>
  </div>
</template>
