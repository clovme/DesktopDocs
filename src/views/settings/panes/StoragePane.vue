<script setup lang="ts">
import Icon from "../../../components/Icon.vue";
import {
  app,
  exportDocAsHtml,
  exportDocAsPdf,
  exportToFolder,
  restartOnboarding,
  saveActive,
  toast,
} from "../../../lib/store";
import { openExternal, pickFolder } from "../../../lib/api";

/* ---------- 导出为 Markdown ---------- */

async function doExport() {
  const dest = await pickFolder("选择导出到哪个文件夹");
  if (!dest) return;
  await exportToFolder(dest);
  toast(`已导出到 ${dest}`);
}

async function openSub(path: string) {
  await openExternal(path);
}
</script>

<template>
  <div class="hd">
    <h2>存储与数据</h2>
    <p>库只存元数据；正文与附件都在数据文件夹里，按「库内 salt + 文件 id」派生的密钥加密。换数据库密码不用重写任何文件。</p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t"><b>数据文件夹</b><span class="tag">当前使用中</span></div>
      <div class="bd">
        <div class="path-box">
          <div class="p"><Icon name="folder" size="sm" /><span class="v">{{ app.settings.vaultPath || "未选择" }}</span></div>
          <button class="btn" @click="openSub('')"><Icon name="export" size="sm" />打开</button>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          数据文件夹固定在用户文档下的 DesktopDocs。换位置走「重新引导」，旧数据不会自动搬过去。
        </div>
        <div class="set-row">
          <div class="txt"><b>首次启动配置</b><span>重新走一遍「Git / 门锁 / 外观」引导，不会动已有数据。</span></div>
          <div class="ctl"><button class="btn" @click="restartOnboarding">重新引导</button></div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>库与文件</b>
        <span class="tag" :class="{ warn: !app.hasDbKey }">{{ app.hasDbKey ? "库已加密" : "明文库" }}</span>
      </div>
      <div class="bd">
        <div class="dir-row">
          <Icon name="disk" size="sm" />
          <span class="nm">library.db</span>
          <span class="ds">元数据：目录树、标题、标签、salt 与草稿（正文不在这里）</span>
          <span class="sz">{{ app.stats.drafts }} 草稿</span>
          <button class="btn" @click="openSub('.desktopdocs')">打开</button>
        </div>
        <div class="dir-row">
          <Icon name="folder" size="sm" />
          <span class="nm">documents/</span>
          <span class="ds">正文存储：&lt;文件夹&gt;/&lt;文档 id&gt;.dd，AES-256-GCM 密文</span>
          <span class="sz">{{ app.stats.docs }} 篇</span>
          <button class="btn" @click="openSub('documents')">打开</button>
        </div>
        <div class="dir-row">
          <Icon name="clip" size="sm" />
          <span class="nm">attachments/</span>
          <span class="ds">附件存储：与库内记录一一对应，同样加密</span>
          <span class="sz">{{ app.stats.attachments }} 个</span>
          <button class="btn" @click="openSub('attachments')">打开</button>
        </div>
        <div class="dir-row">
          <Icon name="clock" size="sm" />
          <span class="nm">.desktopdocs/cache/</span>
          <span class="ds">打开附件时导出的临时副本，可随时清空</span>
          <span class="sz">—</span>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t"><b>导出</b><span class="tag">解密导出</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>导出为 Markdown…</b><span>选一个文件夹：正文解密成 .md，附件解密成带扩展名的普通图片，图片链接自动改成相对路径。</span></div>
          <div class="ctl"><button class="btn" @click="doExport">选择目录…</button></div>
        </div>
        <div class="set-row">
          <div class="txt"><b>导出当前文档</b><span>HTML 是单文件，图片已内联，可以直接发给别人；PDF 按 A4 排版、无页眉页脚，用本机 Edge 打印。</span></div>
          <div class="ctl" style="display: flex; gap: 6px">
            <button class="btn" @click="exportDocAsHtml()">HTML</button>
            <button class="btn" @click="exportDocAsPdf()">PDF</button>
          </div>
        </div>
        <div class="set-row">
          <div class="txt"><b>保存全部</b><span>把所有未保存的改动写回文档库（并清掉草稿缓存）。</span></div>
          <div class="ctl"><button class="btn" @click="saveActive(false)">立即保存</button></div>
        </div>
      </div>
    </div>
  </div>
</template>
