import * as api from "../api";
import type { TreeNode } from "../types";
import { app, toast } from "./base";
import { saveAll, titleOf, updateOutline } from "./docs";
import { clearMemoryDbPassword, enterVault, refreshKeyState } from "./security";

/* ------------------------------- 目录树 ------------------------------- */

/** 判断一个标签是不是被删掉的路径本身，或它下面的文档 */
function tabUnder(tabPath: string, path: string) {
  return tabPath === path || tabPath.startsWith(`${path}/`);
}

/** 删掉某个文档 / 文件夹后，顺手把它们占着的标签也关掉，并选一个还活着的邻居 */
export function closeTabsForPaths(paths: string[]) {
  if (!paths.length) return;
  const doomed = (p: string) => paths.some((x) => tabUnder(p, x));
  if (!app.tabs.some((t) => doomed(t.path))) return;
  const oldActive = app.active;
  const oldIdx = app.tabs.findIndex((t) => t.path === oldActive);
  const kept = app.tabs.filter((t) => !doomed(t.path));
  app.tabs = kept;
  if (doomed(oldActive)) {
    const next = kept[Math.min(Math.max(oldIdx, 0), kept.length - 1)];
    app.active = next?.path ?? "";
    updateOutline(next?.content ?? "");
  }
}

/** 目录树刷新后，把磁盘上已经不存在的文档标签清掉（外部删除也管） */
function pruneTabsToTree() {
  const root = app.tree;
  if (!root) return;
  const alive = new Set<string>();
  const walk = (n: TreeNode) => {
    if (n.isDir) n.children.forEach(walk);
    else alive.add(n.path);
  };
  walk(root);
  const missing = app.tabs.filter((t) => !alive.has(t.path)).map((t) => t.path);
  if (missing.length) closeTabsForPaths(missing);
}

/** 文件夹改名 / 移动时，把标签里记录的旧路径一起换掉，别让它们变成孤儿 */
export function remapTabPaths(oldPath: string, newPath: string) {
  const remap = (p: string) =>
    p === oldPath ? newPath : p.startsWith(`${oldPath}/`) ? `${newPath}${p.slice(oldPath.length)}` : p;
  for (const t of app.tabs) {
    const next = remap(t.path);
    if (next !== t.path) {
      t.path = next;
      t.title = titleOf(next);
    }
  }
  if (tabUnder(app.active, oldPath)) app.active = remap(app.active);
  if (tabUnder(app.selected, oldPath)) app.selected = remap(app.selected);
}

export async function refreshTree() {
  app.tree = await api.scanTree();
  pruneTabsToTree();
}

export async function chooseVault() {
  const dir = await api.pickFolder();
  if (!dir) return;
  await switchVault(dir);
}

/** 换文件夹后的公共收尾：存设置、清界面、清内存里的数据库密码 */
async function applyVaultPath(dir: string) {
  app.settings.vaultPath = dir;
  app.settings.recentVaults = [dir, ...app.settings.recentVaults.filter((v) => v !== dir)].slice(0, 5);
  app.settings.lastDoc = "";
  await api.saveSettings(app.settings);
  app.tabs = [];
  app.active = "";
  app.selected = "";
  app.outline = [];
  app.activeAttach = "";
  app.tree = null;
  app.mode = "read";
  app.dbReady = false;
  clearMemoryDbPassword();
  app.credSaved = false;
  app.blocked = "";
  // 换库：让后端把当前库切到新目录（密文库它不会去开，等前端按状态处理）
  await api.initVault(dir);
  // 再看文件头，判断这个文件夹里的库是什么状态
  const probe = await api.vaultProbe(dir).catch(() => null);
  if (probe) {
    app.secure = probe.sqlcipher;
    app.dbState = probe.dbState as any;
    app.hasDbKey = probe.dbState === "encrypted";
  }
}

/** 切换文档库：保存未保存改动，清空标签页，再按目标库的状态决定怎么进 */
export async function switchVault(path: string) {
  if (!path || path === app.settings.vaultPath) return;
  await saveAll();
  await applyVaultPath(path);
  await refreshKeyState();

  // 新目录（还没有库文件）：走一遍引导流程
  if (app.dbState === "none") {
    app.settings.onboarded = false;
    await api.saveSettings(app.settings);
    app.view = "welcome";
    toast("这是个新文件夹，先走一遍引导");
    return;
  }

  await enterVault();
  if (app.dbState === "encrypted" && app.view === "lock") {
    toast("已切换文档库 · 这个库是加密的，先输数据库密码");
  } else if (app.dbState === "plain") {
    toast("这个库还是明文，必须先加密才能使用");
  } else if (app.view === "workspace") {
    toast("已切换文档库");
  }
}

/** 在资源管理器中打开 documents 文件夹 */
export async function revealVault() {
  await api.openExternal("");
}
