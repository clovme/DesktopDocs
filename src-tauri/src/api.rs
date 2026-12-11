// 本地接口服务：只监听 127.0.0.1，令牌认证，只放出「标记过可被调用」的文档。
//
// 端口每次启动随机，写进 %APPDATA%\com.desktopdocs.app\api.json（不含任何令牌），
// 外部脚本读它拿 base 地址，再用自己那条连接的 ddkey_ 令牌调。
//
// 只读设计：外部要的是「拿一份走」，所以 /v1/docs/content 直接把明文 markdown 交给它，
// 拷贝出去就是对方的副本，改了也不会回流——这里不做双向同步。

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

use crate::AppState;
use crate::util::{config_dir, read_settings, vault_root, with_lib};

static API_PORT: Mutex<Option<u16>> = Mutex::new(None);

/// 「哪些附件可以经接口下载」的缓存：按开放文档的属性指纹失效，最多放 60 秒。
/// 一篇文档带几十张图时，不用为每张图都把全部开放文档重新解密一遍。
static ATT_ALLOW: Mutex<Option<(String, HashSet<String>, Instant)>> = Mutex::new(None);

pub fn port() -> Option<u16> {
    API_PORT.lock().ok().and_then(|g| *g)
}

/// 开 / 关时同步 api.json：关了就删掉，免得外部脚本拿着旧端口和旧令牌一直撞
pub fn sync_state(app: &AppHandle) {
    let s = read_settings(app);
    let dir = config_dir(app);
    let file = dir.join("api.json");
    if s.api_enabled {
        if let Some(p) = port() {
            let _ = std::fs::create_dir_all(&dir);
            let body = json!({
                "app": crate::brand::APP_NAME,
                "base": format!("http://127.0.0.1:{p}"),
                "port": p,
                "version": 1,
                "note": "令牌用「接口 › 连接」里那一条，请求头 Authorization: Bearer <token>",
            });
            let text = serde_json::to_string_pretty(&body).unwrap_or_default();
            let _ = std::fs::write(file, text);
        }
    } else {
        let _ = std::fs::remove_file(file);
    }
}

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(_) => return,
        };
        if let Ok(addr) = listener.local_addr() {
            if let Ok(mut g) = API_PORT.lock() {
                *g = Some(addr.port());
            }
        }
        sync_state(&app);
        for conn in listener.incoming() {
            match conn {
                Ok(s) => {
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let _ = handle(&app, s);
                    });
                }
                Err(_) => continue,
            }
        }
    });
}

/* ------------------------------- 请求解析 ------------------------------- */

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
}

impl Req {
    fn header(&self, k: &str) -> Option<&str> {
        self.headers.get(k).map(|s| s.as_str())
    }
}

fn read_req(s: &mut TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = s.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&buf).to_string();
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    let mut lines = head.split("\r\n");
    let start = lines.next()?;
    let mut parts = start.split_whitespace();
    let method = parts.next()?.to_uppercase();
    let target = parts.next()?.to_string();

    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let mut query = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        query.insert(pct_decode(k), pct_decode(v));
    }

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }

    Some(Req {
        method,
        path: pct_decode(&raw_path),
        query,
        headers,
    })
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/* ------------------------------- 响应 ------------------------------- */

fn send(s: &mut TcpStream, status: u16, ctype: &str, extra: &[(&str, String)], body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        423 => "Locked",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
}

fn send_json(s: &mut TcpStream, status: u16, v: Value) {
    let body = serde_json::to_vec(&v).unwrap_or_default();
    send(s, status, "application/json; charset=utf-8", &[], &body);
}

/// 网页版的壳子：编译时直接嵌进来，不依赖外部文件
const VIEWER_HTML: &str = include_str!("../web/viewer.html");

/// 预览页的公式渲染：KaTeX 的 MathML 输出不需要额外字体与 CSS，直接嵌进二进制
const KATEX_JS: &str = include_str!("../web/katex.min.js");

fn send_katex(s: &mut TcpStream) {
    let body = KATEX_JS.as_bytes();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/javascript; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: public, max-age=86400\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
}

fn send_html(s: &mut TcpStream) {
    send(
        s,
        200,
        "text/html; charset=utf-8",
        &[
            ("X-Frame-Options", "DENY".to_string()),
            (
                "Content-Security-Policy",
                "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; media-src 'self' blob:; frame-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'"
                    .to_string(),
            ),
        ],
        VIEWER_HTML.as_bytes(),
    );
}

fn fail(s: &mut TcpStream, status: u16, msg: &str) {
    send_json(s, status, json!({ "ok": false, "error": msg }));
}

/* ------------------------------- 主流程 ------------------------------- */

fn handle(app: &AppHandle, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(10)))?;
    let req = match read_req(&mut s) {
        Some(r) => r,
        None => {
            fail(&mut s, 400, "请求读不出来");
            return Ok(());
        }
    };

    // 带着 Origin 的一律拒：这挡住了「随便一个网页偷偷调本机接口」
    if req.header("origin").is_some() {
        fail(&mut s, 403, "不接受浏览器页面发起的请求");
        return Ok(());
    }

    if req.method != "GET" {
        fail(&mut s, 405, "只提供 GET（只读接口）");
        return Ok(());
    }

    // 网页版：只是页面代码，不含任何数据，所以不要求令牌（数据接口照旧要）
    let early = req.path.trim_end_matches('/').to_string();
    if early.is_empty() || early == "/index.html" {
        send_html(&mut s);
        return Ok(());
    }
    // 公式渲染脚本：静态资源，不含数据，同样不要求令牌
    if early == "/assets/katex.min.js" {
        send_katex(&mut s);
        return Ok(());
    }

    let enabled = read_settings(app).api_enabled;
    if !enabled {
        fail(&mut s, 403, "接口未开启，请在 设置 › 接口 里打开");
        return Ok(());
    }

    let token = match req.header("authorization") {
        Some(v) => match v.strip_prefix("Bearer ") {
            Some(t) => t.trim().to_string(),
            None => {
                fail(&mut s, 401, "请求头要写 Authorization: Bearer <令牌>");
                return Ok(());
            }
        },
        None => {
            fail(&mut s, 401, "缺少 Authorization: Bearer <令牌>");
            return Ok(());
        }
    };
    if token.is_empty() {
        fail(&mut s, 401, "令牌为空");
        return Ok(());
    }

    // 令牌 → 连接：认不出就是无效 / 已被删。认得就把主机名和 last_seen 记上
    let host = req
        .header("x-host")
        .or_else(|| req.header("user-agent"))
        .unwrap_or("")
        .to_string();
    let state = app.state::<AppState>();
    let client = match with_lib(app, &state, |l| Ok(l.api_client_touch(&token, &host))) {
        Err(e) => {
            fail(&mut s, 423, &e);
            return Ok(());
        }
        Ok(None) => {
            fail(&mut s, 401, "令牌无效，或这条连接已经被删掉了");
            return Ok(());
        }
        Ok(Some(c)) => c,
    };

    let route = req.path.trim_end_matches('/').to_string();
    match route.as_str() {
        "/v1/ping" => {
            send_json(
                &mut s,
                200,
                json!({
                    "ok": true,
                    "app": crate::brand::APP_NAME,
                    "version": 1,
                    "client": { "id": client.id, "name": client.name },
                }),
            );
        }
        "/v1/docs" => {
            let r = with_lib(app, &state, |l| {
                let mut out = Vec::new();
                for d in l.docs().into_iter().filter(|d| d.api != 0) {
                    // 老库可能还没算过指纹：只有这种少数情况才解密一次
                    let hash = if d.hash.is_empty() {
                        hash_of(&l.doc_content(&d.path).unwrap_or_default())
                    } else {
                        short_hash(&d.hash)
                    };
                    out.push(json!({
                        "path": d.path,
                        "name": d.name,
                        "folder": d.folder,
                        "updated": d.mtime,
                        "size": d.size,
                        // 保存时已经算好的内容指纹：列文档时不再为每篇解密一次
                        "hash": hash,
                        "tags": parse_tags(&d.tags),
                        // 只能看属性 / 可以拷正文 / 还可以下载原文件与附件
                        "copy": d.api_copy != 0,
                        "download": d.api_copy != 0 && d.api_download != 0,
                    }));
                }
                Ok(out)
            });
            match r {
                Ok(list) => send_json(
                    &mut s,
                    200,
                    json!({ "ok": true, "count": list.len(), "docs": list }),
                ),
                Err(e) => fail(&mut s, 423, &e),
            }
        }
        "/v1/docs/content" => match doc_payload(app, &state, &req.query) {
            Ok(v) => send_json(&mut s, 200, v),
            Err((code, msg)) => fail(&mut s, code, &msg),
        },
        "/v1/docs/raw" => match doc_flags(app, &state, req.query.get("path")) {
            Err((code, msg)) => fail(&mut s, code, &msg),
            Ok((_, false)) => fail(&mut s, 403, "这篇文档只开放拷贝正文，不提供文件下载"),
            Ok((_, true)) => match doc_payload(app, &state, &req.query) {
                Ok(v) => {
                    let md = v
                        .get("markdown")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    let name = v
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("doc.md")
                        .to_string();
                    let disp = format!(
                        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
                        doc_download_name(&name),
                        url_encode(&name)
                    );
                    send(
                        &mut s,
                        200,
                        "text/markdown; charset=utf-8",
                        &[("Content-Disposition", disp)],
                        md.as_bytes(),
                    );
                }
                Err((code, msg)) => fail(&mut s, code, &msg),
            },
        },
        p if p.starts_with("/v1/attachments/") => {
            let id = p.trim_start_matches("/v1/attachments/").to_string();
            match attachment_bytes(app, &state, &id) {
                Ok(Some((mime, bytes, name))) => {
                    let disp = format!(
                        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
                        ascii_name(&name),
                        url_encode(&name)
                    );
                    send(&mut s, 200, &mime, &[("Content-Disposition", disp)], &bytes);
                }
                Ok(None) => fail(&mut s, 404, "附件不存在，或它不属于任何已标记的文档"),
                Err(e) => fail(&mut s, 423, &e),
            }
        }
        _ => fail(&mut s, 404, "没有这个接口"),
    }
    Ok(())
}

/// 这篇文档的放行程度：(能不能拷正文, 能不能下载原文件/附件)
fn doc_flags(
    app: &AppHandle,
    state: &tauri::State<AppState>,
    path: Option<&String>,
) -> Result<(bool, bool), (u16, String)> {
    let path = match path {
        Some(p) if !p.trim().is_empty() => p.trim().to_string(),
        _ => return Err((400, "缺少 path 参数，例如 ?path=笔记/未命名文档.md".into())),
    };
    let r = with_lib(app, state, |l| {
        let row = l.docs().into_iter().find(|d| d.path == path && d.api != 0);
        Ok(row.map(|d| (d.api_copy != 0, d.api_copy != 0 && d.api_download != 0)))
    });
    match r {
        Err(e) => Err((423, e)),
        Ok(None) => Err((
            404,
            format!("文档不存在，或没有标记成可被 API 调用：{path}"),
        )),
        Ok(Some(v)) => Ok(v),
    }
}

fn doc_payload(
    app: &AppHandle,
    state: &tauri::State<AppState>,
    query: &HashMap<String, String>,
) -> Result<Value, (u16, String)> {
    let (can_copy, can_download) = doc_flags(app, state, query.get("path"))?;
    // links=abs：正文里的 docimg://@id 换成 http 地址（预览 / 在线看图）
    // links=local：换成 attachments/<id><扩展名>（脚本把图片存到 .md 旁边，离线也能看）
    // 不准下载附件时这两种都给不出能用的图，直接退回 raw，别骗人
    let link_mode = if !can_download {
        "raw"
    } else {
        match query.get("links").map(|s| s.as_str()) {
            Some("abs") => "abs",
            Some("local") => "local",
            _ => "raw",
        }
    };
    let path = query
        .get("path")
        .map(|p| p.trim().to_string())
        .unwrap_or_default();

    let r = with_lib(app, state, |l| {
        let row = l.docs().into_iter().find(|d| d.path == path && d.api != 0);
        let row = match row {
            Some(r) => r,
            None => return Ok(None),
        };
        let raw = l.doc_content(&row.path).unwrap_or_default();
        let mut refs: Vec<Value> = Vec::new();
        let mut map: Vec<(String, String, String)> = Vec::new(); // id, ext, 文件名
        if can_download {
            for a in l.attachments().into_iter() {
                if !crate::db::Library::refers_to(&raw, &a) {
                    continue;
                }
                map.push((a.id.clone(), a.ext.clone(), a.name.clone()));
                refs.push(json!({
                    "id": a.id,
                    "name": a.name,
                    "mime": a.mime,
                    "size": a.size,
                    "url": format!("/v1/attachments/{}", a.id),
                    "file": format!("attachments/{}{}", a.id, a.ext),
                }));
            }
        }
        let port = port().unwrap_or(0);
        let body = rewrite_links(&raw, link_mode, port, &map);
        Ok(Some(json!({
            "ok": true,
            "path": row.path,
            "name": row.name,
            "folder": row.folder,
            "title": title_of(&row.name),
            "updated": row.mtime,
            "size": row.size,
            "hash": hash_of(&raw),
            "links": link_mode,
            // 只读：正文照给（能看），但不许复制、不许下载
            "view": true,
            "viewOnly": !can_copy,
            "copy": can_copy,
            "download": can_download,
            "markdown": body,
            "attachments": refs,
            "note": if can_download {
                "正文和图片都给，拿走的是副本，改动不会同步回文档笔记"
            } else if can_copy {
                "能看也能复制正文，图片和原文件不提供；不会同步回文档笔记"
            } else {
                "只读：正文能看，不提供复制与下载，图片也不给"
            },
        })))
    });
    match r {
        Err(e) => Err((423, e)),
        Ok(None) => Err((
            404,
            format!("文档不存在，或没有标记成可被 API 调用：{path}"),
        )),
        Ok(Some(v)) => Ok(v),
    }
}

/// 把正文里的 docimg://@<id> 换成可用的地址；raw 模式原样返回
fn rewrite_links(md: &str, mode: &str, port: u16, atts: &[(String, String, String)]) -> String {
    if mode == "raw" || md.is_empty() {
        return md.to_string();
    }
    let mut out = md.to_string();
    for (id, ext, _name) in atts {
        let from = format!("docimg://@{id}");
        let to = if mode == "abs" {
            if port == 0 {
                continue;
            }
            format!("http://127.0.0.1:{port}/v1/attachments/{id}")
        } else {
            format!("attachments/{id}{ext}")
        };
        out = out.replace(&from, &to);
    }
    out
}

fn attachment_bytes(
    app: &AppHandle,
    state: &tauri::State<AppState>,
    id: &str,
) -> Result<Option<(String, Vec<u8>, String)>, String> {
    // 先看这张图是否属于某篇「可下载」的开放文档
    if !allowed_attachment_ids(app, state)?.contains(id) {
        return Ok(None);
    }
    let root = vault_root(app, state)?;
    let hit = with_lib(app, state, |l| {
        let att = match l.attachment_by_id(id) {
            Some(a) => a,
            None => return Ok(None),
        };
        let bytes = l.attachment_bytes(&root, id);
        Ok(bytes.map(|b| (att.mime.clone(), b, att.name.clone())))
    })?;
    Ok(hit)
}

/// 允许经接口下载的附件 id 集合。
/// 指纹只读 docs 行（路径 / 更新时间 / 开放级别），文档一改或权限一变就重算；
/// 同一份指纹最多缓存 60 秒，避免一篇文档几十张图时反复解密全部开放文档。
fn allowed_attachment_ids(
    app: &AppHandle,
    state: &tauri::State<AppState>,
) -> Result<HashSet<String>, String> {
    let key = with_lib(app, state, |l| {
        let mut key = String::new();
        for d in l.docs().into_iter().filter(|d| d.api != 0) {
            key.push_str(&format!(
                "{}|{}|{}|{};",
                d.path, d.mtime, d.api_copy, d.api_download
            ));
        }
        Ok(key)
    })?;
    if let Ok(g) = ATT_ALLOW.lock() {
        if let Some((k, ids, at)) = g.as_ref() {
            if *k == key && at.elapsed() < Duration::from_secs(60) {
                return Ok(ids.clone());
            }
        }
    }
    let ids = with_lib(app, state, |l| {
        let atts = l.attachments();
        let mut ids = HashSet::new();
        for d in l
            .docs()
            .into_iter()
            .filter(|d| d.api != 0 && d.api_copy != 0 && d.api_download != 0)
        {
            let Some(body) = l.doc_content(&d.path) else {
                continue;
            };
            for a in &atts {
                if crate::db::Library::refers_to(&body, a) {
                    ids.insert(a.id.clone());
                }
            }
        }
        Ok(ids)
    })?;
    if let Ok(mut g) = ATT_ALLOW.lock() {
        *g = Some((key, ids.clone(), Instant::now()));
    }
    Ok(ids)
}

fn short_hash(full: &str) -> String {
    full.chars().take(16).collect()
}

/* ------------------------------- 小工具 ------------------------------- */

fn hash_of(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let d = h.finalize();
    let mut out = String::with_capacity(16);
    for b in d.iter().take(8) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn parse_tags(json_arr: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json_arr).unwrap_or_default()
}

fn title_of(name: &str) -> String {
    name.trim_end_matches(".md")
        .trim_end_matches(".markdown")
        .to_string()
}

fn ascii_name(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let out = out.trim().to_string();
    if out.is_empty() {
        "download".to_string()
    } else {
        out
    }
}

/// 文档另存名：补 .md；附件下载不能用这个，否则图片会变成 xxx.png.md
fn doc_download_name(name: &str) -> String {
    let mut out = ascii_name(name);
    let lower = out.to_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
        out.push_str(".md");
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_download_keeps_own_extension() {
        assert_eq!(ascii_name("photo.png"), "photo.png");
        assert_eq!(ascii_name("report-v2.pdf"), "report-v2.pdf");
        // 空白名也要有个能保存的文件名
        assert_eq!(ascii_name("  "), "download");
    }

    #[test]
    fn doc_download_appends_markdown_ext() {
        assert_eq!(doc_download_name("note"), "note.md");
        assert_eq!(doc_download_name("note.markdown"), "note.markdown");
    }

    #[test]
    fn short_hash_is_16_chars() {
        assert_eq!(short_hash("0123456789abcdef0123").len(), 16);
        assert_eq!(short_hash(""), "");
    }
}

// 触发重编译：viewer.html 内嵌内容

// 触发重编译：viewer.html 内嵌内容

// 触发重编译：viewer.html 内嵌内容

// 触发重编译：viewer.html 内嵌内容

// 触发重编译：viewer.html 内嵌内容

// 触发重编译：viewer.html 内嵌内容
