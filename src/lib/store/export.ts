import { ref } from "vue";
import * as api from "../api";
import { renderMermaidForExport } from "../mermaid";
import { app, activeTab, toast } from "./base";
import { currentFolder, openDoc, parentOf, saveActive, saveAll, titleOf } from "./docs";
import { refreshTree } from "./tree";

/* ------------------------------- 导出为 Markdown ------------------------------- */

/** 把整库解密导出成普通 Markdown（正文 .md + 附件按扩展名落盘） */
export async function exportToFolder(dest: string) {
  await saveAll();
  const r = await api.exportDocs(dest);
  toast(`已导出 ${r.docs} 篇文档、${r.files} 个附件`);
}

/** 文件/文件夹名里去不掉的字符 */
function safeFileName(name: string) {
  return name.replace(/[\\/:*?"<>|\r\n]/g, "_").trim() || "file";
}

/** 把指定文档导出为 .md 文件到用户选的位置，图片落到同级 assets/（库里原件不动） */
export async function exportDoc(path?: string) {
  const t = path && path !== activeTab.value?.path ? null : activeTab.value;
  const target = path ?? t?.path;
  if (!target) {
    toast("先打开一篇文档");
    return;
  }
  const tab = app.tabs.find((x) => x.path === target);
  if (tab?.dirty && app.active === target) await saveActive(true);
  const name = safeFileName((tab?.title || titleOf(target)).replace(/\.md$/i, ""));
  const dest = await api.pickSaveMarkdown(name);
  if (!dest) return;

  const sep = dest.includes("\\") ? "\\" : "/";
  const folder = dest.slice(0, dest.lastIndexOf(sep));
  let content = tab?.content ?? (await api.readDoc(target));

  // 正文里的 docimg://@<id> 换成 assets/<文件名>，图片真正落到磁盘上
  const ids = Array.from(new Set(Array.from(content.matchAll(/docimg:\/\/@([0-9A-Za-z_-]+)/g), (m) => m[1])));
  const outDir = `${folder}${sep}assets`;
  const map = new Map<string, string>();
  for (const id of ids) {
    const att = app.attachments.find((a) => a.id === id);
    const fileName = safeFileName(att?.name || `${id}.png`);
    try {
      await api.writeAttachmentFile(id, `${outDir}${sep}${fileName}`);
      map.set(id, `assets/${encodeURI(fileName)}`);
    } catch {
      toast(`图片 ${fileName} 导出失败`);
    }
  }
  if (map.size) {
    content = content.replace(/docimg:\/\/@([0-9A-Za-z_-]+)/g, (all, id: string) => map.get(id) ?? all);
  }

  await api.writeTextFile(dest, content);
  toast(map.size ? `已导出 Markdown 与 ${map.size} 张图片` : "已导出 Markdown");
}

/** 把一个文件夹连同子目录、正文、引用到的附件一起导出；库里原件不动 */
export async function exportFolder(path: string) {
  const name = path.split("/").pop() || "文件夹";
  const dest = await api.pickFolder(`导出「${name}」到哪个文件夹`);
  if (!dest) return;

  // 导出读的是数据库里的正文，先把还没落盘的编辑写回去
  try {
    if (app.active && app.tabs.some((t) => t.path === app.active && t.dirty)) {
      await saveActive(true);
    }
    for (const t of app.tabs) {
      if (!t.dirty || t.path === app.active) continue;
      await api.writeDoc(t.path, t.content);
      t.dirty = false;
    }
  } catch (e) {
    toast(`导出前保存失败：${e instanceof Error ? e.message : e}`);
    return;
  }

  try {
    const r = await api.exportFolder(path, dest);
    const extra = r.files ? `、${r.files} 个附件` : "";
    toast(r.docs ? `已导出「${name}」· ${r.docs} 篇文档${extra}` : `已导出空文件夹「${name}」`);
  } catch (e) {
    toast(`导出「${name}」失败：${e instanceof Error ? e.message : e}`);
  }
}

/** 当前（或指定）文档先落盘，再返回它可用的 path / title / 文件名 */
async function prepareExport(path?: string) {
  const target = path ?? activeTab.value?.path;
  if (!target) {
    toast("先打开一篇文档");
    return null;
  }
  const tab = app.tabs.find((x) => x.path === target);
  if (tab?.dirty) {
    // 导的是别的标签时也要先落盘，不然导出的还是上一次保存的内容
    if (app.active === target) await saveActive(true);
    else {
      await api.writeDoc(target, tab.content);
      tab.dirty = false;
    }
  }
  const title = tab?.title || titleOf(target);
  return { path: target, title, base: safeFileName(title.replace(/\.md$/i, "")) };
}

/** 正在进行的导出（后台线程跑，界面照常能用；进度条靠后端 export-progress 事件推） */
export const exportJob = ref<null | { kind: "html" | "pdf"; stage: string; pct: number }>(null);

/** 附件导入 / 另存 / 打开的后台任务（Rust 端在阻塞线程池里做，前端只显示进度） */
export const transferJob = ref<null | {
  kind: "import" | "save" | "open";
  stage: string;
  name: string;
  done: number;
  total: number;
}>(null);

let transferTimer: number | undefined;

export function applyAttachmentTransfer(p: {
  kind: string;
  stage: string;
  done: number;
  total: number;
  name: string;
}) {
  const total = Math.max(1, p.total);
  const done = Math.min(total, Math.max(0, p.done));
  const prev = transferJob.value;
  transferJob.value = {
    kind: (["import", "save", "open"].includes(p.kind) ? p.kind : "import") as "import" | "save" | "open",
    stage: p.stage || "处理中",
    name: p.name || prev?.name || "",
    done,
    total,
  };
  window.clearTimeout(transferTimer);
  if (done >= total) {
    transferTimer = window.setTimeout(() => {
      transferJob.value = null;
    }, 900);
  }
}

/** 导出为 HTML（单文件，图片内联，可直接发给人看） */
export async function exportDocAsHtml(path?: string) {
  if (exportJob.value) {
    toast("上一份还在导出，等它完成再导");
    return;
  }
  const doc = await prepareExport(path);
  if (!doc) return;
  const dest = await api.pickSaveRich(doc.base, "html");
  if (!dest) return;
  exportJob.value = { kind: "html", stage: "准备导出", pct: 2 };
  try {
    const md = await api.readDoc(doc.path);
    exportJob.value = { kind: "html", stage: "渲染图表", pct: 6 };
    const mermaid = await renderMermaidForExport(md);
    await api.exportDocHtml(doc.path, doc.title, dest, md, mermaid);
    toast("已导出 HTML，图片已内联");
  } catch (e) {
    toast(`导出 HTML 失败：${e}`);
  } finally {
    exportJob.value = null;
  }
}

/** 导出为 PDF（本机 Edge 无头打印，A4、无页眉页脚） */
export async function exportDocAsPdf(path?: string) {
  if (exportJob.value) {
    toast("上一份还在导出，等它完成再导");
    return;
  }
  const doc = await prepareExport(path);
  if (!doc) return;
  const dest = await api.pickSaveRich(doc.base, "pdf");
  if (!dest) return;
  exportJob.value = { kind: "pdf", stage: "准备导出", pct: 2 };
  try {
    const md = await api.readDoc(doc.path);
    exportJob.value = { kind: "pdf", stage: "渲染图表", pct: 6 };
    const mermaid = await renderMermaidForExport(md);
    await api.exportDocPdf(doc.path, doc.title, dest, md, mermaid);
    toast("已导出 PDF");
  } catch (e) {
    toast(`导出 PDF 失败：${e}`);
  } finally {
    exportJob.value = null;
  }
}

/** 把当前文档复制成同目录的副本并打开 */
export async function duplicateActive() {
  const t = activeTab.value;
  if (!t) {
    toast("先打开一篇文档");
    return;
  }
  const dir = parentOf(t.path);
  const base = titleOf(t.path);
  const path = await api.createDoc(dir, `${base} 副本.md`);
  await api.writeDoc(path, t.content);
  await refreshTree();
  await openDoc(path, true, "edit");
  toast("已复制为副本");
}

/** 从磁盘导入 Markdown 文件到指定文件夹（默认当前文件夹） */
export async function importDocs(folder?: string) {
  const files = await api.pickMarkdownFiles();
  if (!files.length) return;
  const dir = folder ?? currentFolder();
  const imported = await api.importDocs(files, dir);
  await refreshTree();
  if (imported[0]) await openDoc(imported[0], true, "edit");
  toast(imported.length > 1 ? `已导入 ${imported.length} 篇文档` : "已导入文档");
}
