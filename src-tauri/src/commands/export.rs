use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::export;
use crate::state::AppState;
use crate::types::SyncReport;
use crate::util::{vault_root, with_lib};

/// 导出进度推给前端（导出在后台线程跑，界面照常能用）
pub(crate) fn emit_export(app: &AppHandle, kind: &str, stage: &str, pct: u8) {
    let _ = app.emit(
        "export-progress",
        serde_json::json!({ "kind": kind, "stage": stage, "pct": pct }),
    );
}

#[derive(serde::Deserialize)]
pub(crate) struct MermaidSvg {
    source: String,
    svg: String,
}

/// 渲染成一份自带样式的 HTML：正文里的 docimg://@id 会解密成 base64 内联，发给别人也不掉图
pub(crate) fn render_doc_html(
    app: &AppHandle,
    state: &State<AppState>,
    path: &str,
    title: &str,
    md: &str,
    mermaid: &[MermaidSvg],
    kind: &str,
) -> Result<String, String> {
    let root = vault_root(app, state)?;
    emit_export(app, kind, "读取正文", 6);
    with_lib(app, state, |l| {
        let md = if md.trim().is_empty() {
            l.doc_content(path)
                .ok_or_else(|| "读不到这篇文档的正文".to_string())?
        } else {
            md.to_string()
        };
        emit_export(app, kind, "排版", 14);
        let body = export::md_to_html(&md);
        let cards = export::attachment_cards(&body, |id| {
            l.attachment_by_id(id).map(|row| export::AttachMeta {
                name: row.name.clone(),
                ext: row.ext.clone(),
                size: row.size,
                mime: row.mime.clone(),
            })
        });
        let pairs: Vec<(String, String)> = mermaid
            .iter()
            .map(|m| (m.source.clone(), m.svg.clone()))
            .collect();
        let body = export::mermaid_blocks(&cards, &pairs);
        let total = body.matches("docimg://").count().max(1) as u32;
        let mut done = 0u32;
        let body = export::inline_images(&body, |id| {
            let row = l.attachment_by_id(id)?;
            let bytes = l.attachment_bytes(&root, id)?;
            let mime = if row.mime.trim().is_empty() {
                export::mime_of(&row.name)
            } else {
                row.mime.clone()
            };
            done += 1;
            let pct = 14 + ((done * 58) / total) as u8;
            emit_export(app, kind, &format!("整理图片 {done}/{total}"), pct.min(72));
            Some((mime, bytes))
        });
        emit_export(app, kind, "套用样式", 74);
        Ok(export::page(title, &body))
    })
}

/// 导出单篇为 HTML（单文件，图片内联）
#[tauri::command]
pub(crate) async fn export_doc_html(
    app: AppHandle,
    path: String,
    title: String,
    dest: String,
    md: String,
    mermaid: Vec<MermaidSvg>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let html = render_doc_html(&app, &state, &path, &title, &md, &mermaid, "html")?;
        emit_export(&app, "html", "写出文件", 88);
        let p = PathBuf::from(&dest);
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::write(p, html).map_err(|e| format!("写文件失败：{e}"))?;
        emit_export(&app, "html", "完成", 100);
        Ok(())
    })
    .await
    .map_err(|e| format!("导出线程异常：{e}"))?
}

/// 导出单篇为 PDF（同一份 HTML 交给本机 Edge 无头打印）
#[tauri::command]
pub(crate) async fn export_doc_pdf(
    app: AppHandle,
    path: String,
    title: String,
    dest: String,
    md: String,
    mermaid: Vec<MermaidSvg>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let html = render_doc_html(&app, &state, &path, &title, &md, &mermaid, "pdf")?;
        emit_export(&app, "pdf", "正在打印 PDF（十几秒）", 78);
        export::html_to_pdf(&html, Path::new(&dest))?;
        emit_export(&app, "pdf", "完成", 100);
        Ok(())
    })
    .await
    .map_err(|e| format!("导出线程异常：{e}"))?
}

/// 导出成可读 Markdown：正文解密成 <dest>/<原路径>.md，附件解密成 <dest>/attachments/<id><扩展名>
#[tauri::command]
pub(crate) fn export_docs(
    app: AppHandle,
    state: State<AppState>,
    dest: String,
) -> Result<SyncReport, String> {
    let dest = PathBuf::from(dest);
    if dest.as_os_str().is_empty() {
        return Err("没有选择导出目录".into());
    }
    let (docs, files) = with_lib(&app, &state, |l| l.export_bundle(&dest))?;
    Ok(SyncReport {
        docs: docs as u64,
        files: files as u64,
    })
}

/// 只导出一个文件夹：<dest>/<文件夹名>/<文件夹内相对路径>.md，附件收在同一个文件夹里
#[tauri::command]
pub(crate) fn export_folder(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    dest: String,
) -> Result<SyncReport, String> {
    let dest = PathBuf::from(dest);
    if dest.as_os_str().is_empty() {
        return Err("没有选择导出目录".into());
    }
    let (docs, files) = with_lib(&app, &state, |l| l.export_folder(&path, &dest))?;
    Ok(SyncReport {
        docs: docs as u64,
        files: files as u64,
    })
}
