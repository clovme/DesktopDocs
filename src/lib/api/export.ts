import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { isTauri } from "./base";

/** 选择导出位置（另存为 Markdown） */
export async function pickSaveMarkdown(defaultName: string): Promise<string | null> {
  if (!isTauri) return null;
  const picked = await save({
    title: "导出 Markdown",
    defaultPath: `${defaultName}.md`,
    filters: [{ name: "Markdown", extensions: ["md"] }],
  });
  return typeof picked === "string" ? picked : null;
}

/** 选择导出位置（HTML 网页 / PDF 文档） */
export async function pickSaveRich(defaultName: string, kind: "html" | "pdf"): Promise<string | null> {
  if (!isTauri) return null;
  const picked = await save({
    title: kind === "html" ? "导出 HTML" : "导出 PDF",
    defaultPath: `${defaultName}.${kind}`,
    filters: [
      kind === "html"
        ? { name: "HTML 网页", extensions: ["html", "htm"] }
        : { name: "PDF 文档", extensions: ["pdf"] },
    ],
  });
  return typeof picked === "string" ? picked : null;
}

/** 单篇导出成自带样式的 HTML（图片解密后内联，Mermaid 用前端渲染好的 SVG） */
export async function exportDocHtml(
  path: string,
  title: string,
  dest: string,
  md: string,
  mermaid: { source: string; svg: string }[],
): Promise<void> {
  if (!isTauri) return;
  await invoke("export_doc_html", { path, title, dest, md, mermaid });
}

/** 单篇导出成 PDF（本机 Edge 无头打印） */
export async function exportDocPdf(
  path: string,
  title: string,
  dest: string,
  md: string,
  mermaid: { source: string; svg: string }[],
): Promise<void> {
  if (!isTauri) return;
  await invoke("export_doc_pdf", { path, title, dest, md, mermaid });
}

/** 把文本写到任意路径（导出用，不经过文档库） */
export async function writeTextFile(path: string, content: string): Promise<void> {
  if (!isTauri) return;
  await invoke("write_text_file", { path, content });
}

/** 导出成可读 Markdown（正文解密、附件按扩展名落成普通文件） */
export async function exportDocs(dest: string): Promise<{ docs: number; files: number }> {
  if (!isTauri) return { docs: 0, files: 0 };
  return invoke<{ docs: number; files: number }>("export_docs", { dest });
}

/** 只导出一个文件夹；会新建 <dest>/<文件夹名>，附件放在该文件夹内 */
export async function exportFolder(
  path: string,
  dest: string,
): Promise<{ docs: number; files: number }> {
  if (!isTauri) return { docs: 0, files: 0 };
  return invoke<{ docs: number; files: number }>("export_folder", { path, dest });
}
