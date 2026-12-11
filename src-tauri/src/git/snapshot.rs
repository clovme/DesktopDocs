use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::process::*;
use super::repo::*;
use super::{PurgeOutcome, SnapshotInfo, SnapshotOutcome};

const TAG_PREFIX: &str = "snap-";

/// 本机时间戳（UTC+8），给标签名用：20261129-0812
pub(super) fn local_stamp() -> String {
    let text = local_time_text(); // "2026-11-29 08:12"
    let mut digits = String::new();
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if c == ' ' && !digits.is_empty() {
            out.push_str(&digits);
            out.push('-');
            digits.clear();
        }
    }
    out.push_str(&digits);
    out
}

/// 所有快照标签，新的在前
pub(super) fn snapshots(dir: &Path) -> Vec<String> {
    run(
        Some(dir),
        &[
            "for-each-ref",
            "--sort=-creatordate",
            "--format=%(refname:short)",
            "refs/tags/snap-*",
        ],
        Duration::from_secs(30),
    )
    .map(|s| {
        s.lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

pub fn latest_snapshot(dir: &Path) -> Option<String> {
    snapshots(dir).into_iter().next()
}

/// 快照列表（新的在前），带时间和提交说明，给「从快照恢复」用
pub fn list_snapshots(dir: &Path) -> Vec<SnapshotInfo> {
    let text = run(
        Some(dir),
        &[
            "for-each-ref",
            "--sort=-creatordate",
            "--format=%(refname:short)%09%(creatordate:unix)%09%(subject)",
            "refs/tags/snap-*",
        ],
        Duration::from_secs(30),
    )
    .unwrap_or_default();

    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let tag = parts.next()?.trim().to_string();
            if tag.is_empty() {
                return None;
            }
            let time = parts
                .next()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(0);
            let subject = parts.next().unwrap_or("").trim().to_string();
            Some(SnapshotInfo { tag, time, subject })
        })
        .collect()
}

fn remote_url(dir: &Path) -> Option<String> {
    run(
        Some(dir),
        &["remote", "get-url", "origin"],
        Duration::from_secs(20),
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

/// 把指定快照恢复到一个新文件夹，不动当前正在用的数据文件夹。
/// 返回恢复目录（由调用方告知用户去哪里切换）。
pub fn restore_snapshot(dir: &Path, tag: &str, target: &Path) -> Result<(), String> {
    if !tag.starts_with(TAG_PREFIX) || !tag_exists(dir, tag) {
        return Err("没有这个快照，或者标签不合法".to_string());
    }
    if target == dir {
        return Err("不能恢复到当前数据文件夹；请选择一个空的、别的位置".to_string());
    }
    if let (Ok(a), Ok(b)) = (dir.canonicalize(), target.canonicalize()) {
        if a == b {
            return Err("不能恢复到当前数据文件夹；请选择一个空的、别的位置".to_string());
        }
    }

    // 有远端就从远端拿，没有远端就把当前数据文件夹当本地源
    let source = remote_url(dir).unwrap_or_else(|| dir.to_string_lossy().to_string());
    clone(&source, target)?;
    run(
        Some(target),
        &["checkout", "-f", &format!("tags/{tag}")],
        Duration::from_secs(600),
    )
    .map_err(|e| format!("快照检出失败：{e}"))?;

    if !target.join(".desktopdocs").join("library.db").exists() {
        return Err("这个快照里没有 library.db，无法作为数据文件夹使用".to_string());
    }
    Ok(())
}

pub(super) fn tag_exists(dir: &Path, tag: &str) -> bool {
    run(
        Some(dir),
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/tags/{tag}"),
        ],
        Duration::from_secs(20),
    )
    .is_ok()
}

pub(super) fn unique_tag(dir: &Path) -> String {
    let base = format!("{TAG_PREFIX}{}", local_stamp());
    if !tag_exists(dir, &base) {
        return base;
    }
    for n in 2..1000 {
        let t = format!("{base}-{n}");
        if !tag_exists(dir, &t) {
            return t;
        }
    }
    format!("{base}-{}", std::process::id())
}

/// 快照里有多少文件、多大（密文原样，不做任何压缩）
pub(super) fn tree_stats(dir: &Path, tree: &str) -> (u32, u64) {
    let out = run(
        Some(dir),
        &["ls-tree", "-r", "-l", tree],
        Duration::from_secs(180),
    )
    .unwrap_or_default();
    let mut files = 0u32;
    let mut bytes = 0u64;
    for line in out.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        files += 1;
        let head = line.split('\t').next().unwrap_or("");
        let parts: Vec<&str> = head.split_whitespace().collect();
        if parts.len() >= 4 {
            if let Ok(n) = parts[3].parse::<u64>() {
                bytes += n;
            }
        }
    }
    (files, bytes)
}

pub(super) fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

/// 保留最近 keep 个快照：本地删标签、远端也删引用，再 gc 掉对象。
///
/// 远端不自己算「哪几个算旧」：它只留本地保留的那几个，其余全删。
/// 远端可能还留着别的机器推的、本地早就裁掉的老标签，只拿「本地这批」去删远端，
/// 远端就会只增不减（历史上就这么堆到一百多个）；反过来按名字猜新旧，
/// 同一分钟里的 -2/-3 后缀又会排错。
pub(super) fn prune(dir: &Path, keep: u32, push_enabled: bool) -> u32 {
    if keep == 0 {
        return 0;
    }
    let local = snapshots(dir);
    let kept: Vec<String> = local.iter().take(keep as usize).cloned().collect();
    let mut pruned = 0u32;
    if local.len() > keep as usize {
        for t in local.iter().skip(keep as usize) {
            let _ = run(Some(dir), &["tag", "-d", t], Duration::from_secs(30));
            pruned += 1;
        }
    }
    if push_enabled {
        prune_remote(dir, &kept);
    }
    if pruned > 0 {
        let _ = run(
            Some(dir),
            &["gc", "--prune=now", "--quiet"],
            Duration::from_secs(900),
        );
    }
    pruned
}

/// 远端只留 `kept` 里那几个，返回删掉的个数。
/// 批处理删除在「有标签已经不在远端」时会整批失败、一个都删不掉，所以失败就退回逐个删。
pub(super) fn prune_remote(dir: &Path, kept: &[String]) -> u32 {
    if kept.is_empty() {
        // 本地一个快照都没有时不动云端，避免把别人的备份误删干净
        return 0;
    }
    let remote = match remote_snapshots(dir) {
        Ok(v) => v,
        Err(_) => return 0,
    };
    let old: Vec<String> = remote
        .into_iter()
        .filter(|t| !kept.iter().any(|k| k == t))
        .collect();
    if old.is_empty() {
        return 0;
    }
    let mut deleted = 0u32;
    for chunk in old.chunks(30) {
        let mut args: Vec<&str> = vec!["push", "origin", "--delete"];
        args.extend(chunk.iter().map(|s| s.as_str()));
        if run(Some(dir), &args, Duration::from_secs(600)).is_ok() {
            deleted += chunk.len() as u32;
            continue;
        }
        for t in chunk {
            if run(
                Some(dir),
                &["push", "origin", "--delete", t.as_str()],
                Duration::from_secs(120),
            )
            .is_ok()
            {
                deleted += 1;
            }
        }
    }
    deleted
}

/// 一次备份 = 一个孤儿提交 + 一个标签。不推进任何分支，所以永远不会有冲突，
/// 也没有「版本 1 / 版本 2」这种概念：每次推上去都是一个独立的、不可变的新东西。
pub fn snapshot(
    dir: &Path,
    push_enabled: bool,
    keep: u32,
    message: &str,
) -> Result<SnapshotOutcome, String> {
    if !is_repo(dir) {
        return Err("这个数据文件夹还不是 git 仓库。在「设置 › 备份」里配置仓库地址。".to_string());
    }
    ensure_repo(dir, "")?;

    let dirty = dirty_count(dir)?;
    // 老仓库可能把「打开附件时解出来的明文缓存」提交过：先摘出索引，文件仍留在磁盘上
    let _ = run(
        Some(dir),
        &[
            "rm",
            "-r",
            "--cached",
            "--ignore-unmatch",
            ".desktopdocs/cache",
        ],
        Duration::from_secs(120),
    );
    run(Some(dir), &["add", "-A"], Duration::from_secs(300))?;
    let tree = run(Some(dir), &["write-tree"], Duration::from_secs(180))?
        .trim()
        .to_string();

    let mut out = SnapshotOutcome {
        ok: true,
        ..Default::default()
    };
    // 变化检测直接看 HEAD：本地提交过之后，工作区干净 = 没有新东西
    let prev = head_tree(dir).or_else(|| {
        latest_snapshot(dir)
            .and_then(|t| {
                run(
                    Some(dir),
                    &["rev-parse", &format!("{t}^{{tree}}")],
                    Duration::from_secs(30),
                )
                .ok()
            })
            .map(|s| s.trim().to_string())
    });

    if prev.as_deref() == Some(tree.as_str()) {
        out.skipped = true;
        out.tag = latest_snapshot(dir).unwrap_or_default();
        // 老仓库的 HEAD 可能还停在「未出生」状态：对齐到最新快照，提示图标才会灭
        if !out.tag.is_empty() {
            set_head(dir, &out.tag);
        }
        out.message = "内容跟上一个快照一模一样，这次没有生成新的".to_string();
        return Ok(out);
    }
    if prev.is_none() && dirty == 0 {
        out.skipped = true;
        out.message = "还没有可以备份的改动".to_string();
        return Ok(out);
    }

    let commit = run(
        Some(dir),
        &["commit-tree", &tree, "-m", message],
        Duration::from_secs(180),
    )?
    .trim()
    .to_string();
    if commit.is_empty() {
        return Err("生成快照提交失败".to_string());
    }

    let tag = unique_tag(dir);
    run(Some(dir), &["tag", &tag, &commit], Duration::from_secs(40))?;
    // 提交完把 HEAD 挪过来：工作区立刻变干净，界面不再显示「未备份」
    set_head(dir, &commit);

    let (files, bytes) = tree_stats(dir, &tree);
    out.tag = tag.clone();
    out.files = files;
    out.bytes = bytes;

    if push_enabled {
        let has_remote = run(
            Some(dir),
            &["remote", "get-url", "origin"],
            Duration::from_secs(20),
        )
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
        if !has_remote {
            return Err("这个仓库还没配远端地址，先在设置里填仓库地址。".to_string());
        }
        run(
            Some(dir),
            &["push", "origin", &format!("refs/tags/{tag}")],
            Duration::from_secs(900),
        )?;
        out.pushed = true;
        let _ = run(
            Some(dir),
            &["config", "ddc.pushed", &tag],
            Duration::from_secs(30),
        );
    }

    out.pruned = prune(dir, keep, push_enabled);
    out.message = format!("已生成快照 {tag}：{files} 个文件，{}", human_size(bytes));
    if out.pushed {
        out.message.push_str("；已推到远端");
    }
    if out.pruned > 0 {
        out.message
            .push_str(&format!("；按保留策略清掉 {} 个旧快照", out.pruned));
    }
    Ok(out)
}

/* ------------------------------- 其它 ------------------------------- */

/// 把本机最新快照推到远端。上一个已经推过就返回 None —— 没变化就跳过，
/// 不为了「证明自己活着」往远端推空东西。
pub fn push_latest(dir: &Path, keep: u32) -> Result<Option<String>, String> {
    if !is_repo(dir) {
        return Err("这个数据文件夹还不是 git 仓库。在「设置 › 备份」里配置仓库地址。".to_string());
    }
    let Some(tag) = latest_snapshot(dir) else {
        return Ok(None);
    };
    if pushed_tag(dir) == tag {
        return Ok(None);
    }
    if !has_remote(dir) {
        return Err("这个仓库还没配远端地址，先在设置里填仓库地址。".to_string());
    }
    run(
        Some(dir),
        &["push", "origin", &format!("refs/tags/{tag}")],
        Duration::from_secs(900),
    )?;
    let _ = run(
        Some(dir),
        &["config", "ddc.pushed", &tag],
        Duration::from_secs(30),
    );
    let _ = prune(dir, keep, true);
    Ok(Some(tag))
}

pub fn remote_set(dir: &Path, url: &str) -> Result<(), String> {
    ensure_repo(dir, url)
}

/* --------------------------- 清空云端备份 --------------------------- */

/// 远端上有哪些快照标签（只读 ls-remote，不 fetch、不动本地任何引用）
pub fn remote_snapshots(dir: &Path) -> Result<Vec<String>, String> {
    let out = run(
        Some(dir),
        &["ls-remote", "--tags", "origin"],
        Duration::from_secs(300),
    )?;
    let mut list: Vec<String> = Vec::new();
    for line in out.lines() {
        let r = line.split('\t').nth(1).unwrap_or("").trim();
        // 解引用行（refs/tags/x^{}）不算，只认标签本身
        if let Some(rest) = r.strip_prefix("refs/tags/") {
            if rest.starts_with(TAG_PREFIX) && !rest.ends_with("^{}") {
                list.push(rest.to_string());
            }
        }
    }
    list.sort();
    list.dedup();
    Ok(list)
}

/// 一键清空云端备份：只删远端那些 snap-* 标签，本地文件、本地库、本地标签全都不动。
/// 清完之后把「已推送」标记抹掉，下一次备份会把当前内容重新推上去 ——
/// 云端于是从零开始，多出一份完整的第一份快照（测试与重置都靠这个）。
/// `also_local = true` 时连本机快照标签也一起删，并把 HEAD 退回「未出生」状态：
/// 工作区文件一个不动，但下一次备份就是真·全新的第一份，历史里不留旧快照。
pub fn purge_remote(dir: &Path, also_local: bool) -> Result<PurgeOutcome, String> {
    if !is_repo(dir) {
        return Err("这个数据文件夹还不是 git 仓库。在「设置 › 备份」里配置仓库地址。".to_string());
    }
    if !has_remote(dir) {
        return Err("这个仓库还没配远端地址，先在上面填仓库地址。".to_string());
    }
    let mut out = PurgeOutcome::default();
    let tags = remote_snapshots(dir)?;
    // 一次带的引用别太多：命令行长度和远端钩子都可能挑剔，20 个一组
    for chunk in tags.chunks(20) {
        let mut args: Vec<String> = vec![
            "push".to_string(),
            "origin".to_string(),
            "--delete".to_string(),
        ];
        args.extend(chunk.iter().cloned());
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run(Some(dir), &refs, Duration::from_secs(900))
            .map_err(|e| format!("删远端标签失败（远端不会留下半截，重试即可）：{}", e))?;
        out.deleted += chunk.len() as u32;
    }

    if also_local {
        let local = snapshots(dir);
        for t in &local {
            let _ = run(Some(dir), &["tag", "-d", t], Duration::from_secs(30));
        }
        out.local_deleted = local.len() as u32;
        // HEAD 退回「还没提交过」：不然 head_tree 还指着旧快照，下次会被判成「没变化」而跳过
        let _ = run(
            Some(dir),
            &["update-ref", "-d", "HEAD"],
            Duration::from_secs(40),
        );
        let _ = run(
            Some(dir),
            &["gc", "--prune=now", "--quiet"],
            Duration::from_secs(900),
        );
    }

    // 标记清掉：下次 push_latest 不再认为「已经推过」
    let _ = run(
        Some(dir),
        &["config", "--unset", "ddc.pushed"],
        Duration::from_secs(20),
    );
    out.local_left = snapshots(dir).len() as u32;

    out.message = if also_local {
        format!(
            "云端清掉 {} 份、本机清掉 {} 份快照；工作区里的文件一个没动。下一次备份就是全新的第一份",
            out.deleted, out.local_deleted
        )
    } else if out.deleted == 0 {
        "云端本来就没有备份，不用清".to_string()
    } else {
        format!(
            "云端 {} 份备份已清空；本地 {} 份快照和所有文件都还在。下一次备份会把当前内容推上去，成为云端的第一份",
            out.deleted, out.local_left
        )
    };
    Ok(out)
}

pub fn commit_message(machine: &str) -> String {
    format!(
        "备份 · {} · {}",
        if machine.is_empty() {
            "本机"
        } else {
            machine
        },
        local_time_text()
    )
}

pub(super) fn local_time_text() -> String {
    // 不引时区库：拿本地时间靠 std 拿不到，直接写 UTC+8 的当前时刻
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 8 * 3600;
    let (days, rem) = (secs / 86400, secs % 86400);
    let (h, m) = (rem / 3600, (rem % 3600) / 60);
    // 1970-01-01 起的天数换算成公历
    let mut y = 1970i64;
    let mut d = days;
    loop {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let len = if leap { 366 } else { 365 };
        if d >= len {
            d -= len;
            y += 1;
        } else {
            break;
        }
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let months = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mo = 0usize;
    while mo < 12 && d >= months[mo] as i64 {
        d -= months[mo] as i64;
        mo += 1;
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", y, mo + 1, d + 1, h, m)
}

/// 供后台线程用：仓库和库文件都在才算能同步。引导阶段只有 .git、还没建库时
/// 不能自动提交，否则会生成一份只有配置和 README 的空快照并推到远端。
pub fn looks_syncable(dir: &Path) -> bool {
    dir.exists() && is_repo(dir) && dir.join(".desktopdocs").join("library.db").is_file()
}

/* ------------------------------- 自测：真仓库，走本地路径 ------------------------------- */
