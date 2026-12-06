import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  ApiClient,
  Attachment,
  AttachmentDocGroup,
  DataDirs,
  DocRef,
  GitInfo,
  GitRepoState,
  GitSyncInfo,
  Security,
  SearchIndexStatus,
  SearchResponse,
  Settings,
  SnapshotOutcome,
  TreeNode,
  VaultProbe,
} from "./types";
export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/* ==========================================================================
   浏览器演示数据（pnpm dev 直接开网页也能看到完整界面）
   ========================================================================== */

const DEMO_MD: Record<string, string> = {
  "笔记/技术/Milkdown 集成方案.md": `# Milkdown 集成方案

**作者**：我 · **阅读**约 6 分钟 · **标签** 编辑器 架构

本地优先：所有文档、附件、索引与日志都存放在用户选定的数据文件夹内，随时可以整体拷走或迁移到另一块硬盘。桌面端以 Tauri 2 + Vue 3 搭建，编辑器内核选择 Milkdown，看重它对 ProseMirror 的封装与 Markdown 的双向保真。

目标很明确：像写纸一样写 Markdown，看不见语法符号，也不丢失格式。

## 一、背景

团队长期用 Typora 记笔记，最大的痛点是：

- 一次只能开一个窗口，多文档来回切成本高；
- 目录只有一层，项目资料和日记混在一起；
- 附件散落在各个文件夹，迁移时经常断链。

> 我们要的不是另一个 Markdown 编辑器，而是一个能装下整座资料库的桌面工作台。

## 二、方案对比

| 方案 | 渲染质量 | 扩展成本 | 结论 |
| --- | --- | --- | --- |
| Milkdown | 所见即所得，中文排版好 | 插件体系清晰 | 采用 |
| TipTap | 需自行维护 Markdown 序列化 | 较低 | 备选 |
| CodeMirror 6 双栏 | 源码 + 预览，割裂感强 | 低 | 不采用 |

## 三、核心接入

初始化只需三件事：\`rootCtx\` 指定挂载节点、\`defaultValueCtx\` 注入文档内容、再挂上主题与插件。

\`\`\`ts
import { Editor, rootCtx, defaultValueCtx } from "@milkdown/kit/core";
import { commonmark } from "@milkdown/kit/preset/commonmark";

const editor = await Editor.make()
  .config((ctx) => {
    ctx.set(rootCtx, "#editor");
    ctx.set(defaultValueCtx, markdown);
  })
  .use(commonmark)
  .create();
\`\`\`

需要注意的两点：

1. 首次渲染是异步的，容器必须已经挂载；
2. 切换文档时重建实例，比反复 \`replaceAll\` 更稳。

## 四、待办

- [x] 目录多层级与拖拽移动
- [x] 附件库与引用追踪
- [x] 数据库加密与访问密钥
- [ ] 全文检索（倒排索引 + 中文分词）
- [ ] 版本历史与差异对比

## 五、风险

- Markdown 与 ProseMirror 模型并非完全等价，复杂表格可能丢格式；
- 中文断行与标点挤压需要额外配置 \`linebreak\`；
- 大文档（> 5000 行）需要分片渲染，否则首次加载偏慢。
`,
  "笔记/技术/产品需求文档.md": `# 产品需求文档 · v0.2

## 一句话定位

给写作者用的本地文档工作台：所有内容留在自己的硬盘上，不联网也能完整工作。

## 核心需求

- 目录任意层级，支持拖拽与批量移动
- 编辑器所见即所得，Markdown 双向保真
- 附件统一管理，图片直接粘贴入库
- 数据文件夹可整体迁移，换电脑即插即用
- 数据库加密，启动需解锁

## 不做的事

1. 不做多人实时协作
2. 不做云端同步（只提供手动备份）
3. 不做移动端
`,
  "笔记/技术/UI 设计规范.md": `# UI 设计规范

## 色彩

主色墨紫 \`#5F53D6\`，纸白底 \`#FFFFFF\`，面板 \`#F8F6F2\`，分隔线 \`#E5E1D8\`。

## 字号

- 正文 16px / 行高 1.85
- 界面文字 12–13px
- 标题使用衬线体，界面使用无衬线体

## 间距

以 4 为基数：4 / 8 / 12 / 16 / 24 / 32。

> 克制的意思不是少放东西，而是每个元素都有理由。
`,
  "笔记/日常/快捷键清单.md": `# 快捷键清单

| 操作 | Windows | macOS |
| --- | --- | --- |
| 搜索文档 | Ctrl + K | ⌘ + K |
| 新建文档 | Ctrl + N | ⌘ + N |
| 快速保存 | Ctrl + S | ⌘ + S |
| 切换主题 | Ctrl + Shift + T | ⌘ + ⇧ + T |
| 附件库 | Ctrl + Shift + A | ⌘ + ⇧ + A |

选中多篇文档后按 Ctrl 点击可批量移动，右键菜单里也有“移动到…”。
`,
  "项目/DesktopDocs/设计/图标草图.md": `# 图标草图

方形圆角底，紫色渐变，中间一个折线 M，底部一条短横线暗示“纸面”。

- 32px：只保留 M 折线
- 128px 以上：可加内阴影
- 深浅两种底：浅底用紫色，深底用浅紫描边
`,
  "项目/DesktopDocs/设计/界面评审记录.md": `# 界面评审记录

## 第一轮

三栏布局通过，但目录只有一层，管理起来很别扭。

## 第二轮

改成多级树 + 拖拽 + 批量移动，去掉界面上的“数据文件夹”入口，全部收进设置。

## 第三轮

加了解锁页、附件库和安全设置，附件可以直接拖进窗口上传。
`,
  "项目/DesktopDocs/开发/2026 Q4 规划.md": `# 2026 Q4 规划

## 十月

- 编辑器内核接入
- 目录树与文件操作

## 十一月

- 附件库
- 设置与存储迁移
- 应用锁

## 十二月

- 全文检索
- 版本历史
`,
  "日记/2026-11-27.md": `# 2026-11-27

今天把界面稿定了。三栏的结构没变，但目录从一层变成真正的树，拖一下就能把文档挪到别的文件夹，心里踏实多了。

加密那块想了很久：数据库用 SQLCipher，密钥从访问密钥派生，这样换机器只要带着数据文件夹和密钥就能打开。
`,
};

const DEMO_DIRS = [
  "笔记",
  "笔记/技术",
  "笔记/日常",
  "项目",
  "项目/DesktopDocs",
  "项目/DesktopDocs/设计",
  "项目/DesktopDocs/开发",
  "日记",
  "素材库",
];

const DEMO_ATTACH: Attachment[] = [
  {
    path: "attachments/Markdown 语法速查.pdf",
    name: "Markdown 语法速查.pdf",
    size: 471859,
    kind: "pdf",
    mtime: 1763737200,
    rel: "attachments/Markdown 语法速查.pdf",
  },
  {
    path: "attachments/界面草图.png",
    name: "界面草图.png",
    size: 889192,
    kind: "image",
    mtime: 1763712000,
    rel: "attachments/界面草图.png",
  },
  {
    path: "attachments/编辑器架构图.png",
    name: "编辑器架构图.png",
    size: 1258291,
    kind: "image",
    mtime: 1763688000,
    rel: "attachments/编辑器架构图.png",
  },
  {
    path: "attachments/存储设置截图.png",
    name: "存储设置截图.png",
    size: 655360,
    kind: "image",
    mtime: 1763598600,
    rel: "attachments/存储设置截图.png",
  },
  {
    path: "attachments/发布流程.png",
    name: "发布流程.png",
    size: 325632,
    kind: "image",
    mtime: 1763512200,
    rel: "attachments/发布流程.png",
  },
  {
    path: "attachments/封面素材.jpg",
    name: "封面素材.jpg",
    size: 2936012,
    kind: "image",
    mtime: 1763425800,
    rel: "attachments/封面素材.jpg",
  },
  {
    path: "attachments/接口说明.pdf",
    name: "接口说明.pdf",
    size: 2516582,
    kind: "pdf",
    mtime: 1763339400,
    rel: "attachments/接口说明.pdf",
  },
  {
    path: "attachments/演示录屏.mp4",
    name: "演示录屏.mp4",
    size: 19503513,
    kind: "video",
    mtime: 1763253000,
    rel: "attachments/演示录屏.mp4",
  },
];

/* 内存态（浏览器演示） */
const mem = {
  files: { ...DEMO_MD } as Record<string, string>,
  dirs: [...DEMO_DIRS],
  attach: [...DEMO_ATTACH],
  settings: {
    vaultPath: "D:\\Docs\\Data",
    theme: "light",
    recentVaults: ["D:\\Docs\\Data"],
    lastDoc: "笔记/技术/Milkdown 集成方案.md",
    autoLockMinutes: 5,
    lockOnStart: false,
    helloEnabled: true,
    searchIndexEnabled: true,
  } as Settings,
  sec: null as Security | null,
  /** 演示态的标签与星标 */
  tags: {} as Record<string, string[]>,
  stars: {} as Record<string, boolean>,
  apis: {} as Record<string, boolean>,
  clients: [] as ApiClient[],
};

function buildTree(): TreeNode {
  const root: TreeNode = {
    path: "",
    name: "documents",
    isDir: true,
    children: [],
    mtime: 0,
    size: 0,
  };
  const ensure = (dir: string): TreeNode => {
    if (!dir) return root;
    let cur = root;
    for (const part of dir.split("/")) {
      let next = cur.children.find((c) => c.isDir && c.name === part);
      if (!next) {
        next = {
          path: cur.path ? `${cur.path}/${part}` : part,
          name: part,
          isDir: true,
          children: [],
          mtime: 0,
          size: 0,
        };
        cur.children.push(next);
      }
      cur = next;
    }
    return cur;
  };
  mem.dirs.forEach(ensure);
  for (const p of Object.keys(mem.files)) {
    const parts = p.split("/");
    const name = parts.pop()!;
    const parent = ensure(parts.join("/"));
    parent.children.push({
      path: p,
      name,
      isDir: false,
      children: [],
      mtime: 1763968800,
      size: mem.files[p].length,
      tags: mem.tags[p] ?? [],
      starred: !!mem.stars[p],
      api: !!mem.apis[p],
    });
  }
  const sort = (n: TreeNode) => {
    n.children.sort((a, b) =>
      a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : a.name.localeCompare(b.name, "zh")
    );
    n.children.forEach(sort);
  };
  sort(root);
  return root;
}

/* ==========================================================================
   对外 API：Tauri 走 Rust 命令，浏览器走内存演示
   ========================================================================== */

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

export async function pickFolder(title = "选择文档库文件夹"): Promise<string | null> {
  if (!isTauri) return "D:\\Docs\\Data";
  const picked = await open({ directory: true, multiple: false, title });
  return typeof picked === "string" ? picked : null;
}

export async function initVault(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("open_vault", { path });
}

/** 这个文件夹还在不在（用来发现数据文件夹被删 / 移动） */
export async function pathExists(path: string): Promise<boolean> {
  if (!isTauri) return true;
  return invoke<boolean>("path_exists", { path });
}

export async function scanTree(): Promise<TreeNode> {
  if (!isTauri) return buildTree();
  return invoke<TreeNode>("scan_tree");
}

export async function readDoc(path: string): Promise<string> {
  if (!isTauri) return mem.files[path] ?? "";
  return invoke<string>("read_doc", { path });
}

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

export async function writeDoc(path: string, content: string): Promise<void> {
  if (!isTauri) {
    mem.files[path] = content;
    return;
  }
  await invoke("write_doc", { path, content });
}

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

/** 把附件二进制写到任意路径（导出图片用） */
export async function writeAttachmentFile(id: string, dest: string): Promise<void> {
  if (!isTauri) return;
  await invoke("write_attachment_file", { id, dest });
}

export async function createDoc(dir: string, name: string): Promise<string> {
  if (!isTauri) {
    const p = dir ? `${dir}/${name}` : name;
    mem.files[p] = `# ${name.replace(/\.md$/, "")}\n\n`;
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

/* ---------- 接口连接 ---------- */

export async function listApiClients(): Promise<ApiClient[]> {
  if (!isTauri) return [...mem.clients];
  return invoke<ApiClient[]>("api_clients");
}

export async function newApiClient(name = ""): Promise<ApiClient> {
  if (!isTauri) {
    const now = Math.floor(Date.now() / 1000);
    const c: ApiClient = {
      id: Math.random().toString(16).slice(2, 14),
      token: `ddkey_${Math.random().toString(16).slice(2, 14)}${Math.random().toString(16).slice(2, 14)}`,
      name: name.trim() || "未命名连接",
      host: "",
      created: now,
      lastSeen: 0,
      imports: 0,
    };
    mem.clients.unshift(c);
    return c;
  }
  return invoke<ApiClient>("api_client_new", { name });
}

export async function renameApiClient(id: string, name: string): Promise<void> {
  if (!isTauri) {
    const c = mem.clients.find((x) => x.id === id);
    if (c) c.name = name.trim() || c.name;
    return;
  }
  await invoke("api_client_rename", { id, name });
}

export async function deleteApiClient(id: string): Promise<void> {
  if (!isTauri) {
    mem.clients = mem.clients.filter((x) => x.id !== id);
    return;
  }
  await invoke("api_client_delete", { id });
}

/** 本地接口服务的真实状态：开关、端口、基础地址 */
export interface ApiStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  base: string;
}

export async function apiStatus(): Promise<ApiStatus> {
  if (!isTauri) {
    return { enabled: false, running: false, port: 0, base: "" };
  }
  return invoke<ApiStatus>("api_status");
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

/** 附件列表（含每个附件被多少篇文档引用的计数） */
export async function listAttachments(): Promise<Attachment[]> {
  if (!isTauri) return [...mem.attach];
  return invoke<Attachment[]>("list_attachments");
}

/** 这个附件都被哪些文档引用了（按路径排序） */
export async function attachmentDocs(id: string, name: string): Promise<DocRef[]> {
  if (!isTauri) return [];
  return invoke<DocRef[]>("attachment_docs", { id, name });
}

/** 附件库「按文章」视图：每篇真正引用过附件的文档，以及它用到的附件 id */
export async function attachmentGroups(): Promise<AttachmentDocGroup[]> {
  if (!isTauri) {
    const groups: AttachmentDocGroup[] = [];
    for (const [path, content] of Object.entries(mem.files)) {
      const ids = mem.attach
        .filter((a) => {
          if (a.id && (content.includes(`docimg://@${a.id}`) || content.includes(`docimg.localhost/att/${a.id}`))) {
            return true;
          }
          return content.includes(`attachments/${a.name}`);
        })
        .map((a) => a.id)
        .filter((id): id is string => !!id);
      if (!ids.length) continue;
      groups.push({
        path,
        title: content.match(/^#\s+(.+)$/m)?.[1]?.trim() || path.split("/").pop()?.replace(/\.md$/i, "") || path,
        mtime: 1763968800,
        ids,
      });
    }
    return groups;
  }
  return invoke<AttachmentDocGroup[]>("attachment_groups");
}

/** 清理所有零引用的附件，返回被删掉的名称 */
export async function purgeOrphanAttachments(): Promise<string[]> {
  if (!isTauri) return [];
  return invoke<string[]>("purge_orphan_attachments");
}

export async function importAttachments(paths: string[]): Promise<Attachment[]> {
  if (!isTauri) {
    const added: Attachment[] = [];
    paths.forEach((p) => {
      const name = p.split(/[\\/]/).pop()!;
      const a: Attachment = {
        path: `attachments/${name}`,
        name,
        size: 1024 * 512,
        kind: /\.(png|jpg|jpeg|gif|webp|svg)$/i.test(name) ? "image" : /\.(mp4|mov|webm)$/i.test(name) ? "video" : /\.pdf$/i.test(name) ? "pdf" : "other",
        mtime: Math.floor(Date.now() / 1000),
        rel: `attachments/${name}`,
      };
      mem.attach.unshift(a);
      added.push(a);
    });
    return added;
  }
  return invoke<Attachment[]>("import_attachments", { paths });
}

/** 预览前先把附件在后台解密进缓存，避免 docimg 协议线程里现解大文件卡住窗口 */
export async function prepareAttachment(rel: string): Promise<void> {
  if (!isTauri) return;
  await invoke("prepare_attachment", { path: rel });
}

/** 剪贴板图片：字节直接入库，返回带 id 的附件 */
export async function importAttachmentBytes(name: string, bytes: number[]): Promise<Attachment> {
  if (!isTauri) {
    const a: Attachment = {
      id: `demo${Date.now().toString(36)}`,
      path: `docimg://@demo`,
      name,
      size: bytes.length,
      kind: "image",
      mtime: Math.floor(Date.now() / 1000),
      rel: `docimg://@demo`,
    };
    mem.attach.unshift(a);
    return a;
  }
  return invoke<Attachment>("import_attachment_bytes", { name, data: bytes });
}

/** 选择本地 Markdown 文件 */
export async function pickMarkdownFiles(): Promise<string[]> {
  if (!isTauri) return ["D:\\Downloads\\外部文档.md"];
  const picked = await open({
    multiple: true,
    title: "选择要导入的 Markdown 文件",
    filters: [{ name: "Markdown 文档", extensions: ["md", "markdown", "txt"] }],
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** 把本地 Markdown 复制进文档库，返回相对路径 */
export async function importDocs(paths: string[], dir: string): Promise<string[]> {
  if (!isTauri) {
    const out: string[] = [];
    paths.forEach((p, i) => {
      const name = p.split(/[\\/]/).pop() || `导入文档 ${i + 1}.md`;
      const path = dir ? `${dir}/${name}` : name;
      mem.files[path] = `# ${name.replace(/\.md$/i, "")}\n\n（从本地导入的演示内容）\n`;
      out.push(path);
    });
    return out;
  }
  return invoke<string[]>("import_docs", { paths, dir });
}

export async function pickFiles(): Promise<string[]> {
  if (!isTauri) return [];
  const picked = await open({
    multiple: true,
    title: "选择要导入的文件",
    filters: [
      { name: "所有文件", extensions: ["*"] },
      { name: "图片", extensions: ["png", "jpg", "jpeg", "gif", "webp", "svg"] },
    ],
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

export async function deleteAttachment(path: string): Promise<void> {
  if (!isTauri) {
    mem.attach = mem.attach.filter((a) => a.path !== path);
    return;
  }
  await invoke("delete_attachment", { path });
}

/** 附件在 WebView 里的可加载地址（由 Rust 的 docimg 协议从数据库取 BLOB） */
export function attachmentUrl(id: string): string {
  if (!isTauri) return "";
  return `http://docimg.localhost/att/${id}`;
}

/** 从 docimg 协议读取附件明文（供 Word 预览等前端解析器使用） */
export async function fetchAttachmentBlob(id: string): Promise<Blob> {
  const res = await fetch(attachmentUrl(id));
  if (!res.ok) throw new Error(`附件读取失败（${res.status}）`);
  return res.blob();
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

/** docimg://@id → 可直接放进 <img src> 的地址；其它相对路径退回 asset 协议 */export async function resolveAsset(rel: string): Promise<string> {
  const m = /^docimg:\/\/@?([A-Za-z0-9_-]+)$/.exec(rel);
  if (m) return attachmentUrl(m[1]);
  if (!isTauri) return "";
  try {
    const abs = await invoke<string>("resolve_path", { path: rel });
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    return convertFileSrc(abs);
  } catch {
    return "";
  }
}

/** 打开附件：先由后端导出到 .desktopdocs/cache，再交给系统默认程序 */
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

/* ------------------------------- 草稿缓存 ------------------------------- */

export async function draftSave(path: string, content: string): Promise<void> {
  if (!isTauri) return;
  await invoke("draft_save", { path, content });
}

export async function draftGet(path: string): Promise<{ content: string; updated: number } | null> {
  if (!isTauri) return null;
  return invoke<{ content: string; updated: number } | null>("draft_get", { path });
}

export async function draftClear(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("draft_clear", { path });
}

/* ------------------------------- 加密模式 ------------------------------- */

/** 看一眼数据文件夹里的库：没有 / 明文 / 密文 / 读不出头，全靠文件头判断 */
export async function vaultProbe(path?: string): Promise<VaultProbe> {
  if (!isTauri)
    return { path: "D:\\Docs\\Data", hasDb: true, dbState: "plain", sqlcipher: false };
  return invoke<VaultProbe>("vault_probe", { path: path ?? null });
}

/** 用数据库密码打开库（明文库会在这一步被就地加密成密文库） */
export async function unlockDb(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("unlock_db", { password });
}

/** 只校验数据库密码，不进内存 */
export async function verifyDbPassword(password: string): Promise<boolean> {
  if (!isTauri) return true;
  return invoke<boolean>("verify_db_password", { password });
}

/** 明文库 → 密文库 */
export async function encryptDb(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("encrypt_db", { password });
}

/** 密文库换密码（rekey） */
export async function changeDbPassword(oldPwd: string, newPwd: string): Promise<void> {
  if (!isTauri) return;
  await invoke("change_db_password", { old: oldPwd, new: newPwd });
}

export async function lockDb(keepKey = false): Promise<void> {
  if (!isTauri) return;
  await invoke("lock_db", { keepKey });
}

/* --------------------------- Windows 凭据（记住数据库密码） --------------------------- */

export async function credGet(): Promise<string | null> {
  if (!isTauri) return null;
  return invoke<string | null>("cred_get");
}

export async function credSet(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("cred_set", { password });
}

export async function credClear(): Promise<void> {
  if (!isTauri) return;
  await invoke("cred_clear");
}

/* --------------------------- 门锁（访问密码 / 密保，存库内） --------------------------- */

export async function securityGet(): Promise<Security | null> {
  if (!isTauri) return mem.sec;
  return invoke<Security | null>("security_get");
}

export async function securitySet(s: Security): Promise<void> {
  if (!isTauri) {
    mem.sec = s;
    return;
  }
  await invoke("security_set", { security: s });
}

/* ------------------------------- 导出 ------------------------------- */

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

export async function vaultStats(): Promise<{
  docs: number;
  size: number;
  attachments: number;
  drafts: number;
}> {
  if (!isTauri) {
    return {
      docs: Object.keys(mem.files).length,
      size: Object.values(mem.files).reduce((a, b) => a + b.length, 0) + 62 * 1024 * 1024,
      attachments: mem.attach.length,
      drafts: 0,
    };
  }
  return invoke("vault_stats");
}

/** 推荐的默认文档库位置（用户文档目录下的 DesktopDocs） */
export async function defaultVault(): Promise<string> {
  if (!isTauri) return "D:\\Docs\\Data";
  return invoke<string>("default_vault_path");
}

/* --------------------------- 数据位置 / Git --------------------------- */

/** 数据文件夹固定放在用户文档下的 DesktopDocs */
export async function dataDirs(): Promise<DataDirs> {
  if (!isTauri) return { documents: "D:\\Docs\\DesktopDocs" };
  return invoke<DataDirs>("data_dirs");
}

/** 把根目录建好（只建根目录，里面若克隆必须是空的） */
export async function prepareDataDir(): Promise<string> {
  if (!isTauri) return "D:\\Docs\\DesktopDocs";
  return invoke<string>("prepare_data_dir", { location: "documents" });
}

/** 本机有没有装 git */
export async function gitProbe(): Promise<GitInfo> {
  if (!isTauri) return { installed: true, version: "git version 2.47.1 (演示)", exe: "C:\\Program Files\\Git\\cmd\\git.exe" };
  return invoke<GitInfo>("git_probe");
}

/** 一个数据文件夹作为仓库的当前状态 */
export async function gitRepoState(path?: string): Promise<GitRepoState> {
  if (!isTauri)
    return {
      isRepo: true,
      branch: "main",
      remote: "https://github.com/clovme/docs.git",
      dirty: 0,
      snapshots: 3,
      latestTag: "snap-20261129-2010",
      pushedTag: "snap-20261129-2010",
      commitSubject: "备份 · DESKTOP · 2026-11-29 20:10",
      commitTime: Date.now(),
    };
  return invoke<GitRepoState>("git_repo_state", { path: path ?? null });
}

/** 克隆远端仓库到指定位置（私有库由 git 自己弹登录窗） */
export async function gitClone(url: string, path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("git_clone", { url, path });
}

/** 立即备份：打一个快照（孤儿提交 + 标签），配了推送就推上去 */
export async function gitSnapshotNow(): Promise<SnapshotOutcome> {
  if (!isTauri)
    return { ok: true, skipped: false, tag: "snap-20261129-2010", files: 42, bytes: 1_234_567, pruned: 0, pushed: true, message: "演示模式：已生成快照" };
  return invoke<SnapshotOutcome>("git_snapshot_now");
}

/** 只改仓库地址 */
export async function gitRemoteSet(url: string): Promise<void> {
  if (!isTauri) return;
  await invoke("git_remote_set", { url });
}

/** 一键清空云端备份：只删远端 snap-* 标签，本地数据与本地快照不动；
 *  alsoLocal 时连本机快照一起删，下一次备份就是全新的第一份 */
export async function gitPurgeRemote(alsoLocal = false): Promise<{
  deleted: number;
  localDeleted: number;
  localLeft: number;
  message: string;
}> {
  if (!isTauri) return { deleted: 0, localDeleted: 0, localLeft: 0, message: "演示模式：没有可清的备份" };
  return invoke<{ deleted: number; localDeleted: number; localLeft: number; message: string }>("git_purge_remote", {
    alsoLocal,
  });
}

/** 最近一次自动备份的记录 */
export async function gitLastSync(): Promise<GitSyncInfo | null> {
  if (!isTauri) return null;
  return invoke<GitSyncInfo | null>("git_last_sync");
}

/** 朗读前清洗 Markdown 并切片：返回纯文本片段 */
export async function ttsSegments(
  text: string,
): Promise<{ segments: string[]; chars: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_segments", { text });
}

/** 朗读：逐段合成，返回解密后的 base64 mp3；磁盘上只保存密文 */
export async function ttsSynthesizePiece(
  text: string,
  voice: string,
  rate: number,
  limitMb: number,
): Promise<{ audio: string; chars: number; cached: boolean; playbackRate: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_synthesize_piece", { text, voice, rate, limitMb });
}

/** 语音缓存占用（只统计加密文件） */
export async function ttsCacheInfo(): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_cache_info");
}

/** 清理语音缓存，返回清理前的大小 */
export async function ttsClearCache(): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_clear_cache");
}

/** 按新上限立刻裁剪缓存 */
export async function ttsTrimCache(limitMb: number): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_trim_cache", { limitMb });
}

/** 音色试听：返回 base64 编码的 mp3，以及播放器还需要补的倍率 */
export async function ttsPreview(
  text: string,
  voice: string,
  rate: number,
): Promise<{ audio: string; playbackRate: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_preview", { text, voice, rate });
}
