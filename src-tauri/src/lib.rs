// DesktopDocs · Tauri 后端
//
// 数据模型：SQLite（.desktopdocs/library.db）只存元数据，正文与附件二进制落在数据文件夹里，
// 每个文件用「库内 salt + 文件 id」派生密钥加密（与数据库密码无关，换密码不用重写文件）。
//   documents/      正文存储：<文件夹>/<文档 id>.dd（AES-256-GCM 密文）
//   attachments/    附件存储：年/月/日/<附件 id>.dd（密文）
//   .desktopdocs/   library.db；应用内预览只在内存里解密，唯一会落盘的明文是
//                   「用系统程序打开」的临时副本，放在 %LOCALAPPDATA%\DesktopDocs\preview

mod api;
mod app;
mod brand;
mod commands;
mod cred;
mod db;
mod docfile;
mod dpapi;
mod export;
mod fonts;
mod git;
mod recovery;
mod settings_store;
mod state;
mod tts;
mod types;
mod util;

// 关键流程端到端自测（只在测试 + 加密特性下编译）
#[cfg(all(test, feature = "sqlcipher"))]
mod e2e;
// 大库性能基准（#[ignore]，手动跑）
#[cfg(all(test, feature = "sqlcipher"))]
mod perf;

pub use state::AppState;
pub use types::*;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use tauri::{Emitter, Manager};

use app::hotkeys::register_hotkeys;
use app::window::{hide_main, read_window_state, save_window_state, show_main, toggle_main};
use fonts::fonts_dir;
use state::{REFS_CACHE, REFS_DIRTY, SEARCH_INDEX_BUILDING};
use util::{
    GIT_BUSY, checkpoint_lib, load_attachment_cached, machine_name, media_response, read_settings,
    remember_git, with_lib, write_settings,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        // 单例：重复启动时聚焦已有窗口；带 .md 参数（双击关联文件）就开预览窗口
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            match app::mdwin::path_from_args(&argv) {
                Some(path) => {
                    // 回调在主线程上，建窗口得换个线程发起（见 mdwin::open_md_window 的说明）
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = app::mdwin::open_at(&handle, &path) {
                            eprintln!("打开 md 预览失败：{e}");
                        }
                    });
                }
                None => show_main(app),
            }
        }))
        // 全局快捷键：按下就分派——截图那条去截图，其余切换主窗口
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri_plugin_global_shortcut::{Shortcut, ShortcutState};
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let s = read_settings(app);
                    let is_shot = s
                        .hotkey_shot
                        .trim()
                        .parse::<Shortcut>()
                        .map(|sc| &sc == shortcut)
                        .unwrap_or(false);
                    if is_shot {
                        let _ = tauri_plugin_shot::start(app, "region");
                    } else {
                        toggle_main(app);
                    }
                })
                .build(),
        )
        // 窗口位置 / 尺寸 / 最大化状态由 setup 里自己读写，
        // 存在 %LOCALAPPDATA%\DesktopDocs\window-state.json，不放进数据文件夹。
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // 截图：冻结帧覆盖层 + 整窗吸附都在插件里（crates/tauri-plugin-shot），
        // 宿主只留入口（快捷键 / 托盘 / 设置项）和「插入文档」的落点。
        .plugin(tauri_plugin_shot::init())
        // 字体直连：@font-face 的 src 走 http://appfont.localhost/<file>.woff2
        .register_uri_scheme_protocol("appfont", |ctx, req| {
            let dir = fonts_dir(ctx.app_handle());
            let name = req.uri().path().trim_start_matches('/').to_string();
            let safe = !name.is_empty()
                && !name.contains('/')
                && !name.contains('\\')
                && !name.contains("..");
            let found = if safe {
                fs::read(dir.join(&name)).ok()
            } else {
                None
            };
            match found {
                Some(bytes) => {
                    let mime = if name.ends_with(".woff2") {
                        "font/woff2"
                    } else if name.ends_with(".otf") {
                        "font/otf"
                    } else if name.ends_with(".woff") {
                        "font/woff"
                    } else {
                        "font/ttf"
                    };
                    tauri::http::Response::builder()
                        .header("Content-Type", mime)
                        // @font-face 跨源取值（dev 下页面在 localhost:1420）必须有 CORS 头
                        .header("Access-Control-Allow-Origin", "*")
                        .header("Cache-Control", "max-age=31536000")
                        .body(bytes)
                        .unwrap()
                }
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(b"font not found".to_vec())
                    .unwrap(),
            }
        })
        // 图片直连：docimg://@<id> 在 WebView 里走 http://docimg.localhost/att/<id>
        // 视频播放器要边下边播 / 拖动进度，必须支持 HTTP Range（206），
        // 否则 WebView 会倾向整段下载，卡住首帧和 seek。
        .register_uri_scheme_protocol("docimg", |ctx, req| {
            // fetch/XHR 带 Range 头会先发 OPTIONS 预检；视频元素本身不预检，
            // 但 mpegts.js 等脚本播放器走 XHR，需要这里放行 Range。
            if req.method() == tauri::http::Method::OPTIONS {
                return tauri::http::Response::builder()
                    .status(204)
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
                    .header("Access-Control-Allow-Headers", "Range, Content-Type")
                    .header("Access-Control-Max-Age", "86400")
                    .body(Vec::new())
                    .unwrap();
            }
            let path = req.uri().path().trim_start_matches('/').to_string();
            let id = path
                .rsplit('/')
                .next()
                .unwrap_or(&path)
                .trim_start_matches('@')
                .to_string();
            let state = ctx.app_handle().state::<AppState>();
            let range_header = req
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string);
            let method = req.method().clone();
            // 超过「预览内存上限」的大附件：解密到预览缓存，之后从磁盘按 Range 读
            let limit = crate::util::preview_memory_limit(ctx.app_handle());
            if let Some((_, size, _)) = crate::util::attachment_meta(&state, &id) {
                if size > limit {
                    if let Some((mime, file)) = crate::util::materialize_preview(&state, &id) {
                        return crate::util::media_response_from_file(
                            &mime,
                            &file,
                            &method,
                            range_header.as_deref(),
                        );
                    }
                    // 落盘失败就退回内存预览，不至于直接 404
                }
            }
            // 先看缓存：同一段视频拖动进度会连续发很多 Range 请求，
            // 每次都重新读密文 + AES 解密整份，31MB 的文件会明显卡首帧。
            let cached = state
                .att_cache
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .filter(|(cid, _, _)| cid == &id)
                .map(|(_, mime, bytes)| (mime, bytes));
            if let Some((mime, bytes)) = cached {
                return media_response(&mime, bytes.as_slice(), &method, range_header.as_deref());
            }

            // 缓存没命中时才现解。视频/文档预览会先调 prepare_attachment 在后台解好，
            // 走到这里通常已经是内存命中；直接给图片等小附件留一条兜底路径。
            match load_attachment_cached(&state, &id) {
                Some((mime, arc)) => {
                    media_response(&mime, arc.as_slice(), &method, range_header.as_deref())
                }
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(b"attachment not found".to_vec())
                    .unwrap(),
            }
        });

    // 屏蔽 WebView 自带的系统快捷键，让窗口表现得像个真桌面程序：
    //   F5 / Ctrl+R / Ctrl+F5 / Shift+F5 —— 重载页面（会丢当前编辑状态）
    //   Ctrl+P —— 打印、Ctrl+U —— 查看源码、Ctrl+O —— 打开文件、Ctrl+J —— 下载列表
    //   F7 —— 光标浏览、右键菜单
    // 打包后再关掉 DevTools（Ctrl+Shift+I）；开发时留着，不然没法调试。
    {
        use tauri_plugin_prevent_default::{Builder as PdBuilder, Flags};
        #[allow(unused_mut)]
        let mut flags = Flags::RELOAD
            | Flags::PRINT
            | Flags::SOURCE
            | Flags::OPEN
            | Flags::DOWNLOADS
            | Flags::CARET_BROWSING
            | Flags::CONTEXT_MENU
            // Ctrl+F / Ctrl+G / F3：编辑器自己做文内查找，不能让 WebView 弹自带的查找条
            | Flags::FIND;
        #[cfg(not(debug_assertions))]
        {
            flags = flags | Flags::DEV_TOOLS;
        }
        let mut pd = PdBuilder::new().with_flags(flags);
        // WebView2 的 Ctrl+F 查找条是浏览器级加速键，光靠页面的 preventDefault 拦不住，
        // 得在 WebView2 设置里把浏览器加速键整个关掉，按键才会交回页面自己处理。
        #[cfg(target_os = "windows")]
        {
            use tauri_plugin_prevent_default::PlatformOptions;
            pd = pd.platform(PlatformOptions::new().browser_accelerator_keys(false));
        }
        builder = builder.plugin(pd.build());
    }

    builder
        .manage(AppState::default())
        .setup(|app| {
            // 无边框窗口加系统阴影
            window_shadows_v2::set_shadows(app, true);

            // 老版本语音缓存是明文 mp3，升级后直接清掉
            tts::clean_legacy_plaintext();
            // 附件预览已搬到 %LOCALAPPDATA%，这里清掉旧版留在数据文件夹里的明文副本
            util::clean_preview_cache();

            // 老默认键位 Alt+Shift+D 迁到 Ctrl+Shift+D；只动还是旧默认的那批设置，
            // 用户自己另选过的组合保持原样。迁移后后端和前端读到的是同一个值。
            let startup_settings = {
                let mut s = read_settings(app.handle());
                if s.hotkey_toggle.trim() == "Alt+Shift+D" {
                    s.hotkey_toggle = "Ctrl+Shift+D".into();
                    let _ = write_settings(app.handle(), &s);
                }
                s
            };
            if !startup_settings.vault_path.trim().is_empty() {
                util::clean_legacy_vault_cache(std::path::Path::new(
                    startup_settings.vault_path.trim(),
                ));
            }

            // 双击 / 拖拽 .md 启动：只弹预览窗口，主窗口先不露头
            // （主窗口留在托盘里，用快捷键或托盘照样能叫出来）
            let startup_md = {
                let args: Vec<String> = std::env::args().collect();
                app::mdwin::path_from_args(&args)
            };
            let mut opened_preview = false;
            if let Some(path) = startup_md {
                match app::mdwin::open_at(app.handle(), &path) {
                    Ok(()) => opened_preview = true,
                    Err(e) => eprintln!("打开 md 窗口失败：{e}"),
                }
            }

            // 先恢复上次的位置和尺寸，再把窗口显示出来：
            // 窗口在配置里默认隐藏，避免“先看到居中的窗口、再跳去上次位置”。
            if let Some(win) = app.get_webview_window("main") {
                if let Some(st) = read_window_state(app.handle()) {
                    if st.width > 0 && st.height > 0 {
                        let _ = win.set_size(tauri::PhysicalSize::new(st.width, st.height));
                        let _ = win.set_position(tauri::PhysicalPosition::new(st.x, st.y));
                    }
                    if st.maximized {
                        let _ = win.maximize();
                    }
                }
                // 上次的位置不在任何显示器上（比如拔掉了副屏），或者第一次启动，就居中；
                // 位置虽然在屏内、但窗口右/下缘超出工作区时，把它推回可见区域。
                let monitors = win.available_monitors().unwrap_or_default();
                let size = win.outer_size().unwrap_or_default();
                let pos = win.outer_position().unwrap_or_default();
                let cx = pos.x + size.width as i32 / 2;
                let cy = pos.y + size.height as i32 / 2;
                let mon = monitors
                    .iter()
                    .find(|m| {
                        let mp = m.position();
                        let ms = m.size();
                        cx >= mp.x
                            && cy >= mp.y
                            && cx < mp.x + ms.width as i32
                            && cy < mp.y + ms.height as i32
                    })
                    .cloned()
                    .or_else(|| win.current_monitor().ok().flatten())
                    .or_else(|| win.primary_monitor().ok().flatten());
                match mon {
                    Some(m) => {
                        let wa = m.work_area();
                        let max_x = wa.position.x + wa.size.width as i32 - size.width as i32;
                        let max_y = wa.position.y + wa.size.height as i32 - size.height as i32;
                        let x = pos.x.clamp(wa.position.x, max_x.max(wa.position.x));
                        let y = pos.y.clamp(wa.position.y, max_y.max(wa.position.y));
                        if x != pos.x || y != pos.y {
                            let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
                        }
                    }
                    None => {
                        let _ = win.center();
                    }
                }
                // 这次是来开 md 预览的：主窗口先藏着，别抢焦点
                if !opened_preview {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }

            // ---- 托盘：左键切换显示/隐藏，右键出菜单 ----
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

                let show_i = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
                let hide_i = MenuItem::with_id(app, "hide", "隐藏到托盘", true, None::<&str>)?;
                let shot_i = MenuItem::with_id(app, "shot", "截图", true, None::<&str>)?;
                let shot_full_i =
                    MenuItem::with_id(app, "shot_full", "全屏截图", true, None::<&str>)?;
                let sep = tauri::menu::PredefinedMenuItem::separator(app)?;
                let quit_i = MenuItem::with_id(
                    app,
                    "quit",
                    format!("退出{}", brand::APP_NAME),
                    true,
                    None::<&str>,
                )?;
                let menu = Menu::with_items(
                    app,
                    &[&show_i, &hide_i, &shot_i, &shot_full_i, &sep, &quit_i],
                )?;

                let mut tray = TrayIconBuilder::with_id("deskdocs-tray")
                    .tooltip(brand::APP_NAME)
                    .menu(&menu)
                    // 左键直接切显示，菜单留给右键
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, e| match e.id.as_ref() {
                        "show" => show_main(app),
                        "hide" => hide_main(app),
                        "shot" => {
                            let _ = tauri_plugin_shot::start(app, "region");
                        }
                        "shot_full" => {
                            let _ = tauri_plugin_shot::start(app, "full");
                        }
                        "quit" => {
                            save_window_state(app);
                            app.exit(0)
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            toggle_main(tray.app_handle());
                        }
                    });
                // 用窗口图标当托盘图标（打包后同样是这个 M 字标）
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                tray.build(app)?;
                // 设置里选了隐藏托盘图标：先建好再收起，后面切开关不用重建
                if startup_settings.hide_tray_icon {
                    if let Some(t) = app.tray_by_id("deskdocs-tray") {
                        let _ = t.set_visible(false);
                    }
                }
            }

            // ---- 截图插件：告诉它藏谁、截图前藏不藏、回车默认去哪 ----
            tauri_plugin_shot::set_main_window("main");
            tauri_plugin_shot::set_default_action(&startup_settings.shot_default_action);
            tauri_plugin_shot::set_hide_window(startup_settings.shot_hide_window);

            // ---- 全局快捷键：读设置里的组合，启动即注册 ----
            if let Err(e) = register_hotkeys(
                app.handle(),
                &startup_settings.hotkey_toggle,
                &startup_settings.hotkey_shot,
            ) {
                eprintln!("全局快捷键注册失败：{e}");
            }

            // ---- 全文索引开关：按设置决定后台是否建索引 ----
            db::set_search_index_enabled(read_settings(app.handle()).search_index_enabled);
            SEARCH_INDEX_BUILDING.store(db::search_index_enabled(), Ordering::SeqCst);

            // ---- 附件引用后台统计：脏了就重算，算完推给前端 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        if !REFS_DIRTY.load(Ordering::SeqCst) {
                            continue;
                        }
                        let st = handle.state::<AppState>();
                        // 库还没开 / 还没解锁时先跳过，等下次再试
                        let Ok(counts) = with_lib(&handle, &st, |l| Ok(l.ref_counts())) else {
                            continue;
                        };
                        if let Ok(mut c) = REFS_CACHE.lock() {
                            *c = Some(counts.clone());
                        }
                        REFS_DIRTY.store(false, Ordering::SeqCst);
                        let _ = handle.emit("attachment-refs", counts);
                    }
                });
            }

            // ---- 全文索引后台对账：只处理指纹变过的文档，未变跳过 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        if !db::search_index_enabled() {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        }
                        let st = handle.state::<AppState>();
                        let Ok(plan) = with_lib(&handle, &st, |l| l.search_index_plan()) else {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        };
                        if plan.is_idle() {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        }
                        SEARCH_INDEX_BUILDING.store(true, Ordering::SeqCst);
                        // 每篇都单独取一次库锁，避免大库建索引期间把界面操作全堵住
                        for id in plan.stale.iter().take(24) {
                            let _ = with_lib(&handle, &st, |l| l.drop_stale_index(id));
                        }
                        for id in plan.pending.iter().take(24) {
                            let _ = with_lib(&handle, &st, |l| l.index_doc_by_id(id));
                        }
                    }
                });
            }

            // ---- 本地接口服务：进程内常驻，127.0.0.1 随机端口；开关只管放不放行 ----
            api::start(app.handle().clone());

            // ---- git：本机自动提交（清掉「未备份」、顺便做变化检测）+ 按间隔把新快照推上去 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let mut last_commit: Option<std::time::Instant> = None;
                    let mut last_push: Option<std::time::Instant> = None;
                    // 检测到离线后先安静一阵，别每 15 秒都去撞一次网络
                    let mut offline_until: Option<std::time::Instant> = None;
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(15));
                        let s = read_settings(&handle);
                        // 引导还没走完时库里可能连 library.db 都还没有：这时候提交只会
                        // 把一份空配置推到远端，等用户真正开始使用后再让自动备份接管。
                        if !s.git_enabled || !s.git_auto_commit || !s.onboarded {
                            continue;
                        }
                        let dir = PathBuf::from(s.vault_path.trim());
                        if !git::looks_syncable(&dir) {
                            continue;
                        }

                        // 1) 本机提交：有改动就提，最多 30 秒一次（不提就永远显示「未备份」）
                        let commit_due = last_commit
                            .map(|t| t.elapsed() >= std::time::Duration::from_secs(30))
                            .unwrap_or(true);
                        if commit_due && git::dirty_now(&dir) > 0 {
                            if GIT_BUSY.swap(true, Ordering::SeqCst) {
                                continue;
                            }
                            let keep = s.git_keep_snapshots;
                            let msg = git::commit_message(&machine_name());
                            checkpoint_lib(&handle);
                            let out = git::snapshot(&dir, false, keep, &msg);
                            GIT_BUSY.store(false, Ordering::SeqCst);
                            last_commit = Some(std::time::Instant::now());
                            match out {
                                Ok(o) if !o.skipped => {
                                    remember_git(o.ok, false, &o.message);
                                    let _ = handle.emit("git-sync", o);
                                }
                                Ok(_) => {}
                                Err(e) => remember_git(false, false, &e),
                            }
                        }

                        // 2) 推送：只有「有新快照还没推」才动网络，没变化直接跳过
                        if !s.git_auto_push || s.git_sync_minutes == 0 {
                            continue;
                        }
                        let gap = std::time::Duration::from_secs(s.git_sync_minutes as u64 * 60);
                        if let Some(t) = last_push {
                            if t.elapsed() < gap {
                                continue;
                            }
                        }

                        let now = std::time::Instant::now();
                        if let Some(t) = offline_until {
                            if now < t {
                                continue;
                            }
                        }
                        // 没有未推送的新快照就不碰网络；有的话先做一次 10 秒轻量探测
                        if !git::has_pending_push(&dir) {
                            last_push = Some(now);
                            continue;
                        }
                        if git::remote_offline(&dir) {
                            // 只在刚掉线时记一条安静的状态，别把每次探测都写成错误
                            if offline_until.is_none() {
                                remember_git(
                                    true,
                                    true,
                                    "当前网络不可用，自动推送已暂缓；本机快照仍然保存",
                                );
                            }
                            offline_until = Some(now + std::time::Duration::from_secs(180));
                            continue;
                        }
                        offline_until = None;

                        if GIT_BUSY.swap(true, Ordering::SeqCst) {
                            continue;
                        }
                        let keep = s.git_keep_snapshots;
                        let r = git::push_latest(&dir, keep);
                        GIT_BUSY.store(false, Ordering::SeqCst);
                        last_push = Some(std::time::Instant::now());
                        match r {
                            Ok(Some(tag)) => {
                                remember_git(true, false, &format!("已把快照 {tag} 推到远端"));
                                let out = git::SnapshotOutcome {
                                    ok: true,
                                    pushed: true,
                                    tag,
                                    ..Default::default()
                                };
                                let _ = handle.emit("git-sync", out);
                            }
                            Ok(None) => {}
                            Err(e) => remember_git(false, false, &e),
                        }
                    }
                });
            }

            Ok(())
        })
        // 关窗 = 收进托盘（设置里可改成真退出）；托盘「退出」走 app.exit，不经过这里
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                // 临时编辑窗口点了叉就真的关掉，别跟着主窗口一起收进托盘
                if window.label() != "main" {
                    return;
                }
                save_window_state(window.app_handle());
                if read_settings(window.app_handle()).close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            tauri::WindowEvent::Destroyed => {
                if window.label() != "main" {
                    app::mdwin::forget(window.label());
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings::load_settings,
            commands::settings::save_settings,
            commands::tts::tts_segments,
            commands::tts::tts_synthesize_piece,
            commands::tts::tts_cache_info,
            commands::tts::tts_clear_cache,
            commands::tts::tts_trim_cache,
            commands::tts::tts_preview,
            commands::fonts::list_fonts,
            commands::fonts::fonts_dir_path,
            commands::vault::default_vault_path,
            commands::vault::data_dirs,
            commands::vault::prepare_data_dir,
            commands::git::git_probe,
            commands::git::git_repo_state,
            commands::git::git_clone,
            commands::git::git_snapshot_now,
            commands::git::git_snapshots,
            commands::git::git_restore_snapshot,
            commands::git::git_remote_set,
            commands::git::git_purge_remote,
            commands::git::git_last_sync,
            commands::vault::path_exists,
            commands::vault::open_vault,
            commands::vault::scan_tree,
            commands::docs::read_doc,
            commands::docs::ensure_welcome_doc,
            commands::docs::search_docs,
            commands::docs::search_index_status,
            commands::docs::set_search_index_enabled,
            commands::docs::rebuild_search_index,
            commands::docs::write_doc,
            commands::docs::write_text_file,
            commands::docs::write_binary_file,
            commands::export::export_doc_html,
            commands::export::export_doc_pdf,
            commands::attachments::write_attachment_file,
            commands::vault::fs_exists,
            commands::docs::create_doc,
            commands::docs::create_dir,
            commands::docs::import_docs,
            commands::docs::rename_path,
            commands::docs::set_doc_tags,
            commands::docs::set_doc_star,
            commands::docs::set_doc_api,
            commands::api_server::api_clients,
            commands::api_server::api_client_new,
            commands::api_server::api_client_rename,
            commands::api_server::api_client_delete,
            commands::api_server::api_status,
            commands::docs::set_doc_api_copy,
            commands::docs::set_doc_api_download,
            commands::docs::move_path,
            commands::docs::delete_path,
            commands::attachments::list_attachments,
            commands::attachments::import_attachments,
            commands::attachments::import_attachment_bytes,
            commands::attachments::prepare_attachment,
            commands::attachments::delete_attachment,
            commands::attachments::open_attachment,
            commands::attachments::attachment_cache_info,
            commands::attachments::attachment_cache_clear,
            commands::attachments::save_attachment,
            commands::export::export_docs,
            commands::export::export_folder,
            commands::attachments::attachment_refs,
            commands::attachments::attachment_docs,
            commands::attachments::attachment_groups,
            commands::attachments::purge_orphan_attachments,
            commands::drafts::draft_save,
            commands::drafts::draft_get,
            commands::drafts::draft_clear,
            commands::security::vault_probe,
            commands::security::unlock_db,
            commands::security::verify_db_password,
            commands::security::encrypt_db,
            commands::security::change_db_password,
            commands::security::lock_db,
            commands::recovery::recovery_status,
            commands::recovery::recovery_enable,
            commands::recovery::recovery_regenerate,
            commands::recovery::recovery_disable,
            commands::recovery::recovery_unlock,
            commands::security::cred_get,
            commands::security::cred_set,
            commands::security::cred_clear,
            commands::security::security_get,
            commands::security::security_set,
            commands::vault::resolve_path,
            commands::vault::vault_stats,
            commands::vault::reveal_path,
            commands::vault::open_path,
            app::hotkeys::set_toggle_hotkey,
            app::hotkeys::set_shot_hotkey,
            app::mdwin::open_md_window,
            app::mdwin::read_md_window,
            app::mdwin::save_md_window,
            app::mdwin::save_md_image,
            app::mdwin::import_md_images,
            app::mdwin::reveal_md_file,
            app::window::set_tray_icon_visible,
            app::autostart::autostart_enabled,
            app::autostart::set_autostart
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            // 退出时把附件预览解出来的明文一起清掉
            if let tauri::RunEvent::Exit = event {
                util::clean_preview_cache();
            }
        });
}
