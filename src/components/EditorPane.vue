<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import Icon from "./Icon.vue";
import MilkdownEditor from "./MilkdownEditor.vue";
import FindBar from "./FindBar.vue";
import { findUi } from "../lib/find";
import {
  app,
  activeTab,
  closeAllTabs,
  closeOtherTabs,
  closeTab,
  copyDocText,
  exportDoc,
  exportDocAsHtml,
  exportDocAsPdf,
  importDocs,
  markDirty,
  refreshAttachments,
  selectTab as syncTab,
  titleOf,
  toast,
} from "../lib/store";
import * as el from "../lib/editor";
import { toEditorMd } from "../lib/images";
import {
  toggleStrongCommand,
  toggleEmphasisCommand,
  toggleInlineCodeCommand,
  wrapInHeadingCommand,
  wrapInBulletListCommand,
  wrapInOrderedListCommand,
  wrapInBlockquoteCommand,
  insertHrCommand,
  createCodeBlockCommand,
} from "@milkdown/kit/preset/commonmark";
import { toggleStrikethroughCommand, insertTableCommand } from "@milkdown/kit/preset/gfm";
import * as api from "../lib/api";
import { copyText } from "../lib/clipboard";

const mode = computed(() => app.mode);

/* ---------- 语音朗读 ---------- */
const ttsBusy = ref(false);
const reading = ref(false);
let ttsAudio: HTMLAudioElement | null = null;
let ttsResolve: (() => void) | null = null;
let ttsRun = 0;

type Piece = { pos: number; text: string };

/** 一段最多合成这么多字；更长的段落按标点再切几刀，高亮仍落回整段 */
const PIECE_MAX = 420;

function speechPieces(): Piece[] {
  const out: Piece[] = [];
  for (const b of el.speechBlocks()) {
    if (b.text.length <= PIECE_MAX) {
      out.push({ pos: b.pos, text: b.text });
      continue;
    }
    let rest = b.text;
    while (rest.length > PIECE_MAX) {
      let cut = -1;
      for (let i = PIECE_MAX; i > 120; i--) {
        if ("。！？；…".includes(rest[i - 1])) {
          cut = i;
          break;
        }
      }
      if (cut < 0) {
        for (let i = PIECE_MAX; i > 120; i--) {
          if ("，、, ".includes(rest[i - 1])) {
            cut = i;
            break;
          }
        }
      }
      if (cut < 0) cut = PIECE_MAX;
      out.push({ pos: b.pos, text: rest.slice(0, cut).trim() });
      rest = rest.slice(cut).trim();
    }
    if (rest) out.push({ pos: b.pos, text: rest });
  }
  return out.filter((p) => p.text);
}

/** 高亮当前这段；只有它没完整露出来时才滚动 */
function followSpeech(pos: number) {
  const dom = el.highlightSpeech(pos >= 0 ? pos : null);
  const box = scrollEl.value;
  if (!dom || !box) return;
  const d = dom.getBoundingClientRect();
  const s = box.getBoundingClientRect();
  if (d.top >= s.top + 24 && d.bottom <= s.bottom - 24) return;
  dom.scrollIntoView({ block: "center", behavior: "smooth" });
}

function stopReading() {
  ttsRun += 1;
  el.highlightSpeech(null);
  speakingPieces = [];
  if (ttsAudio) {
    const audio = ttsAudio;
    ttsAudio = null;
    audio.onended = null;
    audio.onerror = null;
    audio.pause();
  }
  if (ttsResolve) {
    const done = ttsResolve;
    ttsResolve = null;
    done();
  }
  ttsBusy.value = false;
  reading.value = false;
}

/** 当前这轮朗读的分段（点击某段跳读时按 pos 反查序号） */
let speakingPieces: Piece[] = [];

/** 预加载窗口：边读第 N 段，后面这几段同时在合成 */
function prefetchSpan(): number {
  const n = Number(app.settings.ttsPrefetch ?? 3);
  return Math.min(8, Math.max(1, Math.round(n)));
}

async function playPieces(pieces: Piece[], start: number, chars: number) {
  const run = ++ttsRun;
  const voice = app.settings.ttsVoice;
  const rate = app.settings.ttsRate ?? 0;
  const span = prefetchSpan();
  speakingPieces = pieces;

  const pending: Array<Promise<{ path: string; chars: number; cached: boolean; playbackRate: number }> | undefined> = [];
  const prefetch = (index: number) => {
    if (index < 0 || index >= pieces.length || pending[index]) return;
    const task = api.ttsSynthesizePiece(pieces[index].text, voice, rate);
    // 停止后未消费的预取可能失败；这里先兜住，避免未处理 rejection。
    task.catch(() => {});
    pending[index] = task;
  };
  /** 把 start 之后的 span 段排进流水线 */
  const fill = (from: number) => {
    for (let k = from; k < from + span; k++) prefetch(k);
  };

  // 先把要播的这段挂上，再填后面的窗口，保证它排在最前面
  prefetch(start);
  fill(start + 1);

  try {
    for (let i = start; i < pieces.length; i++) {
      let out: { path: string; chars: number; cached: boolean; playbackRate: number };
      try {
        out = await pending[i]!;
      } catch (e) {
        // 预取的那次失败（限流 / 网络抖动）：这一段当场再来一次，别整轮掐断
        pending[i] = undefined;
        if (run !== ttsRun) return;
        out = await api.ttsSynthesizePiece(pieces[i].text, voice, rate);
      }
      pending[i] = undefined;
      if (run !== ttsRun) return;

      const audio = new Audio(api.fileUrl(out.path));
      audio.defaultPlaybackRate = out.playbackRate;
      audio.playbackRate = out.playbackRate;
      ttsAudio = audio;
      try {
        await audio.play();
        audio.playbackRate = out.playbackRate;
      } catch (e: any) {
        throw new Error(`播放失败：${e?.message ?? e}`);
      }
      if (run !== ttsRun) {
        audio.pause();
        return;
      }
      // 这一段已经在放了，把窗口往后顺延
      fill(i + 1);

      reading.value = true;
      ttsBusy.value = false;
      followSpeech(pieces[i].pos);
      if (i === start) {
        toast(`正在朗读 · ${chars} 字符 · ${pieces.length} 段，提前合成 ${span} 段`);
      }

      await new Promise<void>((resolve, reject) => {
        ttsResolve = () => resolve();
        audio.onended = () => {
          audio.onended = null;
          audio.onerror = null;
          if (ttsAudio === audio) ttsAudio = null;
          ttsResolve = null;
          resolve();
        };
        audio.onerror = () => {
          audio.onended = null;
          audio.onerror = null;
          ttsResolve = null;
          reject(new Error("播放失败：音频文件读不出来"));
        };
      });
      if (run !== ttsRun) return;
    }
    if (run === ttsRun) {
      ttsAudio = null;
      ttsResolve = null;
      reading.value = false;
      ttsBusy.value = false;
      speakingPieces = [];
      el.highlightSpeech(null);
    }
  } catch (e: any) {
    if (run === ttsRun) {
      stopReading();
      toast(`朗读失败：${e?.message ?? e}`);
    }
  }
}

async function toggleRead() {
  if (ttsBusy.value || reading.value) {
    stopReading();
    return;
  }
  const tab = activeTab.value;
  if (!tab) return;
  const stamp = ttsRun;
  ttsBusy.value = true;
  try {
    // 按文档里的「段」朗读：一段一个 mp3，播到哪段就高亮哪段。
    // 源码模式 / 没有编辑器时退回按字符切片的旧路径（不带高亮）。
    let pieces = speechPieces();
    let chars = pieces.reduce((n, p) => n + p.text.length, 0);
    if (!pieces.length) {
      const prepared = await api.ttsSegments(tab.content);
      if (stamp !== ttsRun) return;
      pieces = prepared.segments.map((t) => ({ pos: -1, text: t }));
      chars = prepared.chars;
    }
    if (!pieces.length) throw new Error("这篇文档没有可朗读的文字");
    await playPieces(pieces, 0, chars);
  } catch (e: any) {
    stopReading();
    toast(`朗读失败：${e?.message ?? e}`);
  }
}

/** 朗读中点某一段：从这一段重新开始 */
function restartFrom(pos: number) {
  const index = speakingPieces.findIndex((p) => p.pos === pos);
  if (index < 0) return;
  const pieces = speakingPieces;
  const chars = pieces.reduce((n, p) => n + p.text.length, 0);
  stopReading();
  void playPieces(pieces, index, chars);
  toast(`从第 ${index + 1} 段接着读`);
}

/** 朗读中的段落都可点：命中哪段就从哪段起读 */
function onEditorClick(e: MouseEvent) {
  if (!reading.value) return;
  const view = el.getView();
  if (!view) return;
  const target = e.target as HTMLElement | null;
  const node = target?.closest?.("p,h1,h2,h3,h4,h5,h6,li,blockquote,td,th,pre") as HTMLElement | null;
  if (!node) return;
  let pos = -1;
  try {
    pos = view.posAtDOM(node, 0);
  } catch {
    return;
  }
  let blockPos = -1;
  try {
    const $pos = view.state.doc.resolve(pos);
    if ($pos.parent.isTextblock) blockPos = $pos.depth > 0 ? $pos.before($pos.depth) : 0;
  } catch {
    return;
  }
  if (blockPos < 0) return;
  restartFrom(blockPos);
}

watch(() => activeTab.value?.path, stopReading);
watch(() => app.settings.ttsEnabled, (on) => { if (!on) stopReading(); });

/** 正文一改，段落位置就变了，正在朗读的高亮会对不上，直接停掉 */
function onEditorChange(md: string) {
  if (!activeTab.value) return;
  if (reading.value || ttsBusy.value) stopReading();
  markDirty(activeTab.value.path, md);
}


/* 工具栏状态：跟光标所在的那个块走（标题级别 / 列表 / 引用 / 加粗斜体等） */
const bs = ref<el.BlockState>({ heading: 0, list: null, quote: false, marks: {} });
const HEAD_NAMES = ["正文内容", "一级标题", "二级标题", "三级标题", "四级标题", "五级标题", "六级标题"];
const headLabel = computed(() => HEAD_NAMES[bs.value.heading] ?? "正文内容");
let barRaf = 0;

function syncBar() {
  if (mode.value !== "edit") return;
  bs.value = el.blockState();
}

function queueBar() {
  if (barRaf) cancelAnimationFrame(barRaf);
  barRaf = requestAnimationFrame(syncBar);
}

function onSelectionChange() {
  if (mode.value !== "edit") return;
  queueBar();
}

onMounted(() => document.addEventListener("selectionchange", onSelectionChange));
onBeforeUnmount(() => {
  document.removeEventListener("selectionchange", onSelectionChange);
  if (barRaf) cancelAnimationFrame(barRaf);
});

watch(
  () => el.editorVersion.value,
  () => queueBar()
);


const crumbs = computed(() => {
  const t = activeTab.value;
  if (!t) return [];
  return t.path.split("/");
});

function cmd(key: any, payload?: any) {
  const ok = el.run(key, payload);
  if (!ok) toast("命令未生效：编辑器未就绪");
  queueBar();
}

/** 插入一个块级公式：先给个空壳，点一下就能写 LaTeX */
function insertFormula() {
  if (!el.insertMathBlock("")) {
    toast("命令未生效：编辑器未就绪");
    return;
  }
  queueBar();
}

/** 各图种的起步模板：插进去就能出图，点一下再改 */
const DIAGRAM_TEMPLATES = {
  flow: `flowchart TD
  A[开始] --> B{条件判断}
  B -->|是| C[处理]
  B -->|否| D[结束]`,
  sequence: `sequenceDiagram
  用户->>编辑器: 打开文档
  编辑器->>Mermaid: 渲染图表
  Mermaid-->>编辑器: 返回 SVG
  编辑器-->>用户: 显示图表`,
  gantt: `gantt
  title 项目计划
  dateFormat YYYY-MM-DD
  axisFormat %m-%d
  section 阶段一
  需求梳理: done, t1, 2026-12-01, 3d
  设计开发: active, t2, after t1, 5d
  section 阶段二
  测试上线: t3, after t2, 4d`,
  mindmap: `mindmap
  root((主题))
    分支一
      要点
    分支二
      要点`,
  er: `erDiagram
  USER ||--o{ DOCUMENT : 创建
  DOCUMENT ||--o{ ATTACHMENT : 引用`,
  state: `stateDiagram-v2
  [*] --> 草稿
  草稿 --> 已发布: 发布
  已发布 --> 归档: 归档
  归档 --> [*]`,
  classDiagram: `classDiagram
  class Document {
    +String title
    +String path
    +save()
  }
  Document <|-- Note`,
} as const;

type DiagramKind = keyof typeof DIAGRAM_TEMPLATES;

function insertDiagram(kind: DiagramKind) {
  if (!el.insertMermaidBlock(DIAGRAM_TEMPLATES[kind])) {
    toast("命令未生效：编辑器未就绪");
    return;
  }
  queueBar();
}

/** 统计图起步模板：type / title / labels / data 四行 */
const CHART_TEMPLATES = {
  bar: `type: bar
title: 每周新增文档
labels: 第1周, 第2周, 第3周, 第4周
data: 12, 35, 28, 41`,
  line: `type: line
title: 每周新增文档
labels: 第1周, 第2周, 第3周, 第4周
data: 12, 35, 28, 41`,
  pie: `type: pie
title: 文档类型占比
labels: 编程, 小说, 日记
data: 18, 6, 9`,
  doughnut: `type: doughnut
title: 文档类型占比
labels: 编程, 小说, 日记
data: 18, 6, 9`,
} as const;

type ChartKind = keyof typeof CHART_TEMPLATES;

function insertChart(kind: ChartKind) {
  if (!el.insertChartBlock(CHART_TEMPLATES[kind])) {
    toast("命令未生效：编辑器未就绪");
    return;
  }
  queueBar();
}

/* ---------- 查看 / 编辑 Markdown 源码 ---------- */

const srcOpen = ref(false);
const srcDraft = ref("");
const srcLines = computed(() => (srcDraft.value ? srcDraft.value.split("\n").length : 0));
const srcChars = computed(() => srcDraft.value.replace(/\s/g, "").length);

/** 收起源码面板；有未落库的改动先写回当前标签 */
function closeSrc() {
  if (!srcOpen.value) return;
  if (activeTab.value && srcDraft.value !== activeTab.value.content) {
    markDirty(activeTab.value.path, srcDraft.value);
  }
  srcOpen.value = false;
}

function toggleSrc() {
  if (!activeTab.value) {
    toast("先打开一篇文档");
    return;
  }
  if (srcOpen.value) {
    closeSrc();
    return;
  }
  // 切到源码面板时编辑器会卸载，正在朗读的那一段就没地方高亮了
  stopReading();
  srcOpen.value = true;
  srcDraft.value = activeTab.value.content;
  imgPop.open = false;
  tablePop.open = false;
  linkPop.open = false;
  menuPop.open = "";
}

/** 切标签时把源码换成新文档的 */
watch(
  () => activeTab.value?.path,
  () => {
    if (srcOpen.value) srcDraft.value = activeTab.value?.content ?? "";
  }
);

/** 不论从顶部切换还是右键菜单进入阅读，源码面板都必须收掉 */
watch(
  () => app.mode,
  (m) => {
    if (m === "read") closeSrc();
  }
);

/** 源码直接改：每次输入就写回标签，自动保存跟编辑模式一套逻辑 */
function onSrcInput() {
  if (activeTab.value) markDirty(activeTab.value.path, srcDraft.value);
}

/** 源码里按 Tab 插两个空格，别让焦点跳走 */
function srcTab(e: KeyboardEvent) {
  const ta = e.target as HTMLTextAreaElement;
  const s = ta.selectionStart ?? 0;
  const t = ta.selectionEnd ?? 0;
  srcDraft.value = srcDraft.value.slice(0, s) + "  " + srcDraft.value.slice(t);
  onSrcInput();
  nextTick(() => {
    ta.selectionStart = ta.selectionEnd = s + 2;
  });
}

async function copySrc() {
  const ok = await copyText(srcDraft.value);
  toast(ok ? "源码已复制" : "复制失败");
}

/* ---------- 工具栏动作 ---------- */

function ensureEdit() {
  if (mode.value !== "edit") {
    toast("先切到编辑模式");
    return false;
  }
  return true;
}

/** 从编辑栏直接起一轮截图；主窗口会被暂时藏起来，截完自动回来 */
async function shotNow() {
  try {
    await api.startShot("region");
  } catch (e: any) {
    toast(`截图启动失败：${e?.message ?? e}`);
  }
}

async function insertImageFromDisk() {
  if (!ensureEdit()) return;
  const picked = await api.pickImage("插入图片");
  if (!picked) return;
  try {
    const added = await api.importAttachments([picked]);
    await refreshAttachments();
    const a = added[0];
    if (!a || !a.id) throw new Error("没有导入成功");
    if (el.insertImage(api.attachmentUrl(a.id), a.name)) toast(`已插入图片：${a.name}`);
    else toast("插入失败：编辑器未就绪");
  } catch (e: any) {
    toast(`插入图片失败：${e?.message ?? e}`);
  }
}

async function insertFilesFromDisk() {
  if (!ensureEdit()) return;
  const picked = await api.pickFiles();
  if (!picked.length) return;
  try {
    const added = await api.importAttachments(picked);
    await refreshAttachments();
    let images = 0;
    let files = 0;
    for (const a of added) {
      if (!a.id) continue;
      const ok =
        a.kind === "image"
          ? el.insertImage(api.attachmentUrl(a.id), a.name)
          : el.insertAttachmentBlock(a.id, a.name);
      if (!ok) continue;
      if (a.kind === "image") images++;
      else files++;
    }
    if (images || files) {
      const parts = [files ? `${files} 个文件` : "", images ? `${images} 张图片` : ""].filter(Boolean);
      toast(`已插入${parts.join("、")}`);
    } else {
      toast("插入失败：编辑器未就绪");
    }
  } catch (e: any) {
    toast(`插入附件失败：${e?.message ?? e}`);
  }
}

/* 插入图片：先问一句「从哪来」——本机文件，还是附件库里已经有的那张 */
const imgPop = reactive({ open: false, from: "" as "" | "disk" | "lib", q: "" });
const imgThumbs = ref<Record<string, string>>({});
const imgPos = reactive({ x: 0, y: 0 });

function openImgPop(ev: MouseEvent) {
  if (!ensureEdit()) return;
  filePop.open = false;
  tablePop.open = false;
  linkPop.open = false;
  imgPop.open = true;
  imgPop.from = "";
  imgPop.q = "";
  // 贴着按钮左下角弹出；右边留 300px 余量，别顶出窗口
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  imgPos.x = Math.min(r.left, window.innerWidth - 320);
  imgPos.y = r.bottom + 4;
  void loadImgThumbs();
}

function closeImgPop() {
  imgPop.open = false;
}

async function loadImgThumbs() {
  for (const a of app.attachments) {
    if (a.kind !== "image" || imgThumbs.value[a.rel]) continue;
    const url = await api.resolveAsset(a.rel).catch(() => null);
    if (url) imgThumbs.value[a.rel] = url;
  }
}

const libImages = computed(() => {
  const k = imgPop.q.trim().toLowerCase();
  return app.attachments
    .filter((a) => a.kind === "image")
    .filter((a) => !k || a.name.toLowerCase().includes(k));
});

function pickFromDisk() {
  imgPop.open = false;
  void insertImageFromDisk();
}

async function pickFromLib(a: { id?: string; rel: string; name: string }) {
  try {
    const id = a.id || a.rel;
    if (el.insertImage(api.attachmentUrl(id), a.name)) {
      imgPop.open = false;
      toast(`已插入图片：${a.name}`);
    } else {
      toast("插入失败：编辑器未就绪");
    }
  } catch (e: any) {
    toast(`插入图片失败：${e?.message ?? e}`);
  }
}

/* 插入文件：同样先选来源；附件库只列非图片文件，避免和图片入口混在一起 */
const filePop = reactive({ open: false, from: "" as "" | "disk" | "lib", q: "" });
const filePos = reactive({ x: 0, y: 0 });

const libFiles = computed(() => {
  const k = filePop.q.trim().toLowerCase();
  return app.attachments
    .filter((a) => a.kind !== "image")
    .filter((a) => !k || a.name.toLowerCase().includes(k));
});

const libFileCount = computed(() => app.attachments.filter((a) => a.kind !== "image").length);

function extLabel(name: string) {
  const ext = name.includes(".") ? name.split(".").pop() || "" : "";
  return ext && ext.length <= 6 ? ext.toUpperCase() : "FILE";
}

function fileIcon(kind: string, name = "") {
  if (/\.(docx|docm|dotx)$/i.test(name)) return "word";
  if (kind === "audio") return "music";
  if (kind === "video") return "film";
  if (kind === "pdf" || kind === "doc") return "file";
  return "clip";
}

function openFilePop(ev: MouseEvent) {
  if (!ensureEdit()) return;
  imgPop.open = false;
  tablePop.open = false;
  linkPop.open = false;
  filePop.open = true;
  filePop.from = "";
  filePop.q = "";
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  filePos.x = Math.min(r.left, window.innerWidth - 348);
  filePos.y = r.bottom + 4;
}

function closeFilePop() {
  filePop.open = false;
}

function pickFileFromDisk() {
  filePop.open = false;
  void insertFilesFromDisk();
}

async function pickFileFromLib(a: { id?: string; rel: string; name: string }) {
  try {
    const id = a.id || a.rel;
    if (el.insertAttachmentBlock(id, a.name)) {
      filePop.open = false;
      toast(`已插入文件：${a.name}`);
    } else {
      toast("插入失败：编辑器未就绪");
    }
  } catch (e: any) {
    toast(`插入文件失败：${e?.message ?? e}`);
  }
}

function onFileOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".file-pop") || t?.closest("[data-file-btn]")) return;
  filePop.open = false;
}

watch(
  () => filePop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onFileOutside, true);
    else document.removeEventListener("pointerdown", onFileOutside, true);
  }
);

function onImgOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".img-pop") || t?.closest("[data-img-btn]")) return;
  imgPop.open = false;
}

watch(
  () => imgPop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onImgOutside, true);
    else document.removeEventListener("pointerdown", onImgOutside, true);
  }
);

/* 插入表格：先弹 10×10 网格，滑过选中 N×M 再插入 */
const tablePop = reactive({ open: false, rows: 3, cols: 3 });
const tblPos = reactive({ x: 0, y: 0 });

function toggleTablePop(ev: MouseEvent) {
  if (!ensureEdit()) return;
  imgPop.open = false;
  filePop.open = false;
  if (tablePop.open) {
    tablePop.open = false;
    return;
  }
  tablePop.open = true;
  tablePop.rows = 3;
  tablePop.cols = 3;
  linkPop.open = false;
  // 贴着表格按钮左下角弹出，别再飘到工具条最右边
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  tblPos.x = Math.min(r.left, window.innerWidth - 258);
  tblPos.y = r.bottom + 4;
}

function closeTablePop() {
  tablePop.open = false;
}

function pickTable(rows: number, cols: number) {
  tablePop.open = false;
  cmd(insertTableCommand, { row: rows, col: cols });
}

function onTableOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".tbl-pop") || t?.closest("[data-table-btn]")) return;
  tablePop.open = false;
}

watch(
  () => tablePop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onTableOutside, true);
    else document.removeEventListener("pointerdown", onTableOutside, true);
  }
);

function taskList() {
  if (!ensureEdit()) return;
  if (!el.setTaskList(false)) toast("把光标放到正文段落里再点任务清单");
  queueBar();
}

const linkPop = reactive({ open: false, href: "", label: "" });
const linkInput = ref<HTMLInputElement | null>(null);
const linkPos = reactive({ x: 0, y: 0 });

function openLinkPop(ev: MouseEvent) {
  if (!ensureEdit()) return;
  tablePop.open = false;
  imgPop.open = false;
  filePop.open = false;
  linkPop.open = true;
  linkPop.href = "https://";
  linkPop.label = el.selectionInfo().text;
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  linkPos.x = Math.min(r.left, window.innerWidth - 330);
  linkPos.y = r.bottom + 4;
  nextTick(() => linkInput.value?.focus());
}

function closeLinkPop() {
  linkPop.open = false;
}

function applyLink() {
  const href = linkPop.href.trim();
  if (!href || href === "https://") {
    closeLinkPop();
    return;
  }
  if (el.insertLink(href, linkPop.label.trim())) closeLinkPop();
  else toast("插入链接失败");
}

/* 工具栏折叠菜单：标题收成一个按钮，点开才展开；其余项直接平铺在工具栏上 */
type MenuKey = "head" | "diagram";
const menuPop = reactive<{ open: "" | MenuKey }>({ open: "" });

type MenuItem = {
  label: string;
  hint?: string;
  cur?: () => boolean;
  when?: () => boolean;
  sep?: boolean;
  act: () => void;
};

const menus: Record<MenuKey, { title: string; items: MenuItem[] }> = {
  head: {
    title: "正文样式",
    items: [
      { label: "正文内容", hint: "¶", cur: () => bs.value.heading === 0, act: () => cmd(wrapInHeadingCommand, 0) },
      { label: "一级标题", hint: "H1", cur: () => bs.value.heading === 1, act: () => cmd(wrapInHeadingCommand, 1) },
      { label: "二级标题", hint: "H2", cur: () => bs.value.heading === 2, act: () => cmd(wrapInHeadingCommand, 2) },
      { label: "三级标题", hint: "H3", cur: () => bs.value.heading === 3, act: () => cmd(wrapInHeadingCommand, 3) },
    ],
  },
  diagram: {
    title: "插入图表",
    items: [
      { label: "流程图", hint: "flowchart", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("flow") },
      { label: "时序图", hint: "sequence", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("sequence") },
      { label: "甘特图", hint: "gantt", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("gantt") },
      { label: "思维导图", hint: "mindmap", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("mindmap") },
      { label: "关系图（ER）", hint: "erDiagram", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("er") },
      { label: "状态图", hint: "stateDiagram", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("state") },
      { label: "类图", hint: "classDiagram", when: () => app.settings.mermaidEnabled, act: () => insertDiagram("classDiagram") },
      { label: "柱状图", hint: "chart · bar", sep: true, when: () => app.settings.chartEnabled, act: () => insertChart("bar") },
      { label: "折线图", hint: "chart · line", when: () => app.settings.chartEnabled, act: () => insertChart("line") },
      { label: "饼图", hint: "chart · pie", when: () => app.settings.chartEnabled, act: () => insertChart("pie") },
      { label: "环形图", hint: "chart · doughnut", when: () => app.settings.chartEnabled, act: () => insertChart("doughnut") },
    ],
  },
};

function toggleMenu(k: MenuKey, ev: MouseEvent) {
  if (!ensureEdit()) return;
  tablePop.open = false;
  linkPop.open = false;
  imgPop.open = false;
  if (menuPop.open === k) {
    menuPop.open = "";
    return;
  }
  // 贴着触发按钮的左下角弹出；右边留 190px 余量，别顶出窗口
  const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
  menuPos.x = Math.min(r.left, window.innerWidth - 190);
  menuPos.y = r.bottom + 4;
  menuPop.open = k;
}

function runMenu(act: () => void) {
  menuPop.open = "";
  act();
}

const menuPos = reactive({ x: 0, y: 0 });
const activeMenu = computed(() => {
  const m = menuPop.open ? menus[menuPop.open] : null;
  if (!m) return null;
  return { title: m.title, items: m.items.filter((it) => !it.when || it.when()) };
});

function onMenuOutside(e: MouseEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".fmt-group") || t?.closest(".tb-menu")) return;
  menuPop.open = "";
}

/** 全局 Esc：任一面板开着就关掉（面板本身可能没有焦点） */
function onEscKey(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  if (imgPop.open) {
    imgPop.open = false;
  } else if (tablePop.open) {
    tablePop.open = false;
  } else if (linkPop.open) {
    linkPop.open = false;
  } else if (menuPop.open) {
    menuPop.open = "";
  } else {
    return;
  }
  e.stopPropagation();
}

watch(
  () => menuPop.open,
  (v) => {
    if (v) document.addEventListener("pointerdown", onMenuOutside, true);
    else document.removeEventListener("pointerdown", onMenuOutside, true);
  }
);

function setMode(m: "edit" | "read") {
  if (m === "read") closeSrc();
  app.mode = m;
  el.applyEditable(m);
}

function selectTab(path: string) {
  if (srcOpen.value) closeSrc();
  syncTab(path);
  app.mode = "read";
  el.applyEditable("read");
}

/* ---------- 标签右键菜单 ---------- */

const tabCtx = reactive({ open: false, path: "", x: 0, y: 0 });
const stripEl = ref<HTMLElement | null>(null);

/* ---------- 标签总览：隐藏的标签也能从这里选中 ---------- */

const tabDockEl = ref<HTMLElement | null>(null);
const tabListEl = ref<HTMLElement | null>(null);
const tabListOpen = ref(false);
const tabListPos = reactive({ x: 0, y: 0 });
const tabQuery = ref("");

const tabListRows = computed(() => {
  const q = tabQuery.value.trim().toLowerCase();
  if (!q) return app.tabs;
  return app.tabs.filter((t) => t.title.toLowerCase().includes(q) || t.path.toLowerCase().includes(q));
});

function toggleTabList() {
  if (tabListOpen.value) {
    closeTabList();
    return;
  }
  const dock = tabDockEl.value;
  if (!dock) return;
  const r = dock.getBoundingClientRect();
  tabListPos.x = Math.max(8, r.right - 286);
  tabListPos.y = r.bottom + 4;
  tabListOpen.value = true;
  // 打开时先让当前标签出现在列表可视区里
  nextTick(() => {
    const list = tabListEl.value;
    const on = list?.querySelector(".sw-item.on") as HTMLElement | null;
    if (!list || !on) return;
    const lr = list.getBoundingClientRect();
    const ir = on.getBoundingClientRect();
    if (ir.top < lr.top) list.scrollTop -= lr.top - ir.top + 4;
    else if (ir.bottom > lr.bottom) list.scrollTop += ir.bottom - lr.bottom + 4;
  });
}

function closeTabList() {
  tabListOpen.value = false;
  tabQuery.value = "";
}

function pickFromTabList(path: string) {
  closeTabList();
  selectTab(path);
}

function onTabListOutside(e: PointerEvent) {
  const t = e.target as HTMLElement | null;
  if (t?.closest(".tab-switch") || t?.closest(".tab-dock")) return;
  closeTabList();
}

watch(tabListOpen, (v) => {
  if (v) document.addEventListener("pointerdown", onTabListOutside, true);
  else document.removeEventListener("pointerdown", onTabListOutside, true);
});

onBeforeUnmount(() => document.removeEventListener("pointerdown", onTabListOutside, true));

function openTabMenu(ev: MouseEvent, path = "") {
  tabCtx.path = path;
  tabCtx.x = Math.min(ev.clientX, window.innerWidth - 180);
  tabCtx.y = Math.min(ev.clientY, window.innerHeight - 140);
  tabCtx.open = true;
}

function closeTabMenu() {
  tabCtx.open = false;
}

async function doClose() {
  const p = tabCtx.path;
  closeTabMenu();
  if (p) await closeTab(p);
}

async function doCloseOthers() {
  const p = tabCtx.path;
  closeTabMenu();
  if (p) await closeOtherTabs(p);
}

async function doCloseAll() {
  closeTabMenu();
  await closeAllTabs();
}

/** 标签右键里的三种导出：Markdown / 单文件 HTML / PDF */
async function doExport(kind: "md" | "html" | "pdf") {
  const p = tabCtx.path;
  closeTabMenu();
  if (!p) return;
  if (kind === "md") await exportDoc(p);
  else if (kind === "html") await exportDocAsHtml(p);
  else await exportDocAsPdf(p);
}

/** 滚轮在标签栏上横着滚，标签一多也能翻到 */
function onWheel(ev: WheelEvent) {
  const el = stripEl.value;
  if (!el || el.scrollWidth <= el.clientWidth) return;
  ev.preventDefault();
  el.scrollLeft += ev.deltaY + ev.deltaX;
}

/** 切标签时把它滚进可视区，不用手动找 */
function revealActive() {
  const el = stripEl.value;
  if (!el) return;
  const on = el.querySelector(".tab.on") as HTMLElement | null;
  if (!on) return;
  const box = el.getBoundingClientRect();
  const tr = on.getBoundingClientRect();
  if (tr.left < box.left) {
    el.scrollBy({ left: tr.left - box.left - 10, behavior: "smooth" });
  } else if (tr.right > box.right) {
    el.scrollBy({ left: tr.right - box.right + 10, behavior: "smooth" });
  }
}

watch([() => app.active, () => app.tabs.length], () => nextTick(revealActive), { flush: "post" });

/* ---------- 切换文档时把正文滚回顶部 ---------- */

const scrollEl = ref<HTMLElement | null>(null);

watch(
  () => app.active,
  async () => {
    await nextTick();
    const box = scrollEl.value;
    if (!box) return;
    box.scrollTop = 0;
    // 新文档的正文是异步塞进 Milkdown 的，等它渲染完再保一次，
    // 免得旧文档的滚动位置把短文档顶到一半
    requestAnimationFrame(() => {
      if (scrollEl.value && scrollEl.value.scrollTop !== 0) scrollEl.value.scrollTop = 0;
    });
  }
);

function onDocKey(ev: KeyboardEvent) {
  if (ev.key === "Escape" && tabCtx.open) tabCtx.open = false;
}

function onDocDown(ev: Event) {
  if (!tabCtx.open) return;
  const t = ev.target as HTMLElement | null;
  if (t?.closest(".tab-ctx")) return;
  tabCtx.open = false;
}

onMounted(() => {
  window.addEventListener("pointerdown", onDocDown, true);
  window.addEventListener("keydown", onDocKey, true);
  window.addEventListener("keydown", onEscKey, true);
});
onBeforeUnmount(() => {
  stopReading();
  window.removeEventListener("pointerdown", onDocDown, true);
  window.removeEventListener("keydown", onDocKey, true);
  window.removeEventListener("keydown", onEscKey, true);
});
</script>

<template>
  <div class="center">
    <FindBar v-if="findUi.open" :scroller="scrollEl" />

    <div class="tab-bar">
      <div ref="stripEl" class="tabs" @wheel="onWheel" @contextmenu.prevent="openTabMenu($event)">
        <button
          v-for="t in app.tabs"
          :key="t.path"
          class="tab"
          :class="{ on: t.path === app.active }"
          @click="selectTab(t.path)"
          @contextmenu.prevent.stop="openTabMenu($event, t.path)"
        >
          <span v-if="t.dirty" class="dirty"></span>
          <span class="nm">{{ t.title }}</span>
          <span class="x" @click.stop="closeTab(t.path)">
            <Icon name="close" size="sm" />
          </span>
        </button>
      </div>
      <div v-if="app.tabs.length" class="tab-tools">
        <button
          ref="tabDockEl"
          class="tab-dock"
          :class="{ on: tabListOpen }"
          :title="`全部标签页（${app.tabs.length}）`"
          @click="toggleTabList"
        >
          <Icon name="list" size="sm" />
          <span class="cnt">{{ app.tabs.length }}</span>
          <Icon name="chev" size="sm" />
        </button>
      </div>
    </div>

    <Teleport to="body">
      <div
        v-if="tabListOpen"
        class="dropdown tab-switch"
        :style="{ left: `${tabListPos.x}px`, top: `${tabListPos.y}px` }"
        @pointerdown.stop
        @contextmenu.prevent
      >
        <div class="sw-head">
          <span>全部标签页</span>
          <b>{{ app.tabs.length }}</b>
        </div>
        <div class="sw-search">
          <Icon name="search" size="sm" />
          <input v-model="tabQuery" placeholder="按标题或路径筛选…" spellcheck="false" />
        </div>
        <div ref="tabListEl" class="sw-list">
          <button
            v-for="t in tabListRows"
            :key="t.path"
            class="sw-item"
            :class="{ on: t.path === app.active }"
            @click="pickFromTabList(t.path)"
          >
            <span class="sw-dirty" :class="{ show: t.dirty }"></span>
            <span class="sw-main">
              <span class="sw-name">{{ t.title }}</span>
              <span class="sw-path">{{ t.path }}</span>
            </span>
            <Icon v-if="t.path === app.active" name="check" size="sm" />
          </button>
          <div v-if="!tabListRows.length" class="sw-empty">没有匹配的标签</div>
        </div>
        <div class="sw-foot">标签栏放不下时，也可以在这里直接选中</div>
      </div>
    </Teleport>

    <div
      v-if="tabCtx.open"
      class="dropdown tab-ctx"
      :style="{ left: tabCtx.x + 'px', top: tabCtx.y + 'px', position: 'fixed' }"
      @contextmenu.prevent
    >
      <div class="lbl">{{ tabCtx.path ? titleOf(tabCtx.path) : "标签页" }}</div>
      <button class="it" :disabled="!tabCtx.path" @click="doClose">
        <Icon name="close" size="sm" />关闭
      </button>
      <button class="it" :disabled="!tabCtx.path || app.tabs.length < 2" @click="doCloseOthers">
        <Icon name="list" size="sm" />关闭其他
      </button>
      <div class="hr"></div>
      <button class="it" :disabled="!tabCtx.path" @click="doExport('md')">
        <!-- TODO: Markdown 专属图标未到，先沿用 export，设计给了再换 -->
        <Icon name="export" size="sm" />导出 Markdown
      </button>
      <button class="it" :disabled="!tabCtx.path" @click="doExport('html')">
        <Icon name="fileCode" />导出 HTML（图片内联）
      </button>
      <button class="it" :disabled="!tabCtx.path" @click="doExport('pdf')">
        <Icon name="filePdf" />导出 PDF
      </button>
      <div class="hr"></div>
      <button class="it danger" :disabled="!app.tabs.length" @click="doCloseAll">
        <Icon name="trash" size="sm" />全部关闭
      </button>
    </div>

    <div class="crumb-bar">
      <template v-if="activeTab">
        <div class="crumb">
          <template v-for="(c, i) in crumbs" :key="i">
            <span v-if="i" class="sep">/</span>
            <b v-if="i === crumbs.length - 1">{{ c.replace(/\.md$/i, "") }}</b>
            <span v-else>{{ c }}</span>
          </template>
        </div>
        <div class="spacer"></div>

        <button class="chip-btn" title="导入 Markdown 文件（Ctrl+Shift+O）" @click="importDocs()">
          <Icon name="inbox" size="sm" />导入
        </button>
        <button class="chip-btn" title="复制全文到剪贴板（Ctrl+Shift+C）" @click="copyDocText()">
          <Icon name="copy" size="sm" />复制
        </button>
        <button
          v-if="app.settings.ttsEnabled"
          class="chip-btn tts-btn"
          :class="{ on: reading }"
          :title="reading ? '停止朗读' : '朗读当前文档'"
          @click="toggleRead()"
        >
          <Icon :name="reading ? 'pause' : 'volume'" size="sm" />
          {{ ttsBusy ? "生成中…" : reading ? "停止" : "朗读" }}
        </button>
        <span class="bar-sep"></span>

        <div class="seg">
          <button :class="{ on: mode === 'edit' }" @click="setMode('edit')">
            <Icon name="pen" size="sm" />编辑
          </button>
          <button :class="{ on: mode === 'read' }" @click="setMode('read')">
            <Icon name="eye" size="sm" />阅读
          </button>
        </div>

        <span class="bar-sep"></span>
        <button class="icon-btn" title="附件库" @click="app.view = 'attachments'">
          <Icon name="clip" size="sm" />
        </button>
      </template>
      <template v-else>
        <span class="crumb">未打开文档</span>
      </template>
    </div>

    <div v-if="activeTab && mode === 'edit' && !srcOpen" class="fmt-wrap">
      <div class="fmt-bar">
      <!-- ① 文字与行内格式 -->
      <div class="fmt-group">
        <button class="icon-btn" :class="{ on: bs.marks.strong }" title="加粗 (Ctrl+B)" @click="cmd(toggleStrongCommand)">
          <Icon name="bold" />
        </button>
        <button class="icon-btn" :class="{ on: bs.marks.emphasis }" title="斜体 (Ctrl+I)" @click="cmd(toggleEmphasisCommand)">
          <Icon name="italic" />
        </button>
        <button class="icon-btn" :class="{ on: bs.marks.strike_through }" title="删除线" @click="cmd(toggleStrikethroughCommand)">
          <Icon name="strike" />
        </button>
        <button class="icon-btn" :class="{ on: bs.marks.code_inline }" title="行内代码" @click="cmd(toggleInlineCodeCommand)">
          <Icon name="code" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ② 正文样式：H + 当前级别，点开选标题级别 -->
      <div class="fmt-group" :class="{ open: menuPop.open === 'head' }">
        <button
          class="icon-btn fmt-fold"
          :class="{ on: bs.heading > 0 }"
          title="正文样式（点开选标题级别）"
          @click="toggleMenu('head', $event)"
        >
          <Icon name="heading" />
          <span class="fold-txt">{{ headLabel }}</span>
          <Icon name="chev" size="sm" class="caret" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ③ 列表 / 引用 / 代码块：平铺 -->
      <div class="fmt-group">
        <button class="icon-btn" :class="{ on: bs.list === 'bullet' }" title="无序列表" @click="cmd(wrapInBulletListCommand)">
          <Icon name="list" />
        </button>
        <button class="icon-btn" :class="{ on: bs.list === 'ordered' }" title="有序列表" @click="cmd(wrapInOrderedListCommand)">
          <Icon name="number" />
        </button>
        <button class="icon-btn" :class="{ on: bs.list === 'task' }" title="任务清单（勾选框）" @click="taskList()">
          <Icon name="todo" />
        </button>
        <button class="icon-btn" :class="{ on: bs.quote }" title="引用块" @click="cmd(wrapInBlockquoteCommand)">
          <Icon name="quote" size="sm" />
        </button>
        <button class="icon-btn" title="代码块" @click="cmd(createCodeBlockCommand)">
          <Icon name="codeBlock" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ④ 插入：链接、图片、分隔线 -->
      <div class="fmt-group">
        <button
          class="icon-btn"
          :class="{ on: linkPop.open }"
          title="插入链接"
          @click="openLinkPop($event)"
        >
          <Icon name="link" size="sm" />
        </button>
        <button
          class="icon-btn"
          data-img-btn
          :class="{ on: imgPop.open }"
          title="插入图片（本机文件或附件库）"
          @click="openImgPop($event)"
        >
          <Icon name="img" size="sm" />
        </button>
        <button class="icon-btn" title="截图（Alt+A，可截完直接插入）" @click="shotNow">
          <Icon name="shot" size="sm" />
        </button>
        <button
          class="icon-btn"
          data-file-btn
          :class="{ on: filePop.open }"
          title="插入文件附件（本机文件或附件库）"
          @click="openFilePop($event)"
        >
          <Icon name="clip" size="sm" />
        </button>
        <button class="icon-btn" title="插入分隔线" @click="cmd(insertHrCommand)">
          <Icon name="hr" size="sm" />
        </button>
      </div>
      <span class="bar-sep"></span>
      <!-- ⑤ 表格 -->
      <div class="fmt-group">
        <button
          class="icon-btn"
          data-table-btn
          :class="{ on: tablePop.open }"
          title="插入表格（滑格子选行列）"
          @click="toggleTablePop($event)"
        >
          <Icon name="grid" size="sm" />
        </button>
      </div>
      <!-- ⑥ 扩展：公式（设置里打开「公式渲染」才出现） -->
      <template v-if="app.settings.mathEnabled">
        <span class="bar-sep"></span>
        <div class="fmt-group">
          <button class="icon-btn" title="插入块级公式（点一下公式可改 LaTeX）" @click="insertFormula()">
            <Icon name="sigma" />
          </button>
        </div>
      </template>
      <template v-if="app.settings.mermaidEnabled || app.settings.chartEnabled">
        <span class="bar-sep"></span>
        <div class="fmt-group" :class="{ open: menuPop.open === 'diagram' }">
          <button
            class="icon-btn fmt-fold"
            title="插入图表（流程图 / 时序图 / 甘特图 / 思维导图 / ER 图 / 统计图）"
            @click="toggleMenu('diagram', $event)"
          >
            <Icon :name="app.settings.mermaidEnabled ? 'flow' : 'chart'" />
            <Icon name="chev" size="sm" class="caret" />
          </button>
        </div>
      </template>
      <span class="bar-sep"></span>
      <div class="fmt-group">
        <button
          class="icon-btn fmt-fold wide"
          :class="{ on: srcOpen }"
          title="查看并直接编辑 Markdown 源码"
          @click="toggleSrc()"
        >
          <span class="fold-txt">源码</span>
        </button>
      </div>
      </div>

      <!-- 分组折叠菜单：贴着触发的按钮下方，用 fixed 定位避免被横向滚动条裁掉 -->
      <div
        v-if="activeMenu"
        class="tb-menu"
        :style="{ left: menuPos.x + 'px', top: menuPos.y + 'px' }"
        @keydown.esc.prevent="menuPop.open = ''"
      >
        <div class="tb-menu-t">{{ activeMenu.title }}</div>
        <template v-for="it in activeMenu.items" :key="it.label">
          <div v-if="it.sep" class="tb-menu-hr"></div>
          <button
            class="tb-item"
            :class="{ cur: it.cur ? it.cur() : false }"
            @click="runMenu(it.act)"
          >
            <span class="tb-item-name">{{ it.label }}</span>
            <span class="tb-hint">{{ it.hint }}</span>
          </button>
        </template>
      </div>

      <!-- 插入图片：先选来源 -->
      <div
        v-if="imgPop.open"
        class="img-pop"
        :style="{ left: imgPos.x + 'px', top: imgPos.y + 'px' }"
        @keydown.esc.prevent="closeImgPop()"
      >
        <div class="imgpop-head">
          <span class="hint">插入图片</span>
          <button class="x" title="关闭" @click="closeImgPop()"><Icon name="close" size="sm" /></button>
        </div>

        <template v-if="imgPop.from === ''">
          <button class="img-src" @click="pickFromDisk()">
            <span class="ic"><Icon name="folder" size="sm" /></span>
            <span class="tx"><b>从这台电脑选</b><i>打开文件对话框，挑一张图存进库里再插入</i></span>
          </button>
          <button class="img-src" @click="imgPop.from = 'lib'">
            <span class="ic"><Icon name="inbox" size="sm" /></span>
            <span class="tx"><b>从附件库选</b><i>库里已有 {{ libImages.length }} 张图，引用现成的，不再存一份</i></span>
          </button>
        </template>

        <template v-else>
          <div class="img-lib-bar">
            <button class="back" title="返回" @click="imgPop.from = ''"><Icon name="chev" size="sm" /></button>
            <input v-model="imgPop.q" class="ipt" placeholder="搜图片文件名" spellcheck="false" />
          </div>
          <div v-if="libImages.length" class="img-grid">
            <button
              v-for="a in libImages"
              :key="a.rel"
              class="img-cell"
              :title="a.name"
              @click="pickFromLib(a)"
            >
              <img v-if="imgThumbs[a.rel]" :src="imgThumbs[a.rel]" :alt="a.name" />
              <span v-else class="ph"><Icon name="img" size="sm" /></span>
            </button>
          </div>
          <div v-else class="img-empty">
            {{ imgPop.q.trim() ? "没有匹配的图片，换个关键词试试。" : "附件库里还没有图片，先用「从这台电脑选」挑一张。" }}
          </div>
        </template>
      </div>

      <!-- 插入文件：本机上传 / 附件库 -->
      <div
        v-if="filePop.open"
        class="img-pop file-pop"
        :style="{ left: filePos.x + 'px', top: filePos.y + 'px' }"
        @keydown.esc.prevent="closeFilePop()"
      >
        <div class="imgpop-head">
          <span class="hint">插入文件</span>
          <button class="x" title="关闭" @click="closeFilePop()"><Icon name="close" size="sm" /></button>
        </div>

        <template v-if="filePop.from === ''">
          <button class="img-src" @click="pickFileFromDisk()">
            <span class="ic"><Icon name="folder" size="sm" /></span>
            <span class="tx"><b>从这台电脑选</b><i>可多选 PDF、Word、文本等文件，存进库里再插入</i></span>
          </button>
          <button class="img-src" @click="filePop.from = 'lib'">
            <span class="ic"><Icon name="inbox" size="sm" /></span>
            <span class="tx"><b>从附件库选</b><i>库里已有 {{ libFileCount }} 个文件，引用现成的，不再存一份</i></span>
          </button>
        </template>

        <template v-else>
          <div class="img-lib-bar">
            <button class="back" title="返回" @click="filePop.from = ''"><Icon name="chev" size="sm" /></button>
            <input v-model="filePop.q" class="ipt" placeholder="搜文件名" spellcheck="false" />
          </div>
          <div v-if="libFiles.length" class="file-list">
            <button
              v-for="a in libFiles"
              :key="a.rel"
              class="file-cell"
              :title="a.name"
              @click="pickFileFromLib(a)"
            >
              <span class="fic"><Icon :name="fileIcon(a.kind, a.name)" size="sm" /></span>
              <span class="ftx">
                <b>{{ a.name }}</b>
                <i>{{ extLabel(a.name) }} · {{ a.size >= 1048576 ? `${(a.size / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(a.size / 1024))} KB` }}</i>
              </span>
            </button>
          </div>
          <div v-else class="img-empty">
            {{ filePop.q.trim() ? "没有匹配的文件，换个关键词试试。" : "附件库里还没有非图片文件，先用「从这台电脑选」传一个。" }}
          </div>
        </template>
      </div>

      <div
        v-if="linkPop.open"
        class="link-pop"
        :style="{ left: linkPos.x + 'px', top: linkPos.y + 'px' }"
      >
        <div class="hint">插入链接</div>
        <input
          ref="linkInput"
          v-model="linkPop.href"
          class="ipt"
          placeholder="https://example.com"
          spellcheck="false"
          @keydown.enter.prevent="applyLink()"
          @keydown.esc.prevent="closeLinkPop()"
        />
        <input
          v-model="linkPop.label"
          class="ipt"
          placeholder="显示文字（有选区时可留空）"
          spellcheck="false"
          @keydown.enter.prevent="applyLink()"
          @keydown.esc.prevent="closeLinkPop()"
        />
        <div class="row">
          <button class="btn sm" @click="closeLinkPop()">取消</button>
          <button class="btn sm primary" @click="applyLink()">插入</button>
        </div>
      </div>

      <div
        v-if="tablePop.open"
        class="tbl-pop"
        :style="{ left: tblPos.x + 'px', top: tblPos.y + 'px' }"
        @keydown.esc.prevent="closeTablePop()"
      >
        <div class="tbl-head">
          <span class="hint">插入表格</span>
          <span class="tbl-size">{{ tablePop.cols }} × {{ tablePop.rows }}</span>
        </div>
        <div class="tbl-grid" @mouseleave="tablePop.rows = 3; tablePop.cols = 3">
          <button
            v-for="i in 100"
            :key="i"
            type="button"
            class="tbl-cell"
            :class="{ on: Math.ceil(i / 10) <= tablePop.rows && ((i - 1) % 10) + 1 <= tablePop.cols }"
            :title="`${((i - 1) % 10) + 1} × ${Math.ceil(i / 10)}`"
            @mouseenter="tablePop.rows = Math.ceil(i / 10); tablePop.cols = ((i - 1) % 10) + 1"
            @click="pickTable(Math.ceil(i / 10), ((i - 1) % 10) + 1)"
          ></button>
        </div>
        <div class="tbl-foot">滑过格子选行列，最多 10 × 10；点一下即插入</div>
      </div>
    </div>

    <div ref="scrollEl" class="editor-scroll">
      <div v-if="activeTab && mode === 'edit' && srcOpen" class="src-pane">
        <div class="src-head">
          <b>Markdown 源码</b>
          <span class="src-meta">{{ srcLines }} 行 · {{ srcChars }} 字 · 直接编辑</span>
          <div class="spacer"></div>
          <button class="btn sm" @click="copySrc()">复制</button>
          <button class="btn sm" @click="toggleSrc()">回到排版</button>
        </div>
        <textarea
          v-model="srcDraft"
          class="src-body"
          spellcheck="false"
          placeholder="从这里直接写 Markdown…"
          @input="onSrcInput()"
          @keydown.tab.prevent="srcTab($event)"
        ></textarea>
        <div class="src-tip">
          改的是存进库里的原文（<code>docimg://</code> 是图片引用，别删成空）。停手两秒自动保存，点「回到排版」立刻看效果。
        </div>
      </div>

      <div v-else-if="activeTab" class="paper" :class="{ 'tts-live': reading }" @click="onEditorClick">
        <MilkdownEditor
          :markdown="toEditorMd(activeTab.content)"
          :doc-path="activeTab.path"
          @change="(md) => onEditorChange(md)"
        />
      </div>
      <div v-else class="empty-state">
        <Icon name="file" />
        <p>
          从左侧目录里选一篇文档开始。<br />
          按 <span class="kbd">Ctrl</span> <span class="kbd">N</span> 新建，或在工具栏里导入已有的 Markdown。
        </p>
        <button class="btn" @click="importDocs()">导入 Markdown 文件</button>
      </div>
    </div>
  </div>
</template>
