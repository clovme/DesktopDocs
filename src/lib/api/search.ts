import { invoke } from "@tauri-apps/api/core";
import type { SearchIndexStatus, SearchResponse, TreeNode } from "../types";
import { isTauri } from "./base";
import { buildTree, mem } from "./demo";

/** 全文检索：后端 FTS5 倒排索引先出候选，再解密候选正文生成摘要 */
export async function searchDocs(query: string, limit = 20): Promise<SearchResponse> {
  if (isTauri) return invoke<SearchResponse>("search_docs", { query, limit });

  const docs: TreeNode[] = [];
  const walk = (node: TreeNode | null) => {
    if (!node) return;
    for (const child of node.children) {
      if (child.isDir) walk(child);
      else docs.push(child);
    }
  };
  walk(buildTree());
  const q = query.trim().toLowerCase();
  const enabled = mem.settings.searchIndexEnabled !== false;
  if (!enabled) {
    return { hits: [], indexed: 0, total: docs.length, indexing: false, enabled: false, tookMs: 0 };
  }
  if (!q || limit <= 0) {
    return { hits: [], indexed: docs.length, total: docs.length, indexing: false, enabled: true, tookMs: 0 };
  }
  const terms = q.split(/\s+/).filter(Boolean);
  const first = terms[0] ?? q;
  const snippetOf = (text: string) => {
    const at = text.toLowerCase().indexOf(first);
    if (at < 0) return text.replace(/\s+/g, " ").slice(0, 140);
    const from = Math.max(0, at - 36);
    return `${from > 0 ? "…" : ""}${text.slice(from, at + first.length + 72).replace(/\s+/g, " ")}…`;
  };
  const hits = docs
    .map((d) => {
      const title = d.name.replace(/\.md$/i, "");
      const body = mem.files[d.path] ?? "";
      const pathText = d.path.replace(/\.md$/i, "");
      const tags = d.tags ?? [];
      const hay = `${title} ${pathText} ${tags.join(" ")} ${body}`.toLowerCase();
      if (!terms.every((t) => hay.includes(t))) return null;
      let score = 0;
      for (const t of terms) {
        if (title.toLowerCase().includes(t)) score -= 3;
        if (pathText.toLowerCase().includes(t)) score -= 1;
        if (tags.join(" ").toLowerCase().includes(t)) score -= 2;
        if (body.toLowerCase().includes(t)) score -= 1;
      }
      return {
        path: d.path,
        title,
        name: d.name,
        folder: d.path.split("/").slice(0, -1).join("/"),
        tags,
        snippet: snippetOf(body),
        score,
      };
    })
    .filter((x): x is NonNullable<typeof x> => x !== null)
    .sort((a, b) => a.score - b.score)
    .slice(0, limit);
  return { hits, indexed: docs.length, total: docs.length, indexing: false, enabled: true, tookMs: 0 };
}

/** 清空倒排索引并转后台逐篇重建；返回文档总数（实际重建在后台进行） */
export async function rebuildSearchIndex(): Promise<number> {
  if (isTauri) return invoke<number>("rebuild_search_index");
  return 0;
}

/** 设置页「索引」：开关全文索引 */
export async function setSearchIndexEnabled(enabled: boolean): Promise<void> {
  if (isTauri) {
    await invoke("set_search_index_enabled", { enabled });
    return;
  }
  mem.settings.searchIndexEnabled = enabled;
}

/** 设置页「索引」：已建 / 总数、待补建、文件大小与加密状态 */
export async function searchIndexStatus(): Promise<SearchIndexStatus> {
  if (isTauri) return invoke<SearchIndexStatus>("search_index_status");
  const docs: TreeNode[] = [];
  const walk = (node: TreeNode | null) => {
    if (!node) return;
    for (const child of node.children) {
      if (child.isDir) walk(child);
      else docs.push(child);
    }
  };
  walk(buildTree());
  const enabled = mem.settings.searchIndexEnabled !== false;
  return {
    enabled,
    indexed: enabled ? docs.length : 0,
    total: docs.length,
    pending: enabled ? 0 : docs.length,
    stale: 0,
    building: false,
    path: "",
    bytes: 0,
    encrypted: false,
    updated: 0,
  };
}
