import { invoke } from "@tauri-apps/api/core";
import type {
  GitInfo,
  GitRepoState,
  GitSyncInfo,
  SnapshotInfo,
  SnapshotOutcome,
} from "../types";
import { isTauri } from "./base";

/** 本机有没有装 git */
export async function gitProbe(): Promise<GitInfo> {
  if (!isTauri) return { installed: true, version: "git version 2.47.1 (演示)", exe: "C:\\Program Files\\Git\\cmd\\git.exe" };
  return invoke<GitInfo>("git_probe");
}

/** 一个数据文件夹作为仓库的当前状态 */
export async function gitRepoState(path?: string): Promise<GitRepoState> {
  if (!isTauri)
    return {
      isRepo: true,
      branch: "main",
      remote: "https://github.com/clovme/docs.git",
      dirty: 0,
      snapshots: 3,
      latestTag: "snap-20261129-2010",
      pushedTag: "snap-20261129-2010",
      commitSubject: "备份 · DESKTOP · 2026-11-29 20:10",
      commitTime: Date.now(),
    };
  return invoke<GitRepoState>("git_repo_state", { path: path ?? null });
}

/** 克隆远端仓库到指定位置（私有库由 git 自己弹登录窗） */
export async function gitClone(url: string, path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("git_clone", { url, path });
}

/** 立即备份：打一个快照（孤儿提交 + 标签），配了推送就推上去 */
export async function gitSnapshotNow(): Promise<SnapshotOutcome> {
  if (!isTauri)
    return { ok: true, skipped: false, tag: "snap-20261129-2010", files: 42, bytes: 1_234_567, pruned: 0, pushed: true, message: "演示模式：已生成快照" };
  return invoke<SnapshotOutcome>("git_snapshot_now");
}

/** 只改仓库地址 */
export async function gitRemoteSet(url: string): Promise<void> {
  if (!isTauri) return;
  await invoke("git_remote_set", { url });
}

/** 一键清空云端备份：只删远端 snap-* 标签，本地数据与本地快照不动；
 *  alsoLocal 时连本机快照一起删，下一次备份就是全新的第一份 */
export async function gitPurgeRemote(alsoLocal = false): Promise<{
  deleted: number;
  localDeleted: number;
  localLeft: number;
  message: string;
}> {
  if (!isTauri) return { deleted: 0, localDeleted: 0, localLeft: 0, message: "演示模式：没有可清的备份" };
  return invoke<{ deleted: number; localDeleted: number; localLeft: number; message: string }>("git_purge_remote", {
    alsoLocal,
  });
}

/** 最近一次自动备份的记录 */
export async function gitLastSync(): Promise<GitSyncInfo | null> {
  if (!isTauri) return null;
  return invoke<GitSyncInfo | null>("git_last_sync");
}

/** 当前数据文件夹里的所有快照（新的在前） */
export async function gitSnapshots(): Promise<SnapshotInfo[]> {
  if (!isTauri) return [];
  return invoke<SnapshotInfo[]>("git_snapshots");
}

/** 把某个快照完整恢复到指定文件夹（必须是空文件夹或不存在），返回目标路径 */
export async function gitRestoreSnapshot(tag: string, target: string): Promise<string> {
  if (!isTauri) throw new Error("浏览器预览里不能恢复快照");
  return invoke<string>("git_restore_snapshot", { tag, target });
}
