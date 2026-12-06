import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { fontLibrary, loadFonts } from "../../lib/fonts";
import { openExternal } from "../../lib/api";
import { toast } from "../../lib/store";

/** 字体目录：多个分页共用，读一次即可 */
export const fontsDir = ref("");

/** 确保字体清单与目录已加载（外观 / 编辑器 / 关于页都会用） */
export async function ensureFonts() {
  if (!fontLibrary.value.length) await loadFonts();
  if (!fontsDir.value) {
    fontsDir.value = await invoke<string>("fonts_dir_path").catch(() => "");
  }
}

export async function openFontsDir() {
  if (!fontsDir.value) return toast("没有找到字体目录");
  await openExternal(fontsDir.value).catch(() => toast("打不开字体目录"));
}
