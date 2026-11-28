/**
 * 剪贴板：桌面端走 tauri-plugin-clipboard-manager，浏览器端退回 Web API，
 * 再兜底老式 execCommand（WebView 里 navigator.clipboard 可能被限制）。
 */
const inTauri = "__TAURI_INTERNALS__" in window;

let native: { writeText?: (t: string) => Promise<void>; readText?: () => Promise<string> } | null = null;

async function plugin() {
  if (!inTauri) return null;
  if (!native) {
    try {
      native = await import("@tauri-apps/plugin-clipboard-manager");
    } catch {
      native = null;
    }
  }
  return native;
}

function legacyCopy(text: string): boolean {
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.style.cssText = "position:fixed;top:-1000px;left:-1000px;opacity:0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export async function copyText(text: string): Promise<boolean> {
  if (!text) return false;
  const p = await plugin();
  if (p?.writeText) {
    try {
      await p.writeText(text);
      return true;
    } catch {
      /* 继续降级 */
    }
  }
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* 继续降级 */
  }
  return legacyCopy(text);
}

export async function readText(): Promise<string> {
  const p = await plugin();
  if (p?.readText) {
    try {
      return await p.readText();
    } catch {
      /* 继续降级 */
    }
  }
  try {
    if (navigator.clipboard?.readText) return await navigator.clipboard.readText();
  } catch {
    /* 继续降级 */
  }
  return "";
}
