use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/* ------------------------------- 运行 git ------------------------------- */

/// 后台跑的命令行工具一律不给窗口：CREATE_NO_WINDOW 只影响它自己，
/// 子进程继承「没有控制台」的状态，所以 git 及其派生的小工具也不会闪黑框。
pub(super) fn hide(c: &mut Command) {
    #[cfg(windows)]
    {
        c.creation_flags(CREATE_NO_WINDOW);
    }
}

pub(super) fn command(dir: Option<&Path>) -> Command {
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

pub(super) fn lossy(mut b: Vec<u8>) -> String {
    if b.len() > 6000 {
        let tail = b.split_off(b.len() - 6000);
        b = tail;
    }
    String::from_utf8_lossy(&b).to_string()
}

pub(super) fn tail_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(n);
    lines[from..].join("\n")
}

/// 跑一条 git 命令：成功返回 stdout，失败返回 stderr 的最后几行
pub(super) fn run(dir: Option<&Path>, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut cmd = command(dir);
    for a in args {
        cmd.arg(a);
    }
    run_command(cmd, timeout).map_err(|e| friendly(&e))
}

/// 真正执行命令；错误保持 git 原文，调用方可以据此判断是不是网络问题。
pub(super) fn run_command(mut cmd: Command, timeout: Duration) -> Result<String, String> {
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
pub(super) fn looks_offline(msg: &str) -> bool {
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
pub(super) fn friendly(msg: &str) -> String {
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
        return format!(
            "SSH 密钥没配好（这台机器上没有对得上的 key）。换成 HTTPS 地址，或先把 key 加进 GitHub。\n{msg}"
        );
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
