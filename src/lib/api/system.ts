import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { isTauri } from "./base";

export async function pickFolder(title = "选择文档库文件夹"): Promise<string | null> {
  if (!isTauri) return "D:\\Docs\\Data";
  const picked = await open({ directory: true, multiple: false, title });
  return typeof picked === "string" ? picked : null;
}

/** 文档 / 文件夹在镜像目录里的绝对路径 */
export async function absPathOf(rel: string): Promise<string> {
  if (!isTauri) return "";
  return invoke<string>("resolve_path", { path: rel });
}

/** 这个绝对路径在磁盘上到底存不存在（文件或文件夹都算） */
export async function fsExists(abs: string): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("fs_exists", { path: abs });
}

/** 挑一张本地图片（自定义背景用），返回绝对路径 */
export async function pickImage(title = "选择背景图片"): Promise<string> {
  if (!isTauri) return "";
  const picked = await open({
    multiple: false,
    directory: false,
    title,
    filters: [{ name: "图片", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "gif", "avif"] }],
  });
  return typeof picked === "string" ? picked : "";
}

/** 本地绝对路径 → 能直接塞进 CSS / <img> 的地址（走 asset 协议，不用 base64） */
export function fileUrl(abs: string): string {
  if (!abs) return "";
  if (!isTauri) return abs.replace(/\\/g, "/");
  try {
    return convertFileSrc(abs);
  } catch {
    return "";
  }
}

/** 重新注册「显示 / 隐藏」全局快捷键；空串表示关掉。返回是否真正注册上 */
export async function setToggleHotkey(accel: string): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("set_toggle_hotkey", { accel });
}

/** 重新注册「截图」全局快捷键；空串表示关掉。返回是否真正注册上 */
export async function setShotHotkey(accel: string): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("set_shot_hotkey", { accel });
}

/** 开一轮截图：region = 框选，full = 光标所在屏整屏。
 *  实现在 crates/tauri-plugin-shot，命令名带插件前缀。 */
export async function startShot(mode: "region" | "full" = "region"): Promise<void> {
  if (!isTauri) return;
  await invoke("plugin:shot|start", { mode });
}

/** 托盘图标显示 / 隐藏；浏览器演示里当成成功 */
export async function setTrayIconVisible(visible: boolean): Promise<void> {
  if (!isTauri) return;
  await invoke("set_tray_icon_visible", { visible });
}

/** 本机是否已登记开机自启（Windows 注册表 Run 项） */
export async function getAutostart(): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("autostart_enabled");
}

/** 打开 / 关闭开机自启，返回最终状态 */
export async function setAutostart(enabled: boolean): Promise<boolean> {
  if (!isTauri) return enabled;
  return invoke<boolean>("set_autostart", { enabled });
}

/** 用系统默认程序打开附件：后端解密后写到 %LOCALAPPDATA%\DesktopDocs\preview 再交给系统（锁定/退出自动清） */
export async function openAttachment(rel: string): Promise<void> {
  if (!isTauri) return;
  await invoke("open_attachment", { path: rel });
}

/** 选择附件另存位置；默认文件名就是附件原名，保留扩展名筛选 */
export async function pickSaveAttachment(defaultName: string): Promise<string | null> {
  if (!isTauri) return null;
  const dot = defaultName.lastIndexOf(".");
  const ext = dot > 0 ? defaultName.slice(dot + 1).toLowerCase() : "";
  const picked = await save({
    title: "附件另存为",
    defaultPath: defaultName,
    ...(ext ? { filters: [{ name: ext.toUpperCase(), extensions: [ext] }] } : {}),
  });
  return typeof picked === "string" ? picked : null;
}

/** 把附件解密后写到用户选的位置；返回最终路径，取消时返回 null */
export async function saveAttachmentAs(rel: string, name: string): Promise<string | null> {
  if (!isTauri) return null;
  const dest = await pickSaveAttachment(name);
  if (!dest) return null;
  await invoke("save_attachment", { path: rel, dest });
  return dest;
}

export async function revealPath(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("reveal_path", { path });
}

export async function openExternal(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("open_path", { path });
}

/** 打开外部链接：走系统的默认浏览器，不经过「文档库路径」那套解析 */
export async function openUrl(url: string): Promise<void> {
  if (!url) return;
  if (!isTauri) {
    window.open(url, "_blank", "noopener");
    return;
  }
  try {
    const opener = await import("@tauri-apps/plugin-opener");
    await opener.openUrl(url);
  } catch {
    await invoke("open_path", { path: url }).catch(() => {});
  }
}
