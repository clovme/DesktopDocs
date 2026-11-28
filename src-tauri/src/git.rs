// DesktopDocs · Git 同步
//
// 只用系统里装好的 git（Git for Windows），不内置 libgit2：
// 私有库的认证交给 git 自己的凭据管理器（GCM 弹窗），应用里不碰账号密码。
//
// 提交范围是整个数据文件夹：library.db、documents/、attachments/ 以及缓存，
// 不写 .gitignore。唯一排除的是 SQLite 的 -wal / -shm / -journal 伴随文件——
// 它们随进程生灭，被别的机器取走只会把库弄坏，所以写在 .git/info/exclude 里
// （仓库私有，不进工作区、不跟着库走）。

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
    pub ahead: u32,
    pub behind: u32,
    pub commit_subject: String,
    pub commit_time: i64,
}

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    /// 整体成功（含「没改动跳过」）
    pub ok: bool,
    /// 本地没有改动、也没东西可推，这次直接跳过
    pub skipped: bool,
    /// 被人抢先了：云端有本机没有的提交，已停手
    pub blocked: bool,
    /// 这次提交了多少处改动
    pub committed: u32,
    pub pushed: bool,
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
            Err(friendly(&detail))
        }
    }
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
    let want = "# 文档笔记：SQLite 的临时伴随文件，跨机器同步会弄坏库\n*-wal\n*-shm\n*-journal\n*.db.lock\n";
    let cur = std::fs::read_to_string(&file).unwrap_or_default();
    if cur.contains("*-wal") {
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

fn upstream(dir: &Path) -> Option<String> {
    run(Some(dir), &["rev-parse", "--abbrev-ref", "@{u}"], Duration::from_secs(20))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn ahead_behind(dir: &Path) -> (u32, u32) {
    if upstream(dir).is_none() {
        return (0, 0);
    }
    match run(Some(dir), &["rev-list", "--left-right", "--count", "HEAD...@{u}"], Duration::from_secs(30)) {
        Ok(s) => {
            let parts: Vec<&str> = s.split_whitespace().collect();
            if parts.len() == 2 {
                (
                    parts[0].parse().unwrap_or(0),
                    parts[1].parse().unwrap_or(0),
                )
            } else {
                (0, 0)
            }
        }
        Err(_) => (0, 0),
    }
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
    let (a, b) = ahead_behind(dir);
    st.ahead = a;
    st.behind = b;
    if let Ok(s) = run(Some(dir), &["log", "-1", "--pretty=format:%s%n%ct"], Duration::from_secs(20)) {
        let mut it = s.lines();
        st.commit_subject = it.next().unwrap_or("").trim().to_string();
        st.commit_time = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    }
    st
}

/* ------------------------------- 克隆 ------------------------------- */

/// 把远端仓库克隆到 target（target 必须不存在或为空）
pub fn clone(url: &str, target: &Path) -> Result<(), String> {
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

    // 空仓库克隆下来没有分支：先定到 main，否则第一次提交会漂
    if let Ok(s) = run(Some(target), &["symbolic-ref", "--short", "HEAD"], Duration::from_secs(20)) {
        if s.trim().is_empty() {
            let _ = run(Some(target), &["symbolic-ref", "HEAD", "refs/heads/main"], Duration::from_secs(20));
        }
    }
    write_exclude(target);
    ensure_identity(target);
    Ok(())
}

/* ------------------------------- 提交 / 推送 ------------------------------- */

fn commit_all(dir: &Path, message: &str) -> Result<(u32, bool), String> {
    let n = dirty_count(dir)?;
    if n == 0 {
        return Ok((0, false));
    }
    run(Some(dir), &["add", "-A"], Duration::from_secs(120))?;
    ensure_identity(dir);
    match run(Some(dir), &["commit", "-m", message], Duration::from_secs(180)) {
        Ok(_) => Ok((n, true)),
        Err(e) => {
            if e.to_lowercase().contains("nothing to commit") {
                Ok((0, false))
            } else {
                Err(e)
            }
        }
    }
}

/// 推之前先 fetch：云端有本机没有的提交就停手，绝不覆盖别人的
fn push(dir: &Path) -> Result<bool, String> {
    let has_remote = run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_remote {
        return Err("这个仓库还没配远端地址，先在设置里填仓库地址。".to_string());
    }
    if upstream(dir).is_none() {
        run(
            Some(dir),
            &["push", "-u", "origin", "HEAD"],
            Duration::from_secs(600),
        )?;
        return Ok(true);
    }
    run(Some(dir), &["fetch", "--quiet", "origin"], Duration::from_secs(600))?;
    let behind = {
        let (_, b) = ahead_behind(dir);
        b
    };
    if behind > 0 {
        return Err(format!(
            "BEHIND:{behind}",
        ));
    }
    run(Some(dir), &["push"], Duration::from_secs(600))?;
    Ok(true)
}

fn split_behind(msg: &str) -> Option<u32> {
    msg.strip_prefix("BEHIND:").and_then(|n| n.trim().parse::<u32>().ok())
}

/// 一条龙：有改动就提交，配了推送就推；没改动直接跳过
pub fn sync(dir: &Path, push_enabled: bool, message: &str) -> Result<SyncOutcome, String> {
    if !is_repo(dir) {
        return Err("这个数据文件夹还不是 git 仓库。在「设置 › 同步」里重新配置一次。".to_string());
    }
    ensure_repo(dir, "")?;

    let (n, committed) = commit_all(dir, message)?;
    let mut out = SyncOutcome {
        ok: true,
        committed: n,
        ..Default::default()
    };
    if !committed {
        let (ahead, _) = ahead_behind(dir);
        if !push_enabled || ahead == 0 {
            out.skipped = true;
            out.message = "本地没有改动，跳过这次同步".to_string();
            return Ok(out);
        }
    }
    if push_enabled {
        match push(dir) {
            Ok(true) => {
                out.pushed = true;
                out.message = if committed {
                    format!("已提交 {n} 处改动并推送到云端")
                } else {
                    "已把本机领先的提交推上去".to_string()
                };
            }
            Ok(false) => {
                out.ok = false;
                out.message = "没能推送（远端没有接受这次推送）".to_string();
            }
            Err(e) => {
                if let Some(behind) = split_behind(&e) {
                    out.ok = false;
                    out.blocked = true;
                    out.message = format!(
                        "云端多出 {behind} 个本机没有的提交，多半是另一台机器刚写过。已经停手，没有覆盖。先点「立即拉取」，拉下来再决定。"
                    );
                    return Ok(out);
                }
                return Err(e);
            }
        }
    } else {
        out.message = format!("已提交 {n} 处改动（没开自动推送）");
    }
    Ok(out)
}

/* ------------------------------- 拉取 ------------------------------- */

pub fn pull(dir: &Path) -> Result<SyncOutcome, String> {
    if !is_repo(dir) {
        return Err("这个数据文件夹还不是 git 仓库。先在「设置 › 同步」里配置仓库地址。".to_string());
    }
    ensure_repo(dir, "")?;
    let has_remote = run(Some(dir), &["remote", "get-url", "origin"], Duration::from_secs(20))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_remote {
        return Err("这个仓库还没配远端地址。".to_string());
    }
    if upstream(dir).is_none() {
        // 还没有跟踪分支：拉一次远端默认分支
        run(Some(dir), &["fetch", "--quiet", "origin"], Duration::from_secs(600))?;
        let head = run(Some(dir), &["symbolic-ref", "--short", "HEAD"], Duration::from_secs(20))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "main".to_string());
        let _ = run(
            Some(dir),
            &["branch", "--set-upstream-to", &format!("origin/{head}")],
            Duration::from_secs(30),
        );
        if upstream(dir).is_none() {
            let mut out = SyncOutcome::default();
            out.ok = true;
            out.message = "云端还没有提交，本地是第一个版本".to_string();
            return Ok(out);
        }
    }

    // 本机有改动就先提交，别让 pull 因为脏工作区直接失败
    let (n, committed) = commit_all(dir, "同步前自动提交本机改动")?;
    run(Some(dir), &["fetch", "--quiet", "origin"], Duration::from_secs(600))?;
    let (_, behind) = ahead_behind(dir);

    if behind == 0 {
        let mut out = SyncOutcome {
            ok: true,
            committed: n,
            ..Default::default()
        };
        out.skipped = !committed;
        out.message = if committed {
            "本机改动已提交；云端没有新内容".to_string()
        } else {
            "已经是最新，没有需要拉的".to_string()
        };
        return Ok(out);
    }

    // 先试快进；不行再普通合并；冲突就回滚，绝不留下半截
    let up = upstream(dir).unwrap_or_else(|| "@{u}".to_string());
    if run(Some(dir), &["merge", "--ff-only", &up], Duration::from_secs(180)).is_err() {
        if run(Some(dir), &["merge", "--no-edit", &up], Duration::from_secs(180)).is_err() {
            let _ = run(Some(dir), &["merge", "--abort"], Duration::from_secs(120));
            return Err(
                "云端和本机都改过同一份文件（多半是 library.db 这种二进制），git 合不了。这次拉取已经回滚，库还是原来的样子。需要人工决定保留哪边。"
                    .to_string(),
            );
        }
    }
    let mut out = SyncOutcome {
        ok: true,
        committed: n,
        ..Default::default()
    };
    out.message = format!("已拉取 {behind} 个提交");
    Ok(out)
}

/* ------------------------------- 其它 ------------------------------- */

pub fn remote_set(dir: &Path, url: &str) -> Result<(), String> {
    ensure_repo(dir, url)
}

pub fn commit_message(machine: &str) -> String {
    format!(
        "同步 · {} · {}",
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

/// 供后台线程用：只要 .git 在就算能同步
pub fn looks_syncable(dir: &Path) -> bool {
    dir.exists() && is_repo(dir)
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
    fn clone_commit_push_pull() {
        let root = scratch("flow");
        let remote = root.join("remote.git");
        let work1 = root.join("vault1");
        let work2 = root.join("vault2");

        // 空裸库当远端
        run(None, &["init", "--bare", remote.to_str().unwrap()], Duration::from_secs(60)).unwrap();

        // 克隆空库 → 写文件 → 提交推送
        clone(remote.to_str().unwrap(), &work1).unwrap();
        fs::create_dir_all(work1.join(".desktopdocs")).unwrap();
        fs::write(work1.join(".desktopdocs").join("library.db"), b"fake-db").unwrap();
        fs::write(work1.join("library.db-wal"), b"wal-temp").unwrap();

        let out = sync(&work1, true, "第一次").unwrap();
        assert!(out.committed >= 1, "应当提交了改动：{out:?}");
        assert!(out.pushed, "应当推送成功：{out:?}");

        // 临时伴随文件被 exclude，不会被提交
        let tracked = run(Some(&work1), &["ls-files"], Duration::from_secs(30)).unwrap();
        assert!(tracked.contains("library.db"), "库文件要进仓库");
        assert!(!tracked.contains("-wal"), "SQLite 的 -wal 不该进仓库");

        // 没改动再同步：直接跳过
        let again = sync(&work1, true, "没改动").unwrap();
        assert!(again.skipped, "没改动应当跳过：{again:?}");

        // 第二台机器克隆下来能看到同一份
        clone(remote.to_str().unwrap(), &work2).unwrap();
        let db = fs::read(work2.join(".desktopdocs").join("library.db")).unwrap();
        assert_eq!(db, b"fake-db");

        // 机器 2 改一笔并推送；机器 1 再改一笔，推送时应当被拦下
        fs::write(work2.join("note.md"), b"from-2").unwrap();
        let o2 = sync(&work2, true, "机器2").unwrap();
        assert!(o2.pushed);

        fs::write(work1.join("note.md"), b"from-1").unwrap();
        let blocked = sync(&work1, true, "机器1").unwrap();
        assert!(blocked.blocked, "云端有新提交时应当停手：{blocked:?}");
        assert!(!blocked.pushed);

        // 拉取后合并，仍能被拦下（同一个文件两边都改 → 冲突回滚）
        let pulled = pull(&work1);
        assert!(pulled.is_err(), "同一个文件两边都改，应当回滚而不是硬合");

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

        fs::write(work.join("a.md"), b"hi").unwrap();
        let st2 = state(&work);
        assert!(st2.dirty >= 1, "新文件应当算未提交：{st2:?}");

        let _ = fs::remove_dir_all(&root);
    }
}
