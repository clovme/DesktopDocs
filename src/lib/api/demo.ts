import type {
  ApiClient,
  Attachment,
  Security,
  Settings,
  TreeNode,
} from "../types";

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
export const mem = {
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

export function buildTree(): TreeNode {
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
