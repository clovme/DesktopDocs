import * as api from "../api";
import { copyText } from "../clipboard";
import { toStoreMd } from "../images";
import { MIND_EXT, isMindPath } from "../mindmap";
import type { TreeNode } from "../types";
import { app, activeTab, askConfirm, toast } from "./base";
import { remapTreeSortIndex } from "./settings";
import { closeTabsForPaths, refreshTree, remapTabPaths } from "./tree";
import { refreshAttachments } from "./attachments";

let saveTimer: number | undefined;
let draftTimer: number | undefined;

/* ------------------------------- 文档 ------------------------------- */

export function titleOf(path: string) {
  const name = path.split("/").pop() ?? path;
  // 脑图文档也在这里剥后缀，标题栏、标签页、侧栏都共用
  return name.replace(/\.(md|markdown|mindmap)$/i, "");
}

export function parentOf(path: string) {
  return path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
}

/** 当前选中的文件夹：若选中的是文件则取其父目录 */
export function currentFolder() {
  if (!app.selected) return "";
  const node = findNode(app.selected);
  if (node?.isDir) return node.path;
  return parentOf(app.selected);
}

export function findNode(path: string, n: TreeNode | null = app.tree): TreeNode | null {
  if (!n) return null;
  if (n.path === path) return n;
  for (const c of n.children) {
    const hit = findNode(path, c);
    if (hit) return hit;
  }
  return null;
}

export async function openDoc(path: string, focus = true, mode: "read" | "edit" = "read") {
  if (!app.tabs.some((t) => t.path === path)) {
    let content = "";
    let restored = false;
    try {
      content = await api.readDoc(path);
      // 有未保存的草稿就恢复，避免崩溃 / 误关丢字
      const draft = await api.draftGet(path).catch(() => null);
      if (draft && draft.content && draft.content !== content) {
        content = draft.content;
        restored = true;
      }
    } catch {
      content = "";
    }
    app.tabs.push({ path, title: titleOf(path), dirty: restored, content });
    if (restored) toast("已恢复未保存的草稿");
    // 「按使用频率排序」看的就是这个数：后端已经 +1，界面这份也跟着 +1，
    // 不然要到下次重载目录才反映出来
    const node = findNode(path);
    if (node && !node.isDir) node.opens = (node.opens ?? 0) + 1;
  }
  app.active = path;
  app.selected = path;
  app.mode = mode;
  app.settings.lastDoc = path;
  if (focus) app.view = "workspace";
  updateOutline(app.tabs.find((t) => t.path === path)?.content ?? "");
}

/** 切到某个已打开的标签：同步选中项、大纲、最近打开 */
export function selectTab(path: string) {
  const tab = app.tabs.find((t) => t.path === path);
  if (!tab) return;
  app.active = path;
  app.selected = path;
  app.settings.lastDoc = path;
  updateOutline(tab.content);
}

/** 关标签前先把没提交的正文落库，避免随手关掉丢字 */
async function persistTab(tab: { path: string; content: string; dirty: boolean }) {
  if (!tab.dirty) return;
  try {
    await api.writeDoc(tab.path, tab.content);
    await api.draftClear(tab.path).catch(() => {});
    tab.dirty = false;
  } catch {
    /* 存不上就留给下次 */
  }
}

export async function closeTab(path: string) {
  const i = app.tabs.findIndex((t) => t.path === path);
  if (i < 0) return;
  await persistTab(app.tabs[i]);
  const idx = app.tabs.findIndex((t) => t.path === path);
  if (idx < 0) return;
  app.tabs.splice(idx, 1);
  if (app.active === path) {
    const next = app.tabs[Math.max(0, idx - 1)];
    app.active = next?.path ?? "";
    updateOutline(next?.content ?? "");
  }
}

/** 关闭除当前标签之外的所有标签 */
export async function closeOtherTabs(path: string) {
  const keep = app.tabs.find((t) => t.path === path);
  if (!keep) return;
  await Promise.all(app.tabs.filter((t) => t !== keep).map(persistTab));
  app.tabs = [keep];
  app.active = keep.path;
  updateOutline(keep.content);
}

/** 关闭全部标签（回到空工作区） */
export async function closeAllTabs() {
  await Promise.all(app.tabs.map(persistTab));
  app.tabs = [];
  app.active = "";
  app.mode = "read";
  updateOutline("");
}

export function markDirty(path: string, content: string) {
  const tab = app.tabs.find((t) => t.path === path);
  if (!tab) return;
  // 编辑器里是 docimg://@id 的平台地址，落库统一还原成规范形式
  const canon = toStoreMd(content);
  tab.content = canon;
  tab.dirty = true;
  updateOutline(canon);
  // 先写草稿缓存（很快，防崩溃丢失），稍后再正式提交
  window.clearTimeout(draftTimer);
  draftTimer = window.setTimeout(() => {
    api.draftSave(path, canon).catch(() => {});
  }, 500);
  window.clearTimeout(saveTimer);
  // 0 = 关闭自动保存，只在 Ctrl+S / 切换文档时落库
  const sec = app.settings.autosaveSeconds ?? 2;
  if (sec > 0) saveTimer = window.setTimeout(() => saveActive(true), Math.max(500, sec * 1000));
}

export async function saveActive(silent = false): Promise<boolean> {
  const tab = activeTab.value;
  if (!tab || !tab.dirty) return true;
  app.saving = true;
  try {
    await api.writeDoc(tab.path, tab.content);
    await api.draftClear(tab.path).catch(() => {});
    tab.dirty = false;
    if (!silent) toast("已保存");
    return true;
  } catch (e) {
    console.error(e);
    toast("保存失败");
    return false;
  } finally {
    app.saving = false;
  }
}

export async function saveAll() {
  for (const t of app.tabs) {
    if (!t.dirty) continue;
    try {
      await api.writeDoc(t.path, t.content);
      await api.draftClear(t.path).catch(() => {});
      t.dirty = false;
    } catch {
      /* 留待用户手动保存 */
    }
  }
}

export async function newDoc(folder = currentFolder()) {
  const base = "未命名文档";
  let name = `${base}.md`;
  let i = 1;
  while (findNode(folder ? `${folder}/${name}` : name)) name = `${base} ${++i}.md`;
  const path = await api.createDoc(folder, name);
  await refreshTree();
  await openDoc(path, true, "edit");
  // 不发系统弹框：直接建出来，名字在侧栏里就地改成想要的
  app.renaming = path;
}

/** 新建脑图：文件名带 .mindmap，打开后走 MindMap 视图 */
export async function newMindDoc(folder = currentFolder()) {
  const base = "未命名脑图";
  let name = `${base}${MIND_EXT}`;
  let i = 1;
  while (findNode(folder ? `${folder}/${name}` : name)) name = `${base} ${++i}${MIND_EXT}`;
  const path = await api.createDoc(folder, name);
  await refreshTree();
  await openDoc(path, true, "edit");
  app.renaming = path;
}

export async function newFolder(folder = currentFolder()) {
  const base = "新建文件夹";
  let name = base;
  let i = 1;
  while (findNode(folder ? `${folder}/${name}` : name)) name = `${base} ${++i}`;
  const path = await api.createDir(folder, name);
  await refreshTree();
  // 新建的文件夹直接成为当前目录：接着「新建文档」「导入」都落在它里面，
  // 不用再点一下把它选中（侧栏那边也会把它展开并高亮）
  app.selected = path;
  // 同样不发弹框，直接进入改名状态
  app.renaming = path;
}

/** 进入行内改名状态（侧栏里那一行变成输入框） */
export function rename(path: string, _currentName?: string) {
  app.renaming = path;
}

export function cancelRename() {
  app.renaming = "";
}

/** 保存文档标签（属性页里增删） */
export async function saveDocTags(path: string, tags: string[]) {
  try {
    await api.setDocTags(path, tags);
    await refreshTree();
  } catch (e) {
    console.error(e);
    toast("标签保存失败");
  }
}

/** 加 / 取消星标 */
export async function toggleDocStar(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.starred;
  try {
    await api.setDocStar(path, next);
    await refreshTree();
  } catch (e) {
    console.error(e);
    toast("星标保存失败");
  }
}

/** 标记 / 取消「可被 API 调用」 */
export async function toggleDocApi(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.api;
  try {
    await api.setDocApi(path, next);
    await refreshTree();
    toast(next ? "已开放接口调用" : "已关闭接口调用");
  } catch (e) {
    console.error(e);
    toast("接口标记保存失败");
  }
}

/** 单篇：允不允许拷走正文（关掉时下载一并关掉，下载出来的也是正文） */
export async function toggleDocApiCopy(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.apiCopy;
  try {
    await api.setDocApiCopy(path, next);
    await refreshTree();
    toast(next ? "已允许拷贝正文" : "已关闭拷贝，同时关闭下载");
  } catch (e) {
    console.error(e);
    toast("拷贝设置保存失败");
  }
}

/** 单篇：允不允许下载原文件与附件（打开时顺手打开拷贝） */
export async function toggleDocApiDownload(path: string, on?: boolean) {
  const node = findNode(path);
  const next = on ?? !node?.apiDownload;
  try {
    await api.setDocApiDownload(path, next);
    await refreshTree();
    toast(next ? "已允许下载原文件与附件" : "已关闭下载，只能拷正文");
  } catch (e) {
    console.error(e);
    toast("下载设置保存失败");
  }
}

/** 行内改名提交；空名/同名就当成取消，扩展名自动补 */
export async function commitRename(path: string, raw: string) {
  const value = raw.trim();
  app.renaming = "";
  if (!value) return;
  const node = findNode(path);
  if (!node) return;
  const isDir = node.isDir;
  // 改名只补回原后缀：脑图还是脑图，Markdown 还是 Markdown
  const suffix = isDir ? "" : isMindPath(path) ? MIND_EXT : ".md";
  const name =
    isDir || /\.(md|markdown|mindmap)$/i.test(value) ? value : `${value}${suffix}`;
  if (name === node.name) return;
  try {
    const newPath = await api.renamePath(path, name);
    remapTabPaths(path, newPath);
    remapTreeSortIndex(path, newPath);
    await refreshTree();
  } catch (e) {
    toast(String(e).replace(/^Error: /, ""));
  }
}

export async function move(path: string, targetDir: string) {
  const newPath = await api.movePath(path, targetDir);
  remapTabPaths(path, newPath);
  // 换了父目录，旧的 sort 值不再有意义，丢掉让它排到新位置末尾
  remapTreeSortIndex(path, null);
  await refreshTree();
  toast("已移动");
}

export async function remove(path: string) {
  const node = findNode(path);
  const label = node?.isDir ? "文件夹" : "文档";
  const ok = await askConfirm({
    title: `删除${label}`,
    message: `「${node?.name ?? path}」删除后不可撤销，只被它引用的图片会一起删掉。`,
    ok: "删除",
    danger: true,
  });
  if (!ok) return;
  const gone = await api.deletePath(path);
  closeTabsForPaths([path]);
  app.selected = "";
  remapTreeSortIndex(path, null);
  await refreshTree();
  if (gone.length) {
    await refreshAttachments();
    toast(`已删除，并清掉 ${gone.length} 个不再被引用的附件`);
  } else {
    toast("已删除");
  }
}

/** 批量删除（一次确认） */
export async function removeMany(paths: string[]) {
  if (!paths.length) return;
  const ok = await askConfirm({
    title: `删除 ${paths.length} 项`,
    message: "文件夹会连同内部内容一起删除，只被它们引用的图片也会一起删掉。此操作不可撤销。",
    ok: "删除",
    danger: true,
  });
  if (!ok) return;
  let gone = 0;
  for (const p of paths) gone += (await api.deletePath(p)).length;
  closeTabsForPaths(paths);
  app.selected = "";
  for (const p of paths) remapTreeSortIndex(p, null);
  await refreshTree();
  if (gone) {
    await refreshAttachments();
    toast(`已删除 ${paths.length} 项，顺带清掉 ${gone} 个无人引用的附件`);
  } else {
    toast(`已删除 ${paths.length} 项`);
  }
}

/* ------------------------------- 大纲 / 统计 ------------------------------- */

export function updateOutline(md: string) {
  // 统一换行：从外部导入的 Markdown 常带 CRLF，不归一化会把行尾 \r 当成正文
  const lines = md.replace(/\r\n?/g, "\n").split("\n");
  const out: { level: number; text: string; id: string }[] = [];
  let inCode = false;
  lines.forEach((line, i) => {
    if (line.trim().startsWith("```")) inCode = !inCode;
    if (inCode) return;
    const m = /^(#{1,6})\s+(.*)$/.exec(line);
    if (m) {
      const text = m[2].replace(/[*`]/g, "").replace(/\s*#+\s*$/, "").trim();
      if (text) out.push({ level: m[1].length, text, id: `h-${i}` });
    }
  });
  app.outline = out;
}

export function docStats(md: string) {
  const plain = md
    .replace(/```[\s\S]*?```/g, "")
    .replace(/[#>*_`~\-\[\]()!]/g, " ")
    .replace(/https?:\/\/\S+/g, " ");
  const cjk = (plain.match(/\p{Script=Han}/gu) ?? []).length;
  const words = plain.split(/\s+/).filter((w) => w && !/\p{Script=Han}/u.test(w)).length;
  return { words: cjk + words, lines: md.split("\n").length };
}

/* ------------------------------- 其它文档操作 ------------------------------- */

/** 把当前文档正文复制到系统剪贴板 */
export async function copyDocText() {
  const t = activeTab.value;
  if (!t) {
    toast("先打开一篇文档");
    return;
  }
  const ok = await copyText(t.content);
  toast(ok ? `已复制全文 · ${t.content.length} 字符` : "复制失败：剪贴板不可用");
}
