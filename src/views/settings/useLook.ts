import { computed } from "vue";
import { app, updateLook } from "../../lib/store";
import type { Settings } from "../../lib/types";

/** 外观 / 编辑器 / 扩展设置统一入口：写回加密的配置二进制并立即生效 */
export type LookKey =
  | "uiFont"
  | "uiSize"
  | "accent"
  | "editorFont"
  | "editorSize"
  | "editorLineHeight"
  | "editorWidth"
  | "editorParaGap"
  | "editorIndent"
  | "editorMono"
  | "autosaveSeconds"
  | "spellcheck"
  | "mathEnabled"
  | "mermaidEnabled"
  | "chartEnabled"
  | "bgImage"
  | "bgOpacity"
  | "bgBlur"
  | "bgDim"
  | "bgFit"
  | "blockTheme";

export function look<K extends LookKey>(key: K) {
  return computed({
    get: () => app.settings[key] as Settings[K],
    set: (v: Settings[K]) => void updateLook({ [key]: v } as Partial<Settings>),
  });
}
