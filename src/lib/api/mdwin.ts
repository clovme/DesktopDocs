/**
 * 桌面上的 .md 文件：在独立的临时窗口里当编辑器打开，改完直接写回原文件。
 * 窗口是后端建的（label 形如 md-1），前端这个窗口只负责编辑和保存。
 */
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { isTauri } from "./base";

export interface MdDoc {
  /** 绝对路径 */
  path: string;
  /** 文件名（带扩展名） */
  name: string;
  /** 所在目录，正文里的相对图片按它拼绝对路径 */
  dir: string;
  /** 原文件的 markdown 原文 */
  text: string;
  bytes: number;
  /** 修改时间，Unix 毫秒 */
  modified: number;
  /** 文件读不到了（被移走 / 删掉 / 没权限） */
  missing: boolean;
  /** 超过大小上限：只读了前一段，为避免写坏，这个窗口只读 */
  truncated: boolean;
}

export interface MdSaved {
  bytes: number;
  modified: number;
}

/** 另开一个临时窗口打开这个 .md（已经开着的话把那个窗口抬到前面） */
export async function openMdWindow(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("open_md_window", { path });
}

/** 当前这个窗口该编辑哪份文件（后端按窗口 label 反查） */
export async function readMdWindow(): Promise<MdDoc> {
  if (!isTauri) throw new Error("桌面版才支持");
  return invoke<MdDoc>("read_md_window");
}

/** 把正文写回原文件（后端原子写：先写 .tmp 再改名） */
export async function saveMdWindow(text: string): Promise<MdSaved> {
  if (!isTauri) throw new Error("桌面版才支持");
  return invoke<MdSaved>("save_md_window", { text });
}

/** 粘贴进来的图：字节直接给后端，存到 md 旁边的 `<文件名>.assets/` */
export async function saveMdImage(name: string, bytes: number[]): Promise<string> {
  if (!isTauri) throw new Error("桌面版才支持");
  return invoke<string>("save_md_image", { name, data: bytes });
}

/** 从资源管理器选中的图片：后端读盘、存到旁边，返回正文里要写的相对路径 */
export async function importMdImages(paths: string[]): Promise<string[]> {
  if (!isTauri) return [];
  return invoke<string[]>("import_md_images", { paths });
}

/** 在资源管理器中定位这个文件 */
export async function revealMdFile(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("reveal_md_file", { path });
}

/** 挑一个本地 Markdown 文件（返回绝对路径） */
export async function pickMarkdown(): Promise<string | null> {
  if (!isTauri) return null;
  const picked = await open({
    multiple: false,
    directory: false,
    title: "打开 Markdown 文件",
    filters: [{ name: "Markdown", extensions: ["md", "markdown", "mdown", "mkdn", "mdwn"] }],
  });
  return typeof picked === "string" ? picked : null;
}

/** 挑一张 / 几张本地图片（插图用，返回绝对路径） */
export async function pickImages(): Promise<string[]> {
  if (!isTauri) return [];
  const picked = await open({
    multiple: true,
    directory: false,
    title: "插入图片",
    filters: [{ name: "图片", extensions: ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif"] }],
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}
