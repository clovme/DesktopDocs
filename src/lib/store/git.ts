import * as api from "../api";
import { app, askTypedConfirm, toast } from "./base";

/* ------------------------------- Git 同步 ------------------------------- */

/** 读一次仓库状态（没启用 git 就清空） */
export async function refreshGit() {
  if (!app.settings.gitEnabled) {
    app.git.isRepo = false;
    app.git.dirty = 0;
    app.git.snapshots = 0;
    app.git.latestTag = "";
    app.git.pushedTag = "";
    app.git.remote = "";
    return;
  }
  try {
    const [info, st] = await Promise.all([api.gitProbe(), api.gitRepoState()]);
    app.git.installed = info.installed;
    app.git.version = info.version;
    app.git.isRepo = st.isRepo;
    app.git.branch = st.branch;
    app.git.remote = st.remote;
    app.git.dirty = st.dirty;
    app.git.snapshots = st.snapshots;
    app.git.latestTag = st.latestTag;
    app.git.pushedTag = st.pushedTag;
    app.git.commitSubject = st.commitSubject;
    app.git.commitTime = st.commitTime;
    const last = await api.gitLastSync().catch(() => null);
    if (last) {
      app.git.lastAt = last.at;
      app.git.lastOk = last.ok;
      app.git.lastMsg = last.message;
    }
  } catch (e) {
    console.warn("git state failed", e);
  }
}

/** 立即备份：打一个快照（孤儿提交 + 标签），开了推送就推上去 */
export async function snapshotNow(): Promise<void> {
  if (app.git.busy) return;
  app.git.busy = true;
  try {
    // 快照会把 `.desktopdocs/desktopdocs.cfg` 一起提交（排序、外观等配置都在里面），
    // 所以先把还压在 400ms 防抖里的设置落盘，别让这一份快照少带东西
    await api.saveSettings(app.settings).catch(() => {});
    const o = await api.gitSnapshotNow();
    app.git.lastOk = o.ok;
    app.git.lastMsg = o.message;
    app.git.lastAt = Date.now();
    toast(o.skipped ? "内容没变，这次没有新快照" : o.message);
    await refreshGit();
  } catch (e) {
    const msg = String(e instanceof Error ? e.message : e);
    app.git.lastOk = false;
    app.git.lastMsg = msg;
    app.git.lastAt = Date.now();
    toast("备份失败：" + msg);
  } finally {
    app.git.busy = false;
  }
}

/** 一键清空备份。默认只清云端（本地文件、本地库、本地快照全都不动）；
 *  alsoLocal = true 时连本机快照标签一起删，并把 HEAD 退回未出生状态 ——
 *  工作区文件照旧，下一次备份就是真·全新的第一份（测试与重置都靠这个）。 */
export async function purgeCloudBackups(alsoLocal = false): Promise<void> {
  if (app.git.busy) return;
  const ok = await askTypedConfirm({
    title: alsoLocal ? "清空全部快照" : "清空云端备份",
    message: alsoLocal
      ? "云端和本机的 snap-* 快照标签都会被删掉，只有工作区里的文件、库原样留着 —— 快照历史彻底归零。清完后下一次备份会重新打一份完整的第一份。删掉的东西找不回来，确定吗？"
      : "只删远端仓库里的 snap-* 快照标签：本机的文档、库和本地快照一个都不动，云端对象也会被远端自己回收。清空后云端从零开始，下一次备份会把当前内容整份推上去，成为云端的第一份。删掉的东西找不回来，确定要清吗？",
    expect: alsoLocal ? "全部清空" : "清空",
    ok: alsoLocal ? "全部清空" : "清空云端备份",
    placeholder: alsoLocal ? "输入「全部清空」" : "输入「清空」",
  });
  if (!ok) return;
  app.git.busy = true;
  try {
    const o = await api.gitPurgeRemote(alsoLocal);
    app.git.lastOk = true;
    app.git.lastMsg = o.message;
    app.git.lastAt = Date.now();
    toast(o.message);
    await refreshGit();
  } catch (e) {
    const msg = String(e instanceof Error ? e.message : e);
    app.git.lastOk = false;
    app.git.lastMsg = msg;
    app.git.lastAt = Date.now();
    toast("清空失败：" + msg);
  } finally {
    app.git.busy = false;
  }
}

/** 换仓库地址：只改远端，不动工作区 */
export async function saveGitRemote(url: string): Promise<void> {
  const u = url.trim();
  app.settings.gitRemote = u;
  await api.saveSettings(app.settings);
  try {
    await api.gitRemoteSet(u);
    toast("仓库地址已更新");
  } catch (e) {
    toast("改地址失败：" + String(e instanceof Error ? e.message : e));
    return;
  }
  await refreshGit();
}
