import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./base";
import { mem } from "./demo";

export async function readDoc(path: string): Promise<string> {
  if (!isTauri) return mem.files[path] ?? "";
  return invoke<string>("read_doc", { path });
}

export async function writeDoc(path: string, content: string): Promise<void> {
  if (!isTauri) {
    mem.files[path] = content;
    return;
  }
  await invoke("write_doc", { path, content });
}

export async function createDoc(dir: string, name: string): Promise<string> {
  if (!isTauri) {
    const p = dir ? `${dir}/${name}` : name;
    mem.files[p] = "";
    return p;
  }
  return invoke<string>("create_doc", { dir, name });
}

export async function createDir(dir: string, name: string): Promise<string> {
  if (!isTauri) {
    const p = dir ? `${dir}/${name}` : name;
    mem.dirs.push(p);
    return p;
  }
  return invoke<string>("create_dir", { dir, name });
}

export async function renamePath(path: string, newName: string): Promise<string> {
  if (!isTauri) {
    const parent = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
    const next = parent ? `${parent}/${newName}` : newName;
    if (mem.files[path] !== undefined) {
      mem.files[next] = mem.files[path];
      delete mem.files[path];
    }
    mem.dirs = mem.dirs.map((d) => (d === path ? next : d.startsWith(`${path}/`) ? next + d.slice(path.length) : d));
    return next;
  }
  return invoke<string>("rename_path", { path, newName });
}

export async function setDocTags(path: string, tags: string[]): Promise<void> {
  if (!isTauri) {
    mem.tags[path] = tags;
    return;
  }
  await invoke("set_doc_tags", { path, tags });
}

export async function setDocStar(path: string, starred: boolean): Promise<void> {
  if (!isTauri) {
    mem.stars[path] = starred;
    return;
  }
  await invoke("set_doc_star", { path, starred });
}

/** 标记 / 取消「可被 API 调用」 */
export async function setDocApi(path: string, api: boolean): Promise<void> {
  if (!isTauri) {
    mem.apis[path] = api;
    return;
  }
  await invoke("set_doc_api", { path, api });
}

/** 单篇文档：允不允许拷走正文 */
export async function setDocApiCopy(path: string, copy: boolean): Promise<void> {
  await invoke("set_doc_api_copy", { path, copy });
}

/** 单篇文档：允不允许下载原文件与附件（附件就是二进制，比拷贝更宽一档） */
export async function setDocApiDownload(path: string, download: boolean): Promise<void> {
  await invoke("set_doc_api_download", { path, download });
}

export async function movePath(path: string, targetDir: string): Promise<string> {
  if (!isTauri) {
    const name = path.split("/").pop()!;
    const next = targetDir ? `${targetDir}/${name}` : name;
    if (mem.files[path] !== undefined) {
      mem.files[next] = mem.files[path];
      delete mem.files[path];
    }
    mem.dirs = mem.dirs.map((d) =>
      d === path ? next : d.startsWith(`${path}/`) ? next + d.slice(path.length) : d
    );
    return next;
  }
  return invoke<string>("move_path", { path, targetDir });
}

export async function deletePath(path: string): Promise<string[]> {
  if (!isTauri) {
    Object.keys(mem.files).forEach((k) => {
      if (k === path || k.startsWith(`${path}/`)) delete mem.files[k];
    });
    mem.dirs = mem.dirs.filter((d) => d !== path && !d.startsWith(`${path}/`));
    return [];
  }
  // 后端顺手回收「只被这篇（这些）文档引用」的附件，返回被一并删掉的附件名
  return invoke<string[]>("delete_path", { path });
}

/** 帮助弹窗用：内置「使用文档」丢了就补一份，返回文档路径 */
export async function ensureWelcomeDoc(): Promise<string> {
  if (!isTauri) return "使用文档/使用文档.md";
  return invoke<string>("ensure_welcome_doc");
}

/** 把前端画好的二进制（data URL）写到用户选好的位置：脑图导出 PNG 用 */
export async function writeBinaryFile(path: string, dataUrl: string): Promise<void> {
  if (!isTauri) return;
  await invoke("write_binary_file", { path, data: dataUrl });
}
