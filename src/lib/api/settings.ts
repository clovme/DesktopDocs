import { invoke } from "@tauri-apps/api/core";
import type { Settings } from "../types";
import { isTauri } from "./base";
import { mem } from "./demo";

export async function loadSettings(): Promise<Settings> {
  if (!isTauri) {
    // 浏览器演示态也记住设置：扩展开关、主题、外观刷新后不该回到默认
    try {
      const raw = localStorage.getItem("dd.demo.settings");
      if (raw) mem.settings = { ...mem.settings, ...(JSON.parse(raw) as Partial<Settings>) };
    } catch {
      /* 读不到就用内存默认值 */
    }
    return { ...mem.settings };
  }
  return invoke<Settings>("load_settings");
}

export async function saveSettings(s: Settings): Promise<void> {
  if (!isTauri) {
    mem.settings = { ...s };
    try {
      localStorage.setItem("dd.demo.settings", JSON.stringify(s));
    } catch {
      /* 隐私模式等写不进去时忽略 */
    }
    return;
  }
  await invoke("save_settings", { settings: s });
}
