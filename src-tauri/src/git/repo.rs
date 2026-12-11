use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::process::*;
use super::snapshot::*;
use super::{GitInfo, GitRepoState};

pub fn probe() -> GitInfo {
    let mut info = GitInfo {
        installed: false,
        version: String::new(),
        exe: String::new(),
    };
    match command(None).arg("--version").output() {
        Ok(o) if o.status.success() => {
            info.installed = true;
            info.version = String::from_utf8_lossy(&o.stdout).trim().to_string();
        }
        _ => {
            // 再兜一次：有些机器 PATH 里没有，但装在默认目录
            for p in [
                r"C:\Program Files\Git\cmd\git.exe",
                r"C:\Program Files (x86)\Git\cmd\git.exe",
            ] {
                if Path::new(p).exists() {
                    info.installed = true;
                    info.version = "git (默认安装目录)".to_string();
                    info.exe = p.to_string();
                    break;
                }
            }
            return info;
        }
    }
    let mut w = Command::new("where.exe");
    w.arg("git")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide(&mut w);
    if let Ok(o) = w.output() {
        info.exe = String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
    }
    info
}

pub fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/* ------------------------------- 仓库准备 ------------------------------- */

/// 首次把文件夹变成仓库：init、设远端、屏蔽 SQLite 伴随文件、补默认提交身份
pub fn ensure_repo(dir: &Path, url: &str) -> Result<(), String> {
    if !is_repo(dir) {
        run(Some(dir), &["init"], Duration::from_secs(30))?;
        // 空库没有 HEAD，先定到 main，后面 commit 才不会漂到 master
        let _ = run(
            Some(dir),
            &["symbolic-ref", "HEAD", "refs/heads/main"],
            Duration::from_secs(20),
        );
    }
    if !url.is_empty() {
        let has = run(
            Some(dir),
            &["remote", "get-url", "origin"],
            Duration::from_secs(20),
        );
        match has {
            Ok(_) => run(
                Some(dir),
                &["remote", "set-url", "origin", url],
                Duration::from_secs(20),
            )?,
            Err(_) => run(
                Some(dir),
                &["remote", "add", "origin", url],
                Duration::from_secs(20),
            )?,
        };
    }
    write_exclude(dir);
    ensure_identity(dir);
    Ok(())
}

/// SQLite 开着 WAL：-wal / -shm / -journal 只属于当前进程，绝不能跟着库走
pub(super) fn write_exclude(dir: &Path) {
    let git_dir = dir.join(".git");
    let info_dir = git_dir.join("info");
    if std::fs::create_dir_all(&info_dir).is_err() {
        return;
    }
    let file = info_dir.join("exclude");
    let want = "# 文档笔记：SQLite 的临时伴随文件，跨机器同步会弄坏库\n*-wal\n*-shm\n*-journal\n*.db.lock\n\n# 打开附件时解密出来的明文副本，绝不能进仓库\n.desktopdocs/cache/\ncache/\n";
    let mut cur = std::fs::read_to_string(&file).unwrap_or_default();
    // 索引现在随快照一起备份；清掉老版本写进 exclude 的索引目录规则
    if cur.lines().any(|l| l.trim() == ".desktopdocs/index/") {
        cur = cur
            .lines()
            .filter(|l| l.trim() != ".desktopdocs/index/" && !l.contains("全文索引是可重建缓存"))
            .collect::<Vec<_>>()
            .join("\n");
        if !cur.is_empty() {
            cur.push('\n');
        }
        let _ = std::fs::write(&file, &cur);
    }
    if cur.contains("*-wal") && cur.contains(".desktopdocs/cache") {
        return;
    }
    let mut body = cur;
    if !body.ends_with('\n') && !body.is_empty() {
        body.push('\n');
    }
    body.push_str(want);
    let _ = std::fs::write(&file, body);
}

pub(super) fn ensure_identity(dir: &Path) {
    let has_name = run(Some(dir), &["config", "user.name"], Duration::from_secs(15))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_name {
        let _ = run(
            Some(dir),
            &["config", "user.name", "文档笔记"],
            Duration::from_secs(15),
        );
    }
    let has_email = run(
        Some(dir),
        &["config", "user.email"],
        Duration::from_secs(15),
    )
    .map(|s| !s.trim().is_empty())
    .unwrap_or(false);
    if !has_email {
        let _ = run(
            Some(dir),
            &["config", "user.email", "desktopdocs@localhost"],
            Duration::from_secs(15),
        );
    }
}

/* ------------------------------- 状态 ------------------------------- */

pub(super) fn count_lines(s: &str) -> u32 {
    s.lines().filter(|l| !l.trim().is_empty()).count() as u32
}

pub(super) fn dirty_count(dir: &Path) -> Result<u32, String> {
    let out = run(
        Some(dir),
        &["status", "--porcelain"],
        Duration::from_secs(60),
    )?;
    Ok(count_lines(&out))
}

/// 工作区相对 HEAD 的改动数（没提交过的改动才算）
pub fn dirty_now(dir: &Path) -> u32 {
    dirty_count(dir).unwrap_or(0)
}

/// HEAD 当前指向的树。仓库还没提交过（HEAD 未出生）时返回 None
pub(super) fn head_tree(dir: &Path) -> Option<String> {
    run(
        Some(dir),
        &["rev-parse", "--verify", "-q", "HEAD^{tree}"],
        Duration::from_secs(20),
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

/// 让 HEAD 挪到这个提交上。不做这一步，工作区永远相对「空 HEAD」比对，
/// 所有文件都算未提交 —— 界面上的「未备份」提示图标就一直亮着。
pub(super) fn set_head(dir: &Path, rev: &str) {
    let _ = run(
        Some(dir),
        &["update-ref", "HEAD", rev],
        Duration::from_secs(40),
    );
}

/// 仓库配了远端没有
pub fn has_remote(dir: &Path) -> bool {
    run(
        Some(dir),
        &["remote", "get-url", "origin"],
        Duration::from_secs(20),
    )
    .map(|s| !s.trim().is_empty())
    .unwrap_or(false)
}

/// 本机有没有「新快照还没推」：只看本地标签和 ddc.pushed，不访问远端。
pub fn has_pending_push(dir: &Path) -> bool {
    let Some(tag) = latest_snapshot(dir) else {
        return false;
    };
    pushed_tag(dir) != tag && has_remote(dir)
}

/// 自动推送前的轻量网络探测：只读 ls-remote，10 秒超时，不弹凭据窗。
/// 返回 true 代表现在明显离线；认证失败之类的问题不算离线，交给真正的 push 去报。
pub fn remote_offline(dir: &Path) -> bool {
    let mut cmd = command(Some(dir));
    cmd.env("GCM_INTERACTIVE", "never");
    cmd.arg("ls-remote").arg("--heads").arg("origin");
    match run_command(cmd, Duration::from_secs(10)) {
        Ok(_) => false,
        Err(e) => looks_offline(&e),
    }
}

/// 本机最新快照的标签已经推过没有（推过就返回 None，等于跳过）
pub(super) fn pushed_tag(dir: &Path) -> String {
    run(
        Some(dir),
        &["config", "--get", "ddc.pushed"],
        Duration::from_secs(20),
    )
    .map(|s| s.trim().to_string())
    .unwrap_or_default()
}

pub fn state(dir: &Path) -> GitRepoState {
    let mut st = GitRepoState::default();
    if !dir.exists() || !is_repo(dir) {
        return st;
    }
    st.is_repo = true;
    st.branch = run(
        Some(dir),
        &["symbolic-ref", "--short", "HEAD"],
        Duration::from_secs(20),
    )
    .or_else(|_| {
        run(
            Some(dir),
            &["rev-parse", "--abbrev-ref", "HEAD"],
            Duration::from_secs(20),
        )
    })
    .map(|s| s.trim().to_string())
    .unwrap_or_default();
    st.remote = run(
        Some(dir),
        &["remote", "get-url", "origin"],
        Duration::from_secs(20),
    )
    .map(|s| s.trim().to_string())
    .unwrap_or_default();
    st.dirty = dirty_count(dir).unwrap_or(0);

    // 快照模式：状态全看标签，不看分支的领先 / 落后
    let tags = snapshots(dir);
    st.snapshots = tags.len() as u32;
    st.latest_tag = tags.first().cloned().unwrap_or_default();
    st.pushed_tag = pushed_tag(dir);
    let rev = if st.latest_tag.is_empty() {
        "HEAD".to_string()
    } else {
        st.latest_tag.clone()
    };
    if let Ok(s) = run(
        Some(dir),
        &["log", "-1", "--pretty=format:%s%n%ct", &rev],
        Duration::from_secs(20),
    ) {
        let mut it = s.lines();
        st.commit_subject = it.next().unwrap_or("").trim().to_string();
        st.commit_time = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    }
    st
}

/* ------------------------------- 克隆 ------------------------------- */

/// 首次配置还没完成时，程序可能留下空骨架（`.desktopdocs/cache/window-state.json`、
/// 没有主库时生成的引导设置等）。Git 只肯克隆到空文件夹，所以克隆前把这种「只有空目录 /
/// 只有窗口状态 / 只有引导设置」的骨架清掉；一旦发现真正的库或用户文件，就原样不动，
/// 让 clone 照常报「已经有东西了」。
pub fn clear_onboarding_scaffold(target: &Path) -> Result<(), String> {
    if !target.is_dir() {
        return Ok(());
    }
    let names: Vec<String> = std::fs::read_dir(target)
        .map_err(|e| format!("读取目标文件夹失败：{e}"))?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let known = [".desktopdocs", "documents", "attachments"];
    if names.iter().any(|n| !known.contains(&n.as_str())) {
        return Ok(());
    }

    let dir_empty_or_absent = |p: &Path| -> Result<bool, String> {
        if !p.exists() {
            return Ok(true);
        }
        if !p.is_dir() {
            return Ok(false);
        }
        let mut it = std::fs::read_dir(p).map_err(|e| format!("读取 {} 失败：{e}", p.display()))?;
        Ok(it.next().is_none())
    };
    let docs_empty = dir_empty_or_absent(&target.join("documents"))?;
    let atts_empty = dir_empty_or_absent(&target.join("attachments"))?;
    let meta = target.join(".desktopdocs");
    let meta_scaffold = if !meta.exists() {
        true
    } else if !meta.is_dir() {
        false
    } else {
        desktopdocs_is_scaffold(&meta)?
    };
    if !docs_empty || !atts_empty || !meta_scaffold {
        return Ok(());
    }

    for sub in ["documents", "attachments"] {
        let p = target.join(sub);
        if p.is_dir() {
            std::fs::remove_dir(&p).map_err(|e| format!("清理空目录 {} 失败：{e}", p.display()))?;
        }
    }
    if meta.is_dir() {
        std::fs::remove_dir_all(&meta).map_err(|e| format!("清理临时元数据目录失败：{e}"))?;
    }
    Ok(())
}

/// `.desktopdocs` 里除了窗口状态、以及没有库时的引导设置之外没有别的东西，才算可以丢弃的空骨架。
pub(super) fn desktopdocs_is_scaffold(meta: &Path) -> Result<bool, String> {
    // 有主库就说明这里是真的文档库，任何文件都不能删
    if meta.join("library.db").exists() {
        return Ok(false);
    }
    let window_state = Path::new("cache").join("window-state.json");
    let onboarding_cfg = Path::new("desktopdocs.cfg");
    let mut stack = vec![meta.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).map_err(|e| format!("读取 {} 失败：{e}", dir.display()))?
        {
            let e = e.map_err(|e| format!("读取 {} 失败：{e}", dir.display()))?;
            let ft = e
                .file_type()
                .map_err(|e| format!("读取文件类型失败：{e}"))?;
            if ft.is_dir() {
                stack.push(e.path());
            } else {
                let rel = e
                    .path()
                    .strip_prefix(meta)
                    .unwrap_or(&e.path())
                    .to_path_buf();
                if rel != window_state && rel != onboarding_cfg {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

pub fn clone(url: &str, target: &Path) -> Result<(), String> {
    clear_onboarding_scaffold(target)?;
    if target.exists() {
        let empty = std::fs::read_dir(target)
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
        if !empty {
            return Err(format!(
                "{} 里已经有东西了。克隆只能放到空文件夹：换另一个位置，或先把里面的内容清空。",
                target.display()
            ));
        }
    } else if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建文件夹失败：{e}"))?;
    }

    let target_s = target.to_string_lossy().to_string();
    run(
        None,
        &["clone", "--progress", url, &target_s],
        Duration::from_secs(900),
    )?;

    // 快照仓库里没有可检出的分支：直接把最新的快照标签检出到工作区，
    // 否则克隆下来是个空文件夹，换机器就白克隆了。
    if let Some(tag) = latest_snapshot(target) {
        if let Err(e) = run(
            Some(target),
            &["checkout", "-f", &format!("tags/{tag}")],
            Duration::from_secs(600),
        ) {
            return Err(format!("克隆成功，但检出最新快照 {tag} 失败：{e}"));
        }
    } else if let Ok(s) = run(
        Some(target),
        &["symbolic-ref", "--short", "HEAD"],
        Duration::from_secs(20),
    ) {
        // 空仓库克隆下来没有分支：先定到 main，否则第一次提交会漂
        if s.trim().is_empty() {
            let _ = run(
                Some(target),
                &["symbolic-ref", "HEAD", "refs/heads/main"],
                Duration::from_secs(20),
            );
        }
    }
    write_exclude(target);
    ensure_identity(target);
    Ok(())
}

/* --------------------------- 快照：孤儿提交 + 标签 --------------------------- */
