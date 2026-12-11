//! 关键流程端到端自测：解锁、恢复密钥、快照恢复。
//!
//! 不走界面，而是把真实模块串起来跑一遍：真 SQLCipher 库、真 recovery.bin、
//! 真 git 仓库 / 远端。任何一环（口令校验、rekey、快照内容）坏了都会在这里露出来。
//!
//! 只在带 sqlcipher 特性时编译：这些流程全都建立在「库是密文」这个前提上。

#![cfg(all(test, feature = "sqlcipher"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::db::{self, Library};
use crate::git;
use crate::recovery;

const PASSWORD: &str = "correct horse battery staple";

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dd_e2e_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// 建一个本地裸仓库当「远端」，不碰网络
fn init_bare(path: &Path) {
    let status = std::process::Command::new("git")
        .args(["init", "--bare"])
        .arg(path)
        .status()
        .expect("调用 git 失败：本机需要安装 Git for Windows");
    assert!(status.success(), "git init --bare 失败");
}

#[test]
fn unlock_flow_creates_encrypted_vault_and_rejects_wrong_password() {
    let root = scratch("unlock");
    let vault = root.join("vault");
    let db_path = vault.join(".desktopdocs").join("library.db");

    // 1) 第一次设置密码：新库直接用口令建成密文库，并写入一篇文档
    {
        let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
        lib.put_doc("笔记/解锁.md", "# 能锁能开").unwrap();
        lib.checkpoint().unwrap();
    }
    assert!(db_path.is_file(), "库文件应当落在 .desktopdocs/library.db");
    assert!(!db::is_plain_db(&db_path), "设置密码后不应还是明文库");

    // 2) 正确密码打开：内容原样都在
    {
        let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
        assert_eq!(
            lib.doc_content("笔记/解锁.md").as_deref(),
            Some("# 能锁能开")
        );
    }

    // 3) 错误密码必须打不开
    assert!(
        Library::open_with_pass(&db_path, "wrong-password").is_err(),
        "错误密码竟然打开了库"
    );

    // 4) 库文件里不该出现正文明文
    let raw = fs::read(&db_path).unwrap();
    assert!(
        !raw.windows("能锁能开".len())
            .any(|w| w == "能锁能开".as_bytes()),
        "库文件里出现了正文明文"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn recovery_key_resets_forgotten_password_end_to_end() {
    let root = scratch("recovery");
    let meta = root.join(".desktopdocs");
    fs::create_dir_all(&meta).unwrap();
    let db_path = meta.join("library.db");

    {
        let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
        lib.put_doc("笔记/找回.md", "# 忘了密码也不怕").unwrap();
        lib.checkpoint().unwrap();
    }

    // 开启恢复密钥（commands::recovery_enable 走的就是这四步）
    let (shown, bytes) = recovery::generate();
    recovery::save(&meta, &recovery::seal(PASSWORD, &bytes).unwrap()).unwrap();
    assert!(recovery::status(&meta).enabled);

    // 用户在锁屏页重新输入密钥：大小写 / 连字符都无所谓
    let typed = shown.to_lowercase();
    let parsed = recovery::normalize_key(&typed).unwrap();
    let loaded = recovery::load(&meta).unwrap();
    let old = recovery::open_password(&loaded, &parsed).unwrap();
    assert_eq!(old.as_str(), PASSWORD);

    // 用解出来的旧密码整库 rekey（commands::recovery_unlock 的核心一步）
    let new_password = "brand-new-password";
    db::convert_file(&db_path, Some(old.as_str()), Some(new_password)).unwrap();
    drop(old);

    // 旧密码失效，新密码能开，正文还在
    assert!(
        Library::open_with_pass(&db_path, PASSWORD).is_err(),
        "rekey 之后旧密码不该还能用"
    );
    {
        let lib = Library::open_with_pass(&db_path, new_password).unwrap();
        assert_eq!(
            lib.doc_content("笔记/找回.md").as_deref(),
            Some("# 忘了密码也不怕")
        );
    }

    // 用一次就换新密钥：旧记录删掉、新记录包的是新密码
    assert!(recovery::remove(&meta));
    let (new_shown, new_bytes) = recovery::generate();
    recovery::save(&meta, &recovery::seal(new_password, &new_bytes).unwrap()).unwrap();
    assert!(recovery::status(&meta).enabled);
    let reloaded = recovery::load(&meta).unwrap();
    let parsed_new = recovery::normalize_key(&new_shown).unwrap();
    assert_eq!(
        recovery::open_password(&reloaded, &parsed_new)
            .unwrap()
            .as_str(),
        new_password
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn restore_snapshot_keeps_encrypted_library_readable() {
    if !git::probe().installed {
        eprintln!("跳过：本机没装 git");
        return;
    }
    let root = scratch("restore");
    let remote = root.join("remote.git");
    let work = root.join("vault");
    init_bare(&remote);
    git::clone(remote.to_str().unwrap(), &work).unwrap();

    // 1) 在一个加密库里写文档，然后打快照并推到「远端」
    let db_path = work.join(".desktopdocs").join("library.db");
    {
        let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
        lib.put_doc("笔记/备份.md", "# 快照里的密文").unwrap();
        lib.checkpoint().unwrap();
    }
    let first = git::snapshot(&work, true, 5, "v1").unwrap();
    assert!(!first.skipped, "第一次备份不该被跳过");
    assert!(first.files > 0, "快照里应该有文件");

    // 2) 恢复到新文件夹：绝不覆盖当前正在用的库
    let dest = root.join("restored");
    git::restore_snapshot(&work, &first.tag, &dest).unwrap();

    // 3) 恢复出来的库用同一个密码能直接打开，正文没丢
    let restored_db = dest.join(".desktopdocs").join("library.db");
    assert!(restored_db.is_file(), "快照里应当有 library.db");
    let lib = Library::open_with_pass(&restored_db, PASSWORD).unwrap();
    assert_eq!(
        lib.doc_content("笔记/备份.md").as_deref(),
        Some("# 快照里的密文")
    );
    drop(lib);

    // 4) 恢复到当前库必须被拒绝
    assert!(
        git::restore_snapshot(&work, &first.tag, &work).is_err(),
        "恢复目标不该允许是当前数据文件夹"
    );

    // 清理时给 git 一点时间释放文件句柄
    std::thread::sleep(Duration::from_millis(100));
    let _ = fs::remove_dir_all(&root);
}
