//! 单篇文档导出：Markdown → 自带样式的 HTML，或再交给本机 Edge 打成 PDF。
//! 图片在正文里是 `docimg://@id`，导出时按附件解密后转成 base64 内联，文件可以直接发给别人。
//! Mermaid / 文件附件卡片由前端先渲染，这里只负责把源码块替换成渲染好的内容。

use base64::Engine as _;
use pulldown_cmark::{Options, Parser, html};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 导出附件卡片要用的元信息（文件名、大小、扩展名、MIME）
pub struct AttachMeta {
    pub name: String,
    pub ext: String,
    pub size: i64,
    pub mime: String,
}

/// 打印与屏幕共用的正文样式：中文字体优先、行距偏松、代码块和表格都收在版心内
const CSS: &str = r#"
* { box-sizing: border-box; }
@page { size: A4; margin: 20mm 18mm; }
body {
  margin: 0;
  color: #1b1b1f;
  background: #ffffff;
  font-family: "Microsoft YaHei", "PingFang SC", "Noto Sans SC", "Source Han Sans SC", "Segoe UI", sans-serif;
  font-size: 15px;
  line-height: 1.85;
  -webkit-font-smoothing: antialiased;
}
.page { max-width: 760px; margin: 0 auto; padding: 40px 28px 64px; }
h1, h2, h3, h4, h5, h6 { font-weight: 600; line-height: 1.35; margin: 1.6em 0 .6em; }
h1 { font-size: 26px; margin-top: 0; letter-spacing: .01em; }
h2 { font-size: 21px; padding-bottom: 6px; border-bottom: 1px solid #ececef; }
h3 { font-size: 18px; }
h4 { font-size: 16px; }
h5, h6 { font-size: 15px; color: #4a4a52; }
p { margin: .75em 0; }
a { color: #2f6fed; text-decoration: none; border-bottom: 1px solid rgba(47, 111, 237, .35); }
strong { font-weight: 600; }
blockquote {
  margin: 1em 0;
  padding: .2em 0 .2em 1em;
  border-left: 3px solid #d9d9de;
  color: #4d4d55;
}
ul, ol { padding-left: 1.6em; margin: .7em 0; }
li { margin: .3em 0; }
hr { border: 0; border-top: 1px solid #e6e6ea; margin: 1.8em 0; }
img { max-width: 100%; height: auto; border-radius: 4px; display: block; margin: 1em auto; }
code {
  font-family: "JetBrains Mono", Consolas, "Courier New", monospace;
  font-size: .92em;
  background: #f4f4f6;
  padding: .12em .35em;
  border-radius: 4px;
}
pre {
  background: #f7f7f9;
  border: 1px solid #ececef;
  border-radius: 8px;
  padding: 12px 14px;
  overflow-x: auto;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
}
pre code { background: none; padding: 0; font-size: 13px; }
table { border-collapse: collapse; width: 100%; margin: 1em 0; font-size: 14px; }
th, td { border: 1px solid #e4e4e8; padding: 7px 10px; text-align: left; vertical-align: top; }
th { background: #f7f7f9; font-weight: 600; }
thead th { white-space: nowrap; }
figure { margin: 1em 0; }
figcaption { text-align: center; font-size: 12px; color: #85858e; }
.dd-diagram { margin: 1.2em 0; text-align: center; break-inside: avoid; }
.dd-diagram svg { max-width: 100%; height: auto; }
.dd-attach {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 1em 0;
  padding: 10px 12px;
  border: 1px solid #e4e4e8;
  border-radius: 8px;
  background: #fbfbfc;
  break-inside: avoid;
}
/* 正文里附件链接之间原本带硬换行，换成卡片后那行空行要收掉 */
.dd-attach + br { display: none; }
.dd-attach-ic {
  flex: none;
  width: 34px;
  height: 34px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 7px;
  background: #eef2ff;
  color: #2f6fed;
  font-size: 10px;
  font-weight: 700;
  letter-spacing: .02em;
}
.dd-attach-ic.doc { background: #eaf1fb; color: #2b579a; }
.dd-attach-ic.xls { background: #e8f6ee; color: #1e7d46; }
.dd-attach-ic.ppt { background: #fff0e8; color: #c0501a; }
.dd-attach-ic.img { background: #f3ecff; color: #6b46c1; }
.dd-attach-ic.media { background: #ffeef4; color: #b8325c; }
.dd-attach-ic.code { background: #e8f7f7; color: #0f6f6f; }
.dd-attach-tx { min-width: 0; }
.dd-attach-name { display: block; font-size: 13.5px; font-weight: 600; color: #232329; word-break: break-all; }
.dd-attach-meta { display: block; margin-top: 2px; font-size: 11.5px; color: #85858e; }
.task-list-item { list-style: none; margin-left: -1.2em; }
.task-list-item input { margin-right: .5em; }
@media print {
  .page { max-width: none; padding: 0; }
  a { color: #1b1b1f; border-bottom: 0; }
  pre { white-space: pre-wrap; }
  img, table, pre { break-inside: avoid; }
}
"#;

/// Markdown 转 HTML 片段（开表格 / 任务列表 / 删除线 / 脚注）
pub fn md_to_html(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_SMART_PUNCTUATION);
    let parser = Parser::new_ext(md, opts);
    let mut out = String::with_capacity(md.len() * 2);
    html::push_html(&mut out, parser);
    out
}

/// 把 Markdown 里的附件链接 `[文件名](docimg://@id)` 换成静态附件卡片。
/// 找不到元信息时原样保留，后面的 inline_images 仍会兜底。
pub fn attachment_cards<F>(source: &str, mut meta_of: F) -> String
where
    F: FnMut(&str) -> Option<AttachMeta>,
{
    let open = "<p><a href=\"docimg://@";
    let mut out = String::with_capacity(source.len());
    let mut pos = 0;
    while let Some(rel) = source[pos..].find(open) {
        let start = pos + rel;
        let id_start = start + open.len();
        let Some(id_len) = source[id_start..].find('"') else {
            break;
        };
        let id = &source[id_start..id_start + id_len];
        let Some(close_rel) = source[start..].find("</a></p>") else {
            break;
        };
        let end = start + close_rel + "</a></p>".len();

        out.push_str(&source[pos..start]);
        match meta_of(id) {
            Some(meta) => out.push_str(&attachment_card(&meta)),
            None => out.push_str(&source[start..end]),
        }
        pos = end;
    }
    out.push_str(&source[pos..]);
    out
}

/// 把 ```mermaid 代码块换成前端预渲染好的 SVG；没匹配上就保留源码块
pub fn mermaid_blocks(source: &str, svgs: &[(String, String)]) -> String {
    let mut map = HashMap::new();
    for (src, svg) in svgs {
        map.insert(src.trim(), svg);
    }

    let open = "<pre><code class=\"language-mermaid\">";
    let mut out = String::with_capacity(source.len());
    let mut pos = 0;
    while let Some(rel) = source[pos..].find(open) {
        let start = pos + rel;
        let body_start = start + open.len();
        let Some(body_len) = source[body_start..].find("</code></pre>") else {
            break;
        };
        let body_end = body_start + body_len;
        let end = body_end + "</code></pre>".len();

        out.push_str(&source[pos..start]);
        let diagram = unescape_html(&source[body_start..body_end]);
        match map.get(diagram.trim()) {
            Some(svg) => {
                out.push_str("<figure class=\"dd-diagram\">");
                out.push_str(svg);
                out.push_str("</figure>");
            }
            None => out.push_str(&source[start..end]),
        }
        pos = end;
    }
    out.push_str(&source[pos..]);
    out
}

fn attachment_card(meta: &AttachMeta) -> String {
    let (class, label) = attach_kind(meta);
    format!(
        "<div class=\"dd-attach\"><span class=\"dd-attach-ic {class}\">{}</span>\
<span class=\"dd-attach-tx\"><span class=\"dd-attach-name\">{}</span>\
<span class=\"dd-attach-meta\">{} · {}</span></span></div>",
        esc(&label),
        esc(&meta.name),
        esc(&label),
        human_size(meta.size)
    )
}

fn attach_kind(meta: &AttachMeta) -> (&'static str, String) {
    let mime = meta.mime.to_ascii_lowercase();
    let ext = meta.ext.trim_start_matches('.').to_ascii_lowercase();
    if mime.starts_with("image/") {
        return ("img", "IMG".into());
    }
    if mime.starts_with("video/") {
        return ("media", "VID".into());
    }
    if mime.starts_with("audio/") {
        return ("media", "AUD".into());
    }
    match ext.as_str() {
        "doc" | "docx" | "docm" | "rtf" => ("doc", "DOC".into()),
        "xls" | "xlsx" | "xlsm" | "csv" => ("xls", "XLS".into()),
        "ppt" | "pptx" | "pptm" => ("ppt", "PPT".into()),
        "rs" | "py" | "ts" | "tsx" | "js" | "jsx" | "css" | "html" | "htm" | "json" | "toml"
        | "yaml" | "yml" | "sh" | "c" | "cpp" | "h" | "java" | "go" => {
            ("code", ext.to_ascii_uppercase())
        }
        _ => ("", ext.to_ascii_uppercase()),
    }
}

fn human_size(size: i64) -> String {
    let n = size.max(0) as f64;
    if n >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", n / (1024.0 * 1024.0 * 1024.0))
    } else if n >= 1024.0 * 1024.0 {
        format!("{:.1} MB", n / (1024.0 * 1024.0))
    } else if n >= 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else {
        format!("{:.0} B", n)
    }
}

fn unescape_html(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// 超大截图缩到 1400px 宽：PDF / HTML 不至于几十 MB，屏幕上看不出差别
fn shrink_image(mime: &str, bytes: Vec<u8>) -> (String, Vec<u8>) {
    let m = mime.to_ascii_lowercase();
    if !m.starts_with("image/") || m.contains("svg") || m.contains("gif") {
        return (mime.to_string(), bytes);
    }
    let Ok(img) = image::load_from_memory(&bytes) else {
        return (mime.to_string(), bytes);
    };
    let (w, h) = (img.width(), img.height());
    if w <= 1400 {
        return (mime.to_string(), bytes);
    }
    let nh = ((h as u64 * 1400) / w as u64).max(1) as u32;
    let small = img.resize(1400, nh, image::imageops::FilterType::Triangle);
    let mut out = Vec::new();
    if small.color().has_alpha() {
        if small
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .is_ok()
            && !out.is_empty()
        {
            return ("image/png".to_string(), out);
        }
    } else {
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
        if enc.encode_image(&small).is_ok() && !out.is_empty() {
            return ("image/jpeg".to_string(), out);
        }
    }
    (mime.to_string(), bytes)
}

/// 把正文里的 `docimg://@id` 换成 data URI（resolve 返回 (mime, 明文)）
pub fn inline_images<F>(source: &str, mut resolve: F) -> String
where
    F: FnMut(&str) -> Option<(String, Vec<u8>)>,
{
    let prefix = "docimg://";
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < source.len() {
        if source[i..].starts_with(prefix) {
            let mut j = i + prefix.len();
            if source[j..].starts_with('@') {
                j += 1;
            }
            let start = j;
            while j < source.len() {
                let c = source.as_bytes()[j];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                    j += 1;
                } else {
                    break;
                }
            }
            let id = &source[start..j];
            if !id.is_empty() {
                if let Some((mime, bytes)) = resolve(id) {
                    let (mime, bytes) = shrink_image(&mime, bytes);
                    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                    out.push_str(&format!("data:{mime};base64,{b64}"));
                    i = j;
                    continue;
                }
            }
            out.push_str(prefix);
            i += prefix.len();
            continue;
        }
        let c = source[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// 完整网页：自带样式，图片已是 data URI，单文件即可分享
pub fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{}</title><style>{CSS}</style></head><body><div class=\"page\">{}</div></body></html>",
        esc(title),
        body
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 按附件文件名猜 MIME（库里 mime 为空时兜底）
pub fn mime_of(name: &str) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// 用本机 Edge 的 headless 打印把 HTML 打成 PDF（不弹窗、不要页眉页脚）
pub fn html_to_pdf(html: &str, dest: &Path) -> Result<(), String> {
    let edge = find_edge().ok_or_else(|| {
        "没有找到 Microsoft Edge，暂时没法导出 PDF（HTML 导出不受影响）".to_string()
    })?;
    if let Some(dir) = dest.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("desktopdocs-pdf-{stamp}"));
    fs::create_dir_all(&tmp).map_err(|e| format!("建临时目录失败：{e}"))?;
    let src = tmp.join("doc.html");
    fs::write(&src, html).map_err(|e| format!("写临时文件失败：{e}"))?;

    let status = Command::new(&edge)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-pdf-header-footer")
        .arg(format!("--user-data-dir={}", tmp.join("profile").display()))
        .arg(format!("--print-to-pdf={}", dest.display()))
        .arg(file_url(&src))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("启动 Edge 失败：{e}"))?;

    let ok = fs::metadata(dest).map(|m| m.len() > 0).unwrap_or(false);
    let _ = fs::remove_dir_all(&tmp);
    if ok {
        return Ok(());
    }
    Err(if status.success() {
        "PDF 没有生成，换个位置再试一次".to_string()
    } else {
        format!("Edge 打印失败（{status}）")
    })
}

fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let enc = s
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23");
    format!("file:///{enc}")
}

fn find_edge() -> Option<PathBuf> {
    let mut roots: Vec<String> = Vec::new();
    if let Ok(v) = std::env::var("ProgramFiles(x86)") {
        roots.push(v);
    }
    if let Ok(v) = std::env::var("ProgramFiles") {
        roots.push(v);
    }
    if let Ok(v) = std::env::var("LOCALAPPDATA") {
        roots.push(v);
    }
    for root in roots {
        let p = Path::new(&root).join("Microsoft/Edge/Application/msedge.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# 标题\n\n正文 **加粗**，带 *斜体*。\n\n## 表格\n\n| 列 A | 列 B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\n- [x] 已完成\n- [ ] 未完成\n";

    #[test]
    fn markdown_renders_core_blocks() {
        let body = md_to_html(SAMPLE);
        assert!(body.contains("<h1>"));
        assert!(body.contains("<table>"));
        assert!(body.contains("<code"));
        assert!(body.contains("type=\"checkbox\""));
    }

    #[test]
    fn attachment_links_become_cards() {
        let body = md_to_html("前文\n\n[项目说明.pdf](docimg://@abc)\n\n后文\n");
        let out = attachment_cards(&body, |id| {
            assert_eq!(id, "abc");
            Some(AttachMeta {
                name: "项目说明.pdf".into(),
                ext: ".pdf".into(),
                size: 65_536,
                mime: "application/pdf".into(),
            })
        });
        assert!(out.contains("class=\"dd-attach\""));
        assert!(out.contains("项目说明.pdf"));
        assert!(out.contains("PDF · 64 KB"));
        assert!(!out.contains("docimg://@abc"), "附件链接应该已经被卡片替换");
        // 找不到元信息时不要丢正文
        let keep = attachment_cards(&body, |_| None);
        assert!(keep.contains("项目说明.pdf"));
        assert!(keep.contains("docimg://@abc"));
    }

    #[test]
    fn mermaid_blocks_use_prerendered_svg() {
        let body = md_to_html("```mermaid\ngraph TD\nA --> B\n```\n");
        let out = mermaid_blocks(
            &body,
            &[(
                "graph TD\nA --> B".into(),
                "<svg data-dd=\"ok\"></svg>".into(),
            )],
        );
        assert!(out.contains("<figure class=\"dd-diagram\"><svg data-dd=\"ok\"></svg></figure>"));
        assert!(!out.contains("language-mermaid"), "代码块应该已经被图替换");
        // 没拿到 SVG 时保留源码块
        let keep = mermaid_blocks(&body, &[]);
        assert!(keep.contains("language-mermaid"));
        assert!(keep.contains("graph TD"));
    }

    #[test]
    fn images_become_data_uri() {
        let src = "<p><img src=\"docimg://@a1b2\" alt=\"x\"></p>";
        let out = inline_images(src, |id| {
            assert_eq!(id, "a1b2");
            Some(("image/png".into(), vec![1u8, 2, 3]))
        });
        assert!(out.contains("data:image/png;base64,AQID"));
        // 找不到附件时保留原样，不要吞字
        let keep = inline_images("<img src=\"docimg://@nope\">", |_| None);
        assert!(keep.contains("docimg://@nope"));
    }

    #[test]
    fn big_screenshot_gets_shrunk() {
        // 噪声图案更接近真实截图，PNG 压不动，才看得出 JPEG 收益
        let mut seed = 7u32;
        let img: image::RgbImage = image::ImageBuffer::from_fn(2000, 1200, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
        });
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (mime, out) = shrink_image("image/png", png.clone());
        assert_eq!(mime, "image/jpeg");
        assert!(out.len() < png.len(), "缩小后反而更大");
        let back = image::load_from_memory(&out).unwrap();
        assert_eq!(back.width(), 1400);

        // 本来就小的图不动
        let small: image::RgbImage = image::ImageBuffer::from_fn(400, 300, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 0])
        });
        let mut small_png = Vec::new();
        small
            .write_to(
                &mut std::io::Cursor::new(&mut small_png),
                image::ImageFormat::Png,
            )
            .unwrap();
        let (m2, b2) = shrink_image("image/png", small_png.clone());
        assert_eq!(m2, "image/png");
        assert_eq!(b2.len(), small_png.len());
    }

    #[test]
    fn edge_prints_a_pdf() {
        let html = page("测试导出", &md_to_html(SAMPLE));
        let out = std::env::temp_dir().join("desktopdocs-test.pdf");
        let _ = fs::remove_file(&out);
        match html_to_pdf(&html, &out) {
            Ok(()) => {
                let len = fs::metadata(&out).unwrap().len();
                assert!(len > 5_000, "PDF 太小：{len}");
                let _ = fs::remove_file(&out);
            }
            // 本机没装 Edge 时跳过，不把测试变成环境问题
            Err(e) => assert!(e.contains("没有找到 Microsoft Edge"), "意外失败：{e}"),
        }
    }

    #[test]
    #[ignore = "要指向真库才跑：DDC_VAULT=库目录 DDC_PWD=数据库密码"]
    // open_with_pass 只在加密构建里存在，普通 cargo test 不编译这条
    #[cfg(feature = "sqlcipher")]
    fn real_vault_exports_pdf_with_images() {
        use crate::db::Library;
        let vault = std::env::var("DDC_VAULT").expect("没给 DDC_VAULT");
        let pwd = std::env::var("DDC_PWD").unwrap_or_default();
        let vault_path = PathBuf::from(&vault);
        let lib =
            Library::open_with_pass(&vault_path.join(".desktopdocs").join("library.db"), &pwd)
                .expect("打不开库");

        let mut done = false;
        for path in lib.doc_paths_under("") {
            let Some(md) = lib.doc_content(&path) else {
                continue;
            };
            if !md.contains("docimg://") {
                continue;
            }
            let mut resolved = 0;
            let body = inline_images(&md_to_html(&md), |id| {
                let row = lib.attachment_by_id(id)?;
                let bytes = lib.attachment_bytes(&vault_path, id)?;
                resolved += 1;
                let mime = if row.mime.trim().is_empty() {
                    mime_of(&row.name)
                } else {
                    row.mime.clone()
                };
                Some((mime, bytes))
            });
            assert!(resolved > 0, "正文有 docimg 但一张也没解析出来：{path}");
            assert!(body.contains("data:image/"), "图片没内联：{path}");
            assert!(!body.contains("docimg://"), "还有没替换掉的引用：{path}");

            let out = std::env::temp_dir().join("desktopdocs-real.pdf");
            let _ = fs::remove_file(&out);
            html_to_pdf(&page("真库导出", &body), &out).expect("PDF 生成失败");
            let len = fs::metadata(&out).unwrap().len();
            println!("doc={path} images={resolved} pdf={len}");
            assert!(len > 5_000, "PDF 太小：{len}");
            let _ = fs::remove_file(&out);
            done = true;
            break;
        }
        assert!(done, "库里没找到带图片的文档，换一篇再看");
    }
}
