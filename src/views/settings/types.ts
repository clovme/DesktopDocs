/** 设置页左侧导航 */
export type SettingsNavId =
  | "general"
  | "appearance"
  | "editor"
  | "preview"
  | "extensions"
  | "speech"
  | "index"
  | "storage"
  | "sync"
  | "security"
  | "keys"
  | "about"
  | "api";

export interface SettingsNav {
  id: SettingsNavId;
  name: string;
  icon: string;
}

export const SETTINGS_NAVS: SettingsNav[] = [
  { id: "appearance", name: "外观", icon: "sun" },
  { id: "editor", name: "编辑器", icon: "pen" },
  { id: "preview", name: "附件", icon: "clip" },
  { id: "extensions", name: "扩展", icon: "sigma" },
  { id: "speech", name: "语音", icon: "volume" },
  { id: "index", name: "索引", icon: "search" },
  { id: "general", name: "通用", icon: "settings" },
  { id: "storage", name: "存储与数据", icon: "disk" },
  { id: "sync", name: "备份", icon: "refresh" },
  { id: "api", name: "接口", icon: "api" },
  { id: "security", name: "安全与加密", icon: "shield" },
  { id: "keys", name: "快捷键", icon: "list" },
  { id: "about", name: "关于", icon: "info" },
];
