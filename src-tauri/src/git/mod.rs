// DesktopDocs · Git 备份（快照）
//
// 只用系统里装好的 git（Git for Windows），不内置 libgit2：
// 私有库的认证交给 git 自己的凭据管理器（GCM 弹窗），应用里不碰账号密码。
//
// 模式：不做分支、不做合并。每次备份 = 一个孤儿提交（无父提交）+ 一个标签
//   git add -A → write-tree → commit-tree（无 -p）→ tag snap-时间 → push refs/tags/<tag>
// 不推进任何分支，所以远端永远不会出现「被抢先」「合并冲突」这种事；
// 超过保留数量的旧标签会本地与远端一起删掉，再 gc 释放对象。
//
// 范围是整个数据文件夹：library.db、documents/、attachments/，
// 排除 SQLite 的 -wal / -shm / -journal（随进程生灭，跨机器会弄坏库）
// 和 .desktopdocs/cache/（打开附件时解出来的明文副本，绝不能上传）。
// 排除规则写进 .git/info/exclude（仓库私有，不进工作区、不跟着库走）。

mod process;
mod repo;
mod snapshot;

#[cfg(test)]
use std::time::Duration;

use serde::Serialize;

pub use repo::{clone, dirty_now, has_pending_push, has_remote, probe, remote_offline, state};
pub use snapshot::{
    commit_message, list_snapshots, looks_syncable, purge_remote, push_latest, remote_set,
    restore_snapshot, snapshot,
};

/* ------------------------------- 数据结构 ------------------------------- */

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub installed: bool,
    pub version: String,
    pub exe: String,
}

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GitRepoState {
    pub is_repo: bool,
    pub branch: String,
    pub remote: String,
    pub dirty: u32,
    /// 快照标签数量
    pub snapshots: u32,
    /// 最新的快照标签
    pub latest_tag: String,
    /// 已经推到远端的那个标签（用来判断「还有没推的快照」）
    pub pushed_tag: String,
    pub commit_subject: String,
    pub commit_time: i64,
}

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotOutcome {
    /// 整体成功（含「内容没变，跳过」）
    pub ok: bool,
    /// 内容与上一个快照完全一致，这次没有生成新快照
    pub skipped: bool,
    /// 新快照的标签名，形如 snap-20261129-0812
    pub tag: String,
    /// 快照里的文件数
    pub files: u32,
    /// 快照总字节（密文原样，不压缩）
    pub bytes: u64,
    /// 按保留策略顺手删掉的旧快照数量
    pub pruned: u32,
    pub pushed: bool,
    pub message: String,
}

/// 一个可恢复的快照
#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub tag: String,
    /// Unix 秒；0 表示取不到
    pub time: i64,
    pub subject: String,
}

/// 清空云端备份的结果
#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PurgeOutcome {
    /// 从远端删掉几个快照标签
    pub deleted: u32,
    /// 从本机删掉几个快照标签（只清云端时是 0）
    pub local_deleted: u32,
    /// 本地快照标签还剩几个
    pub local_left: u32,
    pub message: String,
}

/* ------------------------------- 自测：真仓库，走本地路径 ------------------------------- */

#[cfg(test)]
mod git_local_tests {
    use super::process::*;
    use super::repo::*;
    use super::snapshot::*;
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dd_git_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn restore_snapshot_to_new_folder() {
        let root = scratch("restore");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"db-v1").unwrap();
        fs::write(work.join("a.md"), b"first").unwrap();
        let first = snapshot(&work, true, 5, "v1").unwrap();

        fs::write(work.join("a.md"), b"second").unwrap();
        snapshot(&work, true, 5, "v2").unwrap();

        assert!(list_snapshots(&work).len() >= 2);

        let dest = root.join("restored");
        restore_snapshot(&work, &first.tag, &dest).unwrap();
        assert_eq!(fs::read(dest.join("a.md")).unwrap(), b"first");
        assert!(dest.join(".desktopdocs").join("library.db").exists());

        // 恢复到当前正在用的文件夹必须被拒绝
        assert!(restore_snapshot(&work, &first.tag, &work).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_is_orphan_tag_and_skips_identical() {
        let root = scratch("snap");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work.join("library.db-wal"), b"wal-temp").unwrap();
        fs::create_dir_all(work.join(".desktopdocs").join("cache")).unwrap();
        fs::write(
            work.join(".desktopdocs").join("cache").join("img.png"),
            b"plain-image",
        )
        .unwrap();
        fs::create_dir_all(work.join(".desktopdocs").join("index")).unwrap();
        fs::write(
            work.join(".desktopdocs").join("index").join("search.db"),
            b"rebuildable-index",
        )
        .unwrap();
        // 老版本会把索引目录写进 exclude；新版本备份要能自己清掉这条旧规则
        let exclude = work.join(".git").join("info").join("exclude");
        let old = fs::read_to_string(&exclude).unwrap_or_default();
        fs::write(&exclude, format!("{old}\n.desktopdocs/index/\n")).unwrap();

        let first = snapshot(&work, true, 5, "第一次").unwrap();
        assert!(
            first.ok && first.pushed,
            "第一次快照应当推送成功：{first:?}"
        );
        assert!(first.tag.starts_with("snap-"), "标签名不对：{first:?}");
        assert!(first.files >= 1, "快照里应当有文件：{first:?}");
        // 提交之后工作区应当干净：界面上的「未备份」提示靠这个计数
        assert_eq!(dirty_now(&work), 0, "提交完 HEAD 要对上工作区");
        // 已经推过的快照不用再推
        assert_eq!(
            push_latest(&work, 5).unwrap(),
            None,
            "没有新快照时应当跳过推送"
        );

        // 孤儿提交：rev-list --parents 只有自己一个哈希
        let parents = run(
            Some(&work),
            &["rev-list", "--parents", "-n", "1", &first.tag],
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(
            parents.split_whitespace().count(),
            1,
            "快照提交不该有父提交：{parents}"
        );

        // SQLite 伴随文件被 exclude，不进快照
        let tracked = run(
            Some(&work),
            &["ls-tree", "-r", "--name-only", &first.tag],
            Duration::from_secs(30),
        )
        .unwrap();
        assert!(tracked.contains("library.db"), "库文件要进快照");
        assert!(!tracked.contains("-wal"), "SQLite 的 -wal 不该进快照");
        assert!(
            !tracked.contains("cache/"),
            "附件明文缓存不该进快照：{tracked}"
        );
        assert!(
            tracked.contains(".desktopdocs/index/search.db"),
            "全文索引要跟着快照一起备份：{tracked}"
        );

        // 内容没变：不生成新快照
        let again = snapshot(&work, true, 5, "again").unwrap();
        assert!(again.skipped, "内容一样应当跳过：{again:?}");

        // 改了内容：新快照，且保留策略把旧标签清掉（本地 + 远端）
        for i in 0..3 {
            fs::write(work.join(format!("n{i}.md")), b"x").unwrap();
            snapshot(&work, true, 2, "改").unwrap();
        }
        let tags = snapshots(&work);
        assert_eq!(tags.len(), 2, "只该留 2 个：{tags:?}");
        let remote_tags = run(
            Some(&work),
            &["ls-remote", "--tags", "origin"],
            Duration::from_secs(60),
        )
        .unwrap();
        let remote_count = remote_tags
            .lines()
            .filter(|l| l.contains("refs/tags/snap-"))
            .count();
        assert_eq!(remote_count, 2, "远端也只该留 2 个：{remote_tags}");

        // 换机器：克隆下来应当直接把最新快照检出到工作区
        let restored = root.join("restored");
        clone(remote.to_str().unwrap(), &restored).unwrap();
        assert!(
            restored.join("n2.md").exists(),
            "克隆后应当检出最新快照里的文件"
        );
        assert!(restored.join(".desktopdocs").join("library.db").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_clears_remote_tags_local_no_longer_knows() {
        let root = scratch("prunestale");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work.join("a.md"), b"one").unwrap();
        snapshot(&work, true, 2, "一").unwrap();

        // 模拟「别的机器 / 开发时期留下的」标签：只存在于云端，本地根本不认识
        let stale = "snap-20250101-0000";
        let head = run(Some(&work), &["rev-parse", "HEAD"], Duration::from_secs(30))
            .unwrap()
            .trim()
            .to_string();
        run(Some(&work), &["tag", stale, &head], Duration::from_secs(30)).unwrap();
        run(
            Some(&work),
            &["push", "origin", &format!("refs/tags/{stale}")],
            Duration::from_secs(60),
        )
        .unwrap();
        run(Some(&work), &["tag", "-d", stale], Duration::from_secs(30)).unwrap();

        fs::write(work.join("b.md"), b"two").unwrap();
        snapshot(&work, true, 2, "二").unwrap();

        let cloud = remote_snapshots(&work).unwrap();
        assert!(
            !cloud.iter().any(|t| t == stale),
            "云端的历史遗留标签应当被清掉：{cloud:?}"
        );
        assert_eq!(cloud.len(), 2, "云端只该留本地保留的那两个：{cloud:?}");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_all_leaves_a_brand_new_first_snapshot() {
        let root = scratch("purgeall");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work.join("a.md"), b"one").unwrap();
        snapshot(&work, true, 5, "一").unwrap();
        fs::write(work.join("b.md"), b"two").unwrap();
        snapshot(&work, true, 5, "二").unwrap();
        assert_eq!(snapshots(&work).len(), 2);
        assert_eq!(remote_snapshots(&work).unwrap().len(), 2);

        let out = purge_remote(&work, true).unwrap();
        assert_eq!(out.deleted, 2, "云端要清空：{out:?}");
        assert_eq!(out.local_deleted, 2, "本地标签也要清：{out:?}");
        assert_eq!(out.local_left, 0, "清完本地不该还剩标签：{out:?}");
        assert!(remote_snapshots(&work).unwrap().is_empty());
        assert!(snapshots(&work).is_empty(), "本地标签应当全没了");
        // 文件一个都没动
        assert!(work.join("a.md").exists() && work.join("b.md").exists());
        assert!(work.join(".desktopdocs").join("library.db").exists());

        // 下一次备份是全新的第一份：不是「没变化跳过」，而是一份新标签
        let fresh = snapshot(&work, true, 5, "全新").unwrap();
        assert!(
            fresh.ok && !fresh.skipped,
            "清空后必须能打出新快照：{fresh:?}"
        );
        assert!(fresh.pushed, "应当推到云端：{fresh:?}");
        assert_eq!(snapshots(&work).len(), 1, "历史里只该有这一份");
        let cloud = remote_snapshots(&work).unwrap();
        assert_eq!(cloud, vec![fresh.tag.clone()], "云端第一份就是它");
        let tracked = run(
            Some(&work),
            &["ls-tree", "-r", "--name-only", &fresh.tag],
            Duration::from_secs(30),
        )
        .unwrap();
        assert!(
            tracked.contains("a.md") && tracked.contains("b.md"),
            "新快照要是完整的一份：{tracked}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_remote_clears_cloud_only_and_next_push_is_first() {
        let root = scratch("purge");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work.join("a.md"), b"one").unwrap();
        let _first = snapshot(&work, true, 5, "一").unwrap();
        fs::write(work.join("b.md"), b"two").unwrap();
        let second = snapshot(&work, true, 5, "二").unwrap();
        assert!(!second.skipped);
        assert_eq!(remote_snapshots(&work).unwrap().len(), 2, "云端应当有两份");

        let out = purge_remote(&work, false).unwrap();
        assert_eq!(out.deleted, 2, "应当清掉两份：{out:?}");
        assert_eq!(out.local_left, 2, "本地快照一个都不该少：{out:?}");
        assert!(remote_snapshots(&work).unwrap().is_empty(), "云端应当空了");
        // 本地数据与本地快照原封不动
        assert!(work.join("a.md").exists() && work.join("b.md").exists());
        assert!(work.join(".desktopdocs").join("library.db").exists());
        assert_eq!(snapshots(&work).len(), 2, "本地标签不该被删");
        assert_eq!(
            pushed_tag(&work),
            "",
            "「已推送」标记要抹掉，否则下次不会推"
        );

        // 下一次推送：同一份本地最新快照成为云端的第一份
        let pushed = push_latest(&work, 5).unwrap();
        assert!(pushed.is_some(), "清空后应当能重新推上去");
        let cloud = remote_snapshots(&work).unwrap();
        assert_eq!(cloud.len(), 1, "云端应当只有一份：{cloud:?}");
        assert_eq!(cloud[0], pushed.unwrap(), "云端第一份就是刚推的那个标签");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn state_reports_dirty_and_remote() {
        let root = scratch("state");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        let st = state(&work);
        assert!(st.is_repo);
        assert_eq!(st.remote, remote.to_str().unwrap());
        assert_eq!(st.dirty, 0);
        assert_eq!(st.snapshots, 0);

        fs::write(work.join("a.md"), b"hi").unwrap();
        let st2 = state(&work);
        assert!(st2.dirty >= 1, "新文件应当算未备份：{st2:?}");

        // 只提交不推送：工作区变干净，标签留在本机
        let c = snapshot(&work, false, 5, "本地提交").unwrap();
        assert!(c.ok && !c.pushed, "这次不该推送：{c:?}");
        assert_eq!(dirty_now(&work), 0, "本地提交后应当干净");
        let st3 = state(&work);
        assert_eq!(st3.dirty, 0);
        assert_ne!(st3.latest_tag, st3.pushed_tag, "还没推的快照要能看出来");
        assert!(has_pending_push(&work), "本地新快照应当算待推送");
        assert!(!remote_offline(&work), "本地裸仓库是通的，不该判成离线");

        // 再推一次就推上去，之后同样的标签不再重复推
        assert_eq!(push_latest(&work, 5).unwrap(), Some(c.tag.clone()));
        assert_eq!(state(&work).pushed_tag, c.tag);
        assert!(!has_pending_push(&work), "推过的快照不该再算待推送");
        assert_eq!(push_latest(&work, 5).unwrap(), None, "推过的标签不该再推");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clone_clears_only_onboarding_scaffold() {
        let root = scratch("scaffold");
        let target = root.join("vault");
        fs::create_dir_all(target.join(".desktopdocs").join("cache")).unwrap();
        fs::write(
            target
                .join(".desktopdocs")
                .join("cache")
                .join("window-state.json"),
            br#"{"x":0,"y":0,"width":800,"height":600}"#,
        )
        .unwrap();
        fs::create_dir_all(target.join("documents")).unwrap();
        fs::create_dir_all(target.join("attachments")).unwrap();

        clear_onboarding_scaffold(&target).unwrap();
        assert!(!target.join(".desktopdocs").exists(), "空骨架应当被清掉");
        assert!(!target.join("documents").exists(), "空正文目录应当被清掉");
        assert!(!target.join("attachments").exists(), "空附件目录应当被清掉");

        // 只有引导设置、没有主库：也算空骨架，可以清掉
        fs::create_dir_all(target.join(".desktopdocs")).unwrap();
        fs::write(
            target.join(".desktopdocs").join("desktopdocs.cfg"),
            b"onboarding-only",
        )
        .unwrap();
        clear_onboarding_scaffold(&target).unwrap();
        assert!(
            !target.join(".desktopdocs").exists(),
            "只有引导设置也应当能清掉"
        );

        // 有真正的库：一点都不能动
        fs::create_dir_all(target.join(".desktopdocs").join("cache")).unwrap();
        fs::write(target.join(".desktopdocs").join("library.db"), b"real-db").unwrap();
        fs::write(
            target
                .join(".desktopdocs")
                .join("cache")
                .join("window-state.json"),
            b"{}",
        )
        .unwrap();
        clear_onboarding_scaffold(&target).unwrap();
        assert!(
            target.join(".desktopdocs").join("library.db").exists(),
            "真库不能被清理"
        );
        assert!(
            target
                .join(".desktopdocs")
                .join("cache")
                .join("window-state.json")
                .exists(),
            "真库旁边的窗口状态也不该动"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn offline_errors_are_recognized() {
        assert!(looks_offline(
            "fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host: github.com"
        ));
        assert!(looks_offline(
            "ssh: connect to host github.com port 22: Connection timed out"
        ));
        assert!(looks_offline("git 超过 10 秒没有返回，已经中止。"));
        assert!(!looks_offline(
            "fatal: Authentication failed for 'https://github.com/a/b.git/'"
        ));
        assert!(!looks_offline(
            "fatal: repository 'https://github.com/a/b.git/' not found"
        ));
    }

    #[test]
    fn unreachable_remote_counts_as_offline() {
        let root = scratch("offline");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(
            None,
            &["init", "--bare", remote.to_str().unwrap()],
            Duration::from_secs(60),
        )
        .unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();
        // 127.0.0.1:1 一定拒绝连接：不用真的拔网线也能验证「离线就跳过」
        remote_set(&work, "http://127.0.0.1:1/vault.git").unwrap();
        assert!(remote_offline(&work), "连不上的远端应当判成离线");
        let _ = fs::remove_dir_all(&root);
    }
}
