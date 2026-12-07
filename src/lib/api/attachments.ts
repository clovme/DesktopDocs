import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { Attachment, AttachmentDocGroup, DocRef } from "../types";
import { isTauri } from "./base";
import { mem } from "./demo";

/** 附件列表（含每个附件被多少篇文档引用的计数） */
export async function listAttachments(): Promise<Attachment[]> {
  if (!isTauri) return [...mem.attach];
  return invoke<Attachment[]>("list_attachments");
}

/** 这个附件都被哪些文档引用了（按路径排序） */
export async function attachmentDocs(id: string, name: string): Promise<DocRef[]> {
  if (!isTauri) return [];
  return invoke<DocRef[]>("attachment_docs", { id, name });
}

/** 附件库「按文章」视图：每篇真正引用过附件的文档，以及它用到的附件 id */
export async function attachmentGroups(): Promise<AttachmentDocGroup[]> {
  if (!isTauri) {
    const groups: AttachmentDocGroup[] = [];
    for (const [path, content] of Object.entries(mem.files)) {
      const ids = mem.attach
        .filter((a) => {
          if (a.id && (content.includes(`docimg://@${a.id}`) || content.includes(`docimg.localhost/att/${a.id}`))) {
            return true;
          }
          return content.includes(`attachments/${a.name}`);
        })
        .map((a) => a.id)
        .filter((id): id is string => !!id);
      if (!ids.length) continue;
      groups.push({
        path,
        title: content.match(/^#\s+(.+)$/m)?.[1]?.trim() || path.split("/").pop()?.replace(/\.md$/i, "") || path,
        mtime: 1763968800,
        ids,
      });
    }
    return groups;
  }
  return invoke<AttachmentDocGroup[]>("attachment_groups");
}

/** 清理所有零引用的附件，返回被删掉的名称 */
export async function purgeOrphanAttachments(): Promise<string[]> {
  if (!isTauri) return [];
  return invoke<string[]>("purge_orphan_attachments");
}

export async function importAttachments(paths: string[]): Promise<Attachment[]> {
  if (!isTauri) {
    const added: Attachment[] = [];
    paths.forEach((p) => {
      const name = p.split(/[\\/]/).pop()!;
      const a: Attachment = {
        path: `attachments/${name}`,
        name,
        size: 1024 * 512,
        kind: /\.(png|jpg|jpeg|gif|webp|svg)$/i.test(name) ? "image" : /\.(mp4|mov|webm)$/i.test(name) ? "video" : /\.pdf$/i.test(name) ? "pdf" : "other",
        mtime: Math.floor(Date.now() / 1000),
        rel: `attachments/${name}`,
      };
      mem.attach.unshift(a);
      added.push(a);
    });
    return added;
  }
  return invoke<Attachment[]>("import_attachments", { paths });
}

/** 预览前先把附件在后台解密进缓存，避免 docimg 协议线程里现解大文件卡住窗口 */
export async function prepareAttachment(rel: string): Promise<void> {
  if (!isTauri) return;
  await invoke("prepare_attachment", { path: rel });
}

/** 剪贴板图片：字节直接入库，返回带 id 的附件 */
export async function importAttachmentBytes(name: string, bytes: number[]): Promise<Attachment> {
  if (!isTauri) {
    const a: Attachment = {
      id: `demo${Date.now().toString(36)}`,
      path: `docimg://@demo`,
      name,
      size: bytes.length,
      kind: "image",
      mtime: Math.floor(Date.now() / 1000),
      rel: `docimg://@demo`,
    };
    mem.attach.unshift(a);
    return a;
  }
  return invoke<Attachment>("import_attachment_bytes", { name, data: bytes });
}

/** 选择本地 Markdown 文件 */
export async function pickMarkdownFiles(): Promise<string[]> {
  if (!isTauri) return ["D:\\Downloads\\外部文档.md"];
  const picked = await open({
    multiple: true,
    title: "选择要导入的 Markdown 文件",
    filters: [{ name: "Markdown 文档", extensions: ["md", "markdown", "txt"] }],
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** 把本地 Markdown 复制进文档库，返回相对路径 */
export async function importDocs(paths: string[], dir: string): Promise<string[]> {
  if (!isTauri) {
    const out: string[] = [];
    paths.forEach((p, i) => {
      const name = p.split(/[\\/]/).pop() || `导入文档 ${i + 1}.md`;
      const path = dir ? `${dir}/${name}` : name;
      mem.files[path] = `# ${name.replace(/\.md$/i, "")}\n\n（从本地导入的演示内容）\n`;
      out.push(path);
    });
    return out;
  }
  return invoke<string[]>("import_docs", { paths, dir });
}

export async function pickFiles(): Promise<string[]> {
  if (!isTauri) return [];
  const picked = await open({
    multiple: true,
    title: "选择要导入的文件",
    filters: [
      { name: "所有文件", extensions: ["*"] },
      { name: "图片", extensions: ["png", "jpg", "jpeg", "gif", "webp", "svg"] },
    ],
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

export async function deleteAttachment(path: string): Promise<void> {
  if (!isTauri) {
    mem.attach = mem.attach.filter((a) => a.path !== path);
    return;
  }
  await invoke("delete_attachment", { path });
}

/** 附件在 WebView 里的可加载地址（由 Rust 的 docimg 协议从数据库取 BLOB） */
export function attachmentUrl(id: string): string {
  if (!isTauri) return "";
  return `http://docimg.localhost/att/${id}`;
}

/** 从 docimg 协议读取附件明文（供 Word 预览等前端解析器使用） */
export async function fetchAttachmentBlob(id: string): Promise<Blob> {
  const res = await fetch(attachmentUrl(id));
  if (!res.ok) throw new Error(`附件读取失败（${res.status}）`);
  return res.blob();
}

/** docimg://@id → 可直接放进 <img src> 的地址；其它相对路径退回 asset 协议 */
export async function resolveAsset(rel: string): Promise<string> {
  const m = /^docimg:\/\/@?([A-Za-z0-9_-]+)$/.exec(rel);
  if (m) return attachmentUrl(m[1]);
  if (!isTauri) return "";
  try {
    const abs = await invoke<string>("resolve_path", { path: rel });
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    return convertFileSrc(abs);
  } catch {
    return "";
  }
}

/** 把附件二进制写到任意路径（导出图片用） */
export async function writeAttachmentFile(id: string, dest: string): Promise<void> {
  if (!isTauri) return;
  await invoke("write_attachment_file", { id, dest });
}

/** 附件预览缓存：解密出来的明文只放在 %LOCALAPPDATA%\DesktopDocs\preview */
export interface PreviewCacheStats {
  bytes: number;
  files: number;
}

const EMPTY_PREVIEW: PreviewCacheStats = { bytes: 0, files: 0 };

export async function attachmentCacheInfo(): Promise<PreviewCacheStats> {
  if (!isTauri) return EMPTY_PREVIEW;
  return invoke<PreviewCacheStats>("attachment_cache_info");
}

export async function attachmentCacheClear(): Promise<PreviewCacheStats> {
  if (!isTauri) return EMPTY_PREVIEW;
  return invoke<PreviewCacheStats>("attachment_cache_clear");
}
