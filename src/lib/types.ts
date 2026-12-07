export interface TreeNode {
  path: string;
  name: string;
  isDir: boolean;
  children: TreeNode[];
  mtime: number;
  size: number;
  /** 文档标签（文件夹为空） */
  tags?: string[];
  /** 是否星标 */
  starred?: boolean;
  /** 是否允许外部 API 调用（侧栏「接口」视图里露出） */
  api?: boolean;
  /** 是否允许把整篇正文拷走（api 为 true 时才有效；默认 true） */
  apiCopy?: boolean;
  /** 是否允许下载原文件与附件（apiCopy 为 true 时才有效；默认 true） */
  apiDownload?: boolean;
  /** 打开次数（文件夹为 0，按子树合计算） */
  opens?: number;
}

export type AttachKind = "image" | "video" | "audio" | "pdf" | "doc" | "other";

/** 一条接口连接：一个令牌 = 一个外部调用方 */
export interface ApiClient {
  id: string;
  /** 含 ddkey_ 前缀的令牌，交给外部脚本用 */
  token: string;
  /** 显示名：默认取对端主机名，可改 */
  name: string;
  /** 对端最近一次自报的主机名，空串表示还没握手过 */
  host: string;
  created: number;
  /** 0 表示还没连过 */
  lastSeen: number;
  imports: number;
}

export interface Attachment {
  /** 数据库里的附件主键；浏览器演示数据为空 */
  id?: string;
  path: string;
  name: string;
  size: number;
  kind: AttachKind;
  mtime: number;
  /** 文档中的引用，如 docimg://@a17a3f2b1c00 */
  rel: string;
  /** 被多少篇文档引用；0 表示没有任何文档在用（可清理） */
  refs?: number;
}

/** 引用了某个附件的文档 */
export interface DocRef {
  path: string;
  title: string;
}

/** 附件库「按文章」视图的一组：一篇真正用过附件的文档 */
export interface AttachmentDocGroup {
  path: string;
  title: string;
  mtime: number;
  /** 这篇用到的附件 id */
  ids: string[];
}

/** 全文检索的一条命中（正文摘要由后端现解密生成） */
export interface SearchHit {
  path: string;
  title: string;
  name: string;
  folder: string;
  tags: string[];
  snippet: string;
  score: number;
}

export interface SearchResponse {
  hits: SearchHit[];
  /** 当前倒排索引里的文档数 */
  indexed: number;
  /** 文档总数；后台还在建索引时可显示 indexed/total */
  total: number;
  /** 后台索引线程是否仍在工作 */
  indexing: boolean;
  /** 全文索引开关；关闭时搜索返回空结果 */
  enabled: boolean;
  tookMs: number;
}

/** 设置页「索引」面板的实时状态 */
export interface SearchIndexStatus {  enabled: boolean;
  /** 已进入索引的文档数 */
  indexed: number;
  /** 文档总数 */
  total: number;
  /** 等后台补建的文档数 */
  pending: number;
  /** 已删除但索引里还有残留的文档数 */
  stale: number;
  /** 后台线程此刻是否在处理 */
  building: boolean;
  /** search.db 绝对路径 */
  path: string;
  /** 索引主文件 + WAL 的字节数 */
  bytes: number;
  /** 索引文件是否已加密 */
  encrypted: boolean;
  /** 索引文件最后写入时间（Unix 秒），0 = 还没有文件 */
  updated: number;
}

export interface Settings {
  vaultPath: string;
  theme: "light" | "dark";
  /** 正文内容块（代码 / 公式 / 图表卡片）的明暗主题，独立于应用主题 */
  blockTheme: "light" | "dark";
  recentVaults: string[];
  lastDoc: string;
  autoLockMinutes: number;
  lockOnStart: boolean;
  helloEnabled: boolean;
  /** 是否需要再走一次首次启动配置 */
  onboarded: boolean;
  /** 界面字体 id；system / 空串表示跟随系统 */
  uiFont: string;
  /** 界面字号（px，同时按比例缩放整个界面） */
  uiSize: number;
  /** 强调色 id */
  accent: string;
  /** 正文字体 id 或 system */
  editorFont: string;
  editorSize: number;
  editorLineHeight: number;
  /** 正文栏宽 px，0 = 铺满 */
  editorWidth: number;
  /** 段间距 px */
  editorParaGap: number;
  /** 段首缩进两字 */
  editorIndent: boolean;
  /** 代码字体 id */
  editorMono: string;
  /** 自动保存延时（秒） */
  autosaveSeconds: number;
  /** 编辑区拼写检查 */
  spellcheck: boolean;
  /** 扩展插件：正文公式（KaTeX）渲染，默认关闭 */
  mathEnabled: boolean;
  /** 扩展插件：Mermaid 图表（流程图 / 时序图 / 思维导图 / ER 图），默认关闭 */
  mermaidEnabled: boolean;
  /** 扩展插件：Chart.js 统计图（柱状 / 折线 / 饼图 / 环形），默认关闭 */
  chartEnabled: boolean;
  /** 左侧导航树是否展开 */
  sidebar: boolean;
  /** 左侧导航树宽度（px） */
  sideWidth: number;
  /** 右侧大纲/属性/附件栏是否展开 */
  inspector: boolean;
  /** 右侧面板宽度（px） */
  insWidth: number;
  /** 自定义背景图（绝对路径，空串 = 不启用） */
  bgImage: string;
  /** 背景图不透明度 0–100 */
  bgOpacity: number;
  /** 背景模糊半径 px */
  bgBlur: number;
  /** 背景蒙层浓度 0–100 */
  bgDim: number;
  /** 填充方式 cover / contain / tile */
  bgFit: "cover" | "contain" | "tile";
  /** 关窗时收进托盘（false 则直接退出） */
  closeToTray: boolean;
  /** 隐藏系统托盘图标；窗口收在后台时靠快捷键或再次启动唤回 */
  hideTrayIcon: boolean;
  /** 显示 / 隐藏主窗口的全局快捷键，空串表示不注册 */
  hotkeyToggle: string;
  /** 截图的全局快捷键，默认 Alt+A；空串表示不注册 */
  hotkeyShot: string;
  /** 截图默认去向：复制到剪贴板 / 另存为 / 插入当前文档 */
  shotDefaultAction: "copy" | "save" | "insert";
  /** 截图前是否先隐藏主窗口；关掉后可以把本应用窗口一起拍进去 */
  shotHideWindow: boolean;
  /** 导航树里展开着的文件夹；null / 缺省 = 还没记过 */
  openDirs?: string[] | null;
  /** 旧版排序方式，已停用，只为读老配置保留 */
  treeSort: TreeSort;
  /** 旧版手动排序（父目录 → 子项顺序），已停用，启动时一次性迁到 treeSortIndex */
  treeOrder: Record<string, string[]>;
  /**
   * 导航树顺序：每一项 path → sort 值，越小越靠前。
   * 文件夹始终排在文件前面；没记过的项按「最大值」处理，落在同组末尾。
   */
  treeSortIndex: Record<string, number>;
  /** 是否开启 API（开了才出现侧栏「接口」入口与标记入口） */
  apiEnabled: boolean;
  /** 语音朗读总开关；默认关闭，打开后编辑栏出现朗读按钮 */
  ttsEnabled: boolean;
  /** Edge 在线音色 id */
  ttsVoice: string;
  /** 朗读语速，百分比 -50 ~ 100 */
  ttsRate: number;
  /** 朗读预加载：提前合成后面多少段（1 ~ 8），默认 3 */
  ttsPrefetch: number;
  /** 语音缓存上限（MB），默认 200；超过后从旧文件开始清理 */
  ttsCacheMb: number;
  /** 全文索引总开关；默认开启，关掉后不再建索引、搜索返回空 */
  searchIndexEnabled: boolean;
  /** 附件预览：音频扩展名（小写、不带点） */
  previewAudioExt: string[];
  /** 附件预览：视频扩展名 */
  previewVideoExt: string[];
  /** 附件预览：纯文本扩展名 */
  previewTextExt: string[];
  /** 附件预览：代码文本扩展名 */
  previewCodeExt: string[];
  /** 附件预览内存上限（MB）：超过的改为落盘预览；0 = 不限制 */
  previewMemoryMb: number;
  /** 标题栏是否显示帮助按钮 */
  helpButton: boolean;
  /** 数据文件夹位置：documents = 用户文档/DesktopDocs；program = 程序目录/data */
  dataLocation: "documents" | "program";
  /** 这个数据文件夹是不是 git 仓库（false = 纯本地） */
  gitEnabled: boolean;
  /** git 远端地址 */
  gitRemote: string;
  /** 有改动就自动提交 */
  gitAutoCommit: boolean;
  /** 提交后自动推送 */
  gitAutoPush: boolean;
  /** 保留最近多少个快照，0 = 不清理 */
  gitKeepSnapshots: number;
  /** 自动同步间隔（分钟），0 = 只在手动点 */
  gitSyncMinutes: number;
}

export type TreeSort = "name" | "type" | "mtime" | "usage" | "manual";

/* ------------------------------- 字体库 ------------------------------- */

export type FontKind = "sans" | "serif" | "kai" | "mono" | "display";

export interface FontFaceInfo {
  file: string;
  weight: number;
}

export interface FontFaceInfo {
  file: string;
  weight: number;
  /** src 里的 format()，默认 woff2；原生 ttf 写 truetype */
  format?: string;
}

export interface FontEntry {
  id: string;
  name: string;
  kind: FontKind;
  desc?: string;
  files: FontFaceInfo[];
  /** 系统已装的字体族名：本地引用，不随安装包分发 */
  local?: string;
}

/** 恢复密钥状态：是否开启、生成时间（Unix 毫秒） */
export interface RecoveryStatus {
  enabled: boolean;
  created: number;
}

/** 恢复密钥只在生成 / 重新生成时返回一次，后端不保存明文 */
export interface RecoverySecret {
  key: string;
  created: number;
}

/** 门锁：访问密码与密保的派生值，存在库内的 security 表里（不在任何元文件里） */
export interface Security {
  createdAt: number;
  /** 访问密码：salt + 派生值 + 迭代数；没设就是 undefined */
  accessSalt?: string;
  accessHash?: string;
  accessIter?: number;
  /** 密保：问题明文、答案只存派生值 */
  recQuestion?: string;
  recSalt?: string;
  recHash?: string;
  recIter?: number;
}

/** 数据文件夹里那个库文件的状态，全靠读 16 字节文件头判断 */
export interface VaultProbe {
  path: string;
  hasDb: boolean;
  /** none / plain / encrypted / corrupt */
  dbState: string;
  /** 加密库文件头里的 salt（base64）；明文库为空 */
  salt?: string;
  sqlcipher: boolean;
}

export interface DocMeta {
  words: number;
  lines: number;
  path: string;
}

/* ------------------------------- Git ------------------------------- */

/** 数据文件夹固定一个位置：用户文档下的 DesktopDocs */
export interface DataDirs {
  documents: string;
}

/** 本机 git 是否可用 */
export interface GitInfo {
  installed: boolean;
  version: string;
  exe: string;
}

/** 一个数据文件夹作为仓库的当前状态 */
export interface GitRepoState {
  isRepo: boolean;
  branch: string;
  remote: string;
  /** 还没进快照的改动条目数 */
  dirty: number;
  /** 快照标签数量 */
  snapshots: number;
  /** 最新的快照标签 */
  latestTag: string;
  /** 已经推到远端的那个标签；跟 latestTag 不一样就说明还有没推的快照 */
  pushedTag: string;
  commitSubject: string;
  /** 最近一次提交时间（unix 毫秒） */
  commitTime: number;
}

/** 一个可恢复的快照 */
export interface SnapshotInfo {
  tag: string;
  /** Unix 秒；0 表示取不到 */
  time: number;
  subject: string;
}

/** 一次备份（快照）的结果 */
export interface SnapshotOutcome {  ok: boolean;
  /** 内容跟上一个快照一样，这次没有生成新的 */
  skipped: boolean;
  /** 新快照的标签名，形如 snap-20261129-0812 */
  tag: string;
  /** 快照里的文件数 */
  files: number;
  /** 快照总字节 */
  bytes: number;
  /** 按保留策略顺手清掉的旧快照数量 */
  pruned: number;
  pushed: boolean;
  message: string;
}

/** 最近一次自动同步的记录（只在本进程内存里） */
export interface GitSyncInfo {
  at: number;
  ok: boolean;
  blocked: boolean;
  message: string;
}
