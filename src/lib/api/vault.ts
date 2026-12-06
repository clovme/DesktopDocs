import { invoke } from "@tauri-apps/api/core";
import type { DataDirs, TreeNode, VaultProbe } from "../types";
import { isTauri } from "./base";
import { buildTree, mem } from "./demo";

export async function initVault(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("open_vault", { path });
}

/** 这个文件夹还在不在（用来发现数据文件夹被删 / 移动） */
export async function pathExists(path: string): Promise<boolean> {
  if (!isTauri) return true;
  return invoke<boolean>("path_exists", { path });
}

export async function scanTree(): Promise<TreeNode> {
  if (!isTauri) return buildTree();
  return invoke<TreeNode>("scan_tree");
}

export async function vaultStats(): Promise<{
  docs: number;
  size: number;
  attachments: number;
  drafts: number;
}> {
  if (!isTauri) {
    return {
      docs: Object.keys(mem.files).length,
      size: Object.values(mem.files).reduce((a, b) => a + b.length, 0) + 62 * 1024 * 1024,
      attachments: mem.attach.length,
      drafts: 0,
    };
  }
  return invoke("vault_stats");
}

/** 推荐的默认文档库位置（用户文档目录下的 DesktopDocs） */
export async function defaultVault(): Promise<string> {
  if (!isTauri) return "D:\\Docs\\Data";
  return invoke<string>("default_vault_path");
}

/** 数据文件夹固定放在用户文档下的 DesktopDocs */
export async function dataDirs(): Promise<DataDirs> {
  if (!isTauri) return { documents: "D:\\Docs\\DesktopDocs" };
  return invoke<DataDirs>("data_dirs");
}

/** 把根目录建好（只建根目录，里面若克隆必须是空的） */
export async function prepareDataDir(): Promise<string> {
  if (!isTauri) return "D:\\Docs\\DesktopDocs";
  return invoke<string>("prepare_data_dir", { location: "documents" });
}

/** 看一眼数据文件夹里的库：没有 / 明文 / 密文 / 读不出头，全靠文件头判断 */
export async function vaultProbe(path?: string): Promise<VaultProbe> {
  if (!isTauri)
    return { path: "D:\\Docs\\Data", hasDb: true, dbState: "plain", sqlcipher: false };
  return invoke<VaultProbe>("vault_probe", { path: path ?? null });
}
