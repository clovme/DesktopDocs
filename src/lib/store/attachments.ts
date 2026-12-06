import * as api from "../api";
import * as el from "../editor";
import type { Attachment } from "../types";
import { app, activeTab, toast } from "./base";
import { markDirty, saveActive } from "./docs";

/* ------------------------------- 附件 ------------------------------- */

export async function refreshAttachments() {
  app.attachments = await api.listAttachments();
  const out: Record<string, number> = {};
  for (const a of app.attachments) {
    const n = a.refs ?? 0;
    out[a.id || a.rel] = n;
  }
  app.attachRefs = out;
}

/**
 * 后台线程算完引用数后推过来：更新计数，附件面板据此标「未引用」
 * 载荷是 [附件 id, 被多少篇文档引用] 的数组
 */
export function applyAttachmentRefs(pairs: [string, number][]) {
  if (!pairs?.length) return;
  const out = { ...app.attachRefs };
  for (const [id, n] of pairs) out[id] = n;
  app.attachRefs = out;
  app.attachments = app.attachments.map((a) => {
    const n = a.id ? out[a.id] : out[a.rel];
    return typeof n === "number" && n !== a.refs ? { ...a, refs: n } : a;
  });
}

export async function uploadAttachments() {
  const files = await api.pickFiles();
  if (!files.length) return;
  const added = await api.importAttachments(files);
  await refreshAttachments();
  if (added.length) app.activeAttach = added[0].path;
  toast(`已导入 ${added.length} 个附件`);
}

export function attachmentMarkdown(a: Attachment, alt = "") {
  if (a.kind === "image") return `![${alt || a.name}](${a.rel})`;
  return `[${a.name}](${a.rel})`;
}

/**
 * 从附件库把附件插进当前文档。
 * 编辑器在场时接光标；附件库单独占一屏时编辑器已卸载，就接到正文末尾。
 */
export async function insertAttachmentIntoActiveDoc(a: Attachment): Promise<boolean> {
  const tab = activeTab.value;
  if (!tab) {
    toast("先打开一篇文档");
    return false;
  }
  const id = a.id ?? "";
  if (!id) {
    toast("这个附件没有 id，无法插入");
    return false;
  }
  if (el.hasEditor()) {
    const ok =
      a.kind === "image"
        ? el.insertImage(api.attachmentUrl(id), a.name)
        : el.insertAttachmentBlock(id, a.name);
    if (!ok) {
      toast("插入失败：编辑器未就绪");
      return false;
    }
    toast(`已插入：${a.name}`);
    return true;
  }

  const md = attachmentMarkdown(a);
  const body = `${tab.content.replace(/\s*$/, "")}${tab.content.trim() ? "\n\n" : ""}${md}\n`;
  markDirty(tab.path, body);
  if (!(await saveActive(true))) return false;
  toast(`已插入到《${tab.title}》`);
  return true;
}

/** 在光标处插入 markdown 片段（编辑器就绪后生效） */
export function insertIntoDoc(text: string) {
  if (!el.insertText(text)) toast("先切到编辑模式再插入");
}
