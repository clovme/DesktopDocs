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

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

/* ------------------------------- 运行 git ------------------------------- */

/// 后台跑的命令行工具一律不给窗口：CREATE_NO_WINDOW 只影响它自己，
/// 子进程继承「没有控制台」的状态，所以 git 及其派生的小工具也不会闪黑框。
fn hide(c: &mut Command) {
    #[cfg(windows)]
    {
        c.creation_flags(CREATE_NO_WINDOW);
    }
}

fn command(dir: Option<&Path>) -> Command {
    let mut c = Command::new("git");
    // 中文文件名不要被转义成 \346\226\207
    c.arg("-c").arg("core.quotepath=false");
    if let Some(d) = dir {
        c.arg("-C").arg(d);
    }
    c.env("GIT_TERMINAL_PROMPT", "0") // 没有终端可读，别死等输入
        .env("GCM_INTERACTIVE", "always") // 但凭据管理器可以弹窗
        .env("GIT_PAGER", "cat")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide(&mut c);
    c
}

fn lossy(mut b: Vec<u8>) -> String {
    if b.len() > 6000 {
        let tail = b.split_off(b.len() - 6000);
        b = tail;
    }
    String::from_utf8_lossy(&b).to_string()
}

fn tail_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(n);
    lines[from..].join("\n")
}

/// 跑一条 git 命令：成功返回 stdout，失败返回 stderr 的最后几行
fn run(dir: Option<&Path>, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut cmd = command(dir);
    for a in args {
        cmd.arg(a);
    }
    run_command(cmd, timeout).map_err(|e| friendly(&e))
}

/// 真正执行命令；错误保持 git 原文，调用方可以据此判断是不是网络问题。
fn run_command(mut cmd: Command, timeout: Duration) -> Result<String, String> {
    let mut child = cmd.spawn().map_err(|e| {
        format!("调用 git 失败：{e}。先确认这台机器装了 Git for Windows，并且 git 在 PATH 里。")
    })?;

    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let h_out = std::thread::spawn(move || {
        use std::io::Read;
        let mut b = Vec::new();
        if let Some(s) = out.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let h_err = std::thread::spawn(move || {
        use std::io::Read;
        let mut b = Vec::new();
        if let Some(s) = err.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });

    let start = std::time::Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(format!("等待 git 返回失败：{e}")),
        }
    };

    let stdout = lossy(h_out.join().unwrap_or_default());
    let stderr = lossy(h_err.join().unwrap_or_default());

    if timed_out {
        return Err(format!(
            "git 超过 {} 秒没有返回，已经中止。（多半是卡在登录 / 网络，重新试一次或检查凭据）{}",
            timeout.as_secs(),
            if stderr.trim().is_empty() {
                String::new()
            } else {
                format!("\n{}", tail_lines(&stderr, 3))
            }
        ));
    }

    match status {
        Some(st) if st.success() => Ok(stdout),
        _ => {
            let detail = if stderr.trim().is_empty() {
                tail_lines(&stdout, 4)
            } else {
                tail_lines(&stderr, 4)
            };
            Err(detail)
        }
    }
}

/// 这些报错基本都能确定是「现在连不上网 / 连不上远端」，不是仓库本身坏了。
fn looks_offline(msg: &str) -> bool {
    let low = msg.to_lowercase();
    [
        "could not resolve host",
        "temporary failure in name resolution",
        "failed to connect",
        "connection timed out",
        "connection refused",
        "operation timed out",
        "network is unreachable",
        "no route to host",
        "unable to access",
        "could not resolve proxy",
        "proxy connect aborted",
        "the remote end hung up unexpectedly",
        "git 超过",
    ]
    .iter()
    .any(|p| low.contains(p))
}

/// 把 git 的英文报错换成能看懂的话
fn friendly(msg: &str) -> String {
    let low = msg.to_lowercase();
    if low.contains("could not read username")
        || low.contains("could not read password")
        || low.contains("authentication failed")
        || low.contains("terminal prompts disabled")
        || low.contains("invalid credentials")
        || low.contains("askpass")
    {
        return format!(
            "这个仓库要登录。git 会自己弹凭据窗口：填 GitHub 账号 + 个人访问令牌（PAT）就行，应用不存你的密码。\n{msg}"
        );
    }
    if low.contains("repository not found") {
        return format!(
            "找不到这个仓库，或者当前账号没权限看它。确认地址拼写、确认这个私有库已经授权给你。\n{msg}"
        );
    }
    if low.contains("permission denied (publickey)") || low.contains("no such identity") {
        return format!("SSH 密钥没配好（这台机器上没有对得上的 key）。换成 HTTPS 地址，或先把 key 加进 GitHub。\n{msg}");
    }
    if low.contains("could not resolve host")
        || low.contains("failed to connect")
        || low.contains("connection timed out")
        || low.contains("unable to access")
    {
        return format!("连不上 GitHub（网络 / 代理问题）。\n{msg}");
    }
    if low.contains("not a git repository") {
        return "这个文件夹还不是 git 仓库。".to_string();
    }
    msg.to_string()
}

/* ------------------------------- 环境探测 ------------------------------- */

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
        let _ = run(Some(dir), &["symbolic-ref", "HEAD", "refs/heads/main"], Duration::from_secs(20));
    }
    if !url.is_empty() {
        let has = run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20));
        match has {
            Ok(_) => run(Some(dir), &["remote", "set-url", "origin", url], Duration::from_secs(20))?,
            Err(_) => run(Some(dir), &["remote", "add", "origin", url], Duration::from_secs(20))?,
        };
    }
    write_exclude(dir);
    ensure_identity(dir);
    Ok(())
}

/// SQLite 开着 WAL：-wal / -shm / -journal 只属于当前进程，绝不能跟着库走
fn write_exclude(dir: &Path) {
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

fn ensure_identity(dir: &Path) {
    let has_name = run(Some(dir), &["config", "user.name"], Duration::from_secs(15))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_name {
        let _ = run(Some(dir), &["config", "user.name", "文档笔记"], Duration::from_secs(15));
    }
    let has_email = run(Some(dir), &["config", "user.email"], Duration::from_secs(15))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_email {
        let _ = run(Some(dir), &["config", "user.email", "desktopdocs@localhost"], Duration::from_secs(15));
    }
}

/* ------------------------------- 状态 ------------------------------- */

fn count_lines(s: &str) -> u32 {
    s.lines().filter(|l| !l.trim().is_empty()).count() as u32
}

fn dirty_count(dir: &Path) -> Result<u32, String> {
    let out = run(Some(dir), &["status", "--porcelain"], Duration::from_secs(60))?;
    Ok(count_lines(&out))
}

/// 工作区相对 HEAD 的改动数（没提交过的改动才算）
pub fn dirty_now(dir: &Path) -> u32 {
    dirty_count(dir).unwrap_or(0)
}

/// HEAD 当前指向的树。仓库还没提交过（HEAD 未出生）时返回 None
fn head_tree(dir: &Path) -> Option<String> {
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
fn set_head(dir: &Path, rev: &str) {
    let _ = run(Some(dir), &["update-ref", "HEAD", rev], Duration::from_secs(40));
}

/// 仓库配了远端没有
pub fn has_remote(dir: &Path) -> bool {
    run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20))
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
fn pushed_tag(dir: &Path) -> String {
    run(Some(dir), &["config", "--get", "ddc.pushed"], Duration::from_secs(20))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn state(dir: &Path) -> GitRepoState {
    let mut st = GitRepoState::default();
    if !dir.exists() || !is_repo(dir) {
        return st;
    }
    st.is_repo = true;
    st.branch = run(Some(dir), &["symbolic-ref", "--short", "HEAD"], Duration::from_secs(20))
        .or_else(|_| run(Some(dir), &["rev-parse", "--abbrev-ref", "HEAD"], Duration::from_secs(20)))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    st.remote = run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20))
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
        std::fs::remove_dir_all(&meta)
            .map_err(|e| format!("清理临时元数据目录失败：{e}"))?;
    }
    Ok(())
}

/// `.desktopdocs` 里除了窗口状态、以及没有库时的引导设置之外没有别的东西，才算可以丢弃的空骨架。
fn desktopdocs_is_scaffold(meta: &Path) -> Result<bool, String> {
    // 有主库就说明这里是真的文档库，任何文件都不能删
    if meta.join("library.db").exists() {
        return Ok(false);
    }
    let window_state = Path::new("cache").join("window-state.json");
    let onboarding_cfg = Path::new("desktopdocs.cfg");
    let mut stack = vec![meta.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).map_err(|e| format!("读取 {} 失败：{e}", dir.display()))? {
            let e = e.map_err(|e| format!("读取 {} 失败：{e}", dir.display()))?;
            let ft = e.file_type().map_err(|e| format!("读取文件类型失败：{e}"))?;
            if ft.is_dir() {
                stack.push(e.path());
            } else {
                let rel = e.path().strip_prefix(meta).unwrap_or(&e.path()).to_path_buf();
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
    } else if let Ok(s) = run(Some(target), &["symbolic-ref", "--short", "HEAD"], Duration::from_secs(20)) {
        // 空仓库克隆下来没有分支：先定到 main，否则第一次提交会漂
        if s.trim().is_empty() {
            let _ = run(Some(target), &["symbolic-ref", "HEAD", "refs/heads/main"], Duration::from_secs(20));
        }
    }
    write_exclude(target);
    ensure_identity(target);
    Ok(())
}

/* --------------------------- 快照：孤儿提交 + 标签 --------------------------- */

const TAG_PREFIX: &str = "snap-";

/// 本机时间戳（UTC+8），给标签名用：20261129-0812
fn local_stamp() -> String {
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
fn snapshots(dir: &Path) -> Vec<String> {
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

fn tag_exists(dir: &Path, tag: &str) -> bool {
    run(
        Some(dir),
        &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{tag}")],
        Duration::from_secs(20),
    )
    .is_ok()
}

fn unique_tag(dir: &Path) -> String {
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
fn tree_stats(dir: &Path, tree: &str) -> (u32, u64) {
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

fn human_size(bytes: u64) -> String {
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
fn prune(dir: &Path, keep: u32, push_enabled: bool) -> u32 {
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
fn prune_remote(dir: &Path, kept: &[String]) -> u32 {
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
        &["rm", "-r", "--cached", "--ignore-unmatch", ".desktopdocs/cache"],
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
        let has_remote = run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20))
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
        let _ = run(Some(dir), &["config", "ddc.pushed", &tag], Duration::from_secs(30));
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
    let _ = run(Some(dir), &["config", "ddc.pushed", &tag], Duration::from_secs(30));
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
        run(Some(dir), &refs, Duration::from_secs(900)).map_err(|e| {
            format!(
                "删远端标签失败（远端不会留下半截，重试即可）：{}",
                e
            )
        })?;
        out.deleted += chunk.len() as u32;
    }

    if also_local {
        let local = snapshots(dir);
        for t in &local {
            let _ = run(Some(dir), &["tag", "-d", t], Duration::from_secs(30));
        }
        out.local_deleted = local.len() as u32;
        // HEAD 退回「还没提交过」：不然 head_tree 还指着旧快照，下次会被判成「没变化」而跳过
        let _ = run(Some(dir), &["update-ref", "-d", "HEAD"], Duration::from_secs(40));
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
        if machine.is_empty() { "本机" } else { machine },
        local_time_text()
    )
}

fn local_time_text() -> String {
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
    let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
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
    dir.exists()
        && is_repo(dir)
        && dir.join(".desktopdocs").join("library.db").is_file()
}

/* ------------------------------- 自测：真仓库，走本地路径 ------------------------------- */

#[cfg(test)]
mod git_local_tests {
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
    fn snapshot_is_orphan_tag_and_skips_identical() {
        let root = scratch("snap");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();

        fs::create_dir_all(work.join(".desktopdocs")).unwrap();
        fs::write(work.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work.join("library.db-wal"), b"wal-temp").unwrap();
        fs::create_dir_all(work.join(".desktopdocs").join("cache")).unwrap();
        fs::write(work.join(".desktopdocs").join("cache").join("img.png"), b"plain-image").unwrap();
        fs::create_dir_all(work.join(".desktopdocs").join("index")).unwrap();
        fs::write(work.join(".desktopdocs").join("index").join("search.db"), b"rebuildable-index").unwrap();
        // 老版本会把索引目录写进 exclude；新版本备份要能自己清掉这条旧规则
        let exclude = work.join(".git").join("info").join("exclude");
        let old = fs::read_to_string(&exclude).unwrap_or_default();
        fs::write(&exclude, format!("{old}\n.desktopdocs/index/\n")).unwrap();

        let first = snapshot(&work, true, 5, "第一次").unwrap();
        assert!(first.ok && first.pushed, "第一次快照应当推送成功：{first:?}");
        assert!(first.tag.starts_with("snap-"), "标签名不对：{first:?}");
        assert!(first.files >= 1, "快照里应当有文件：{first:?}");
        // 提交之后工作区应当干净：界面上的「未备份」提示靠这个计数
        assert_eq!(dirty_now(&work), 0, "提交完 HEAD 要对上工作区");
        // 已经推过的快照不用再推
        assert_eq!(push_latest(&work, 5).unwrap(), None, "没有新快照时应当跳过推送");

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
        let tracked = run(Some(&work), &["ls-tree", "-r", "--name-only", &first.tag], Duration::from_secs(30)).unwrap();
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
        let remote_count = remote_tags.lines().filter(|l| l.contains("refs/tags/snap-")).count();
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
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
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
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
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
        assert!(fresh.ok && !fresh.skipped, "清空后必须能打出新快照：{fresh:?}");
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
        assert!(tracked.contains("a.md") && tracked.contains("b.md"), "新快照要是完整的一份：{tracked}");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn purge_remote_clears_cloud_only_and_next_push_is_first() {
        let root = scratch("purge");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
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
        assert_eq!(pushed_tag(&work), "", "「已推送」标记要抹掉，否则下次不会推");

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
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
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
            target.join(".desktopdocs").join("cache").join("window-state.json"),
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
        fs::write(target.join(".desktopdocs").join("desktopdocs.cfg"), b"onboarding-only").unwrap();
        clear_onboarding_scaffold(&target).unwrap();
        assert!(!target.join(".desktopdocs").exists(), "只有引导设置也应当能清掉");

        // 有真正的库：一点都不能动
        fs::create_dir_all(target.join(".desktopdocs").join("cache")).unwrap();
        fs::write(target.join(".desktopdocs").join("library.db"), b"real-db").unwrap();
        fs::write(target.join(".desktopdocs").join("cache").join("window-state.json"), b"{}").unwrap();
        clear_onboarding_scaffold(&target).unwrap();
        assert!(target.join(".desktopdocs").join("library.db").exists(), "真库不能被清理");
        assert!(
            target.join(".desktopdocs").join("cache").join("window-state.json").exists(),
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
        assert!(!looks_offline("fatal: repository 'https://github.com/a/b.git/' not found"));
    }

    #[test]
    fn unreachable_remote_counts_as_offline() {
        let root = scratch("offline");
        let remote = root.join("remote.git");
        let work = root.join("vault");
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();
        clone(remote.to_str().unwrap(), &work).unwrap();
        // 127.0.0.1:1 一定拒绝连接：不用真的拔网线也能验证「离线就跳过」
        remote_set(&work, "http://127.0.0.1:1/vault.git").unwrap();
        assert!(remote_offline(&work), "连不上的远端应当判成离线");
        let _ = fs::remove_dir_all(&root);
    }
}
