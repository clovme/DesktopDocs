/**
 * 文档里的文件附件卡片。
 *
 * 图片仍然走 docimg 图片节点；PDF / Word / 文本等文件不能被 <img> 显示，
 * 所以在正文里用一个块级卡片承载：Markdown 中写成普通链接
 *
 *   [项目说明.pdf](docimg://@附件id)
 *
 * 这样导出的 Markdown 仍然是可读的链接，编辑器则把它识别成卡片。
 * 卡片支持预览（PDF / DOCX / TXT / Markdown / HTML）和“另存为”。
 */
import { $nodeSchema, $view } from "@milkdown/kit/utils";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { languages as codeLanguages } from "@codemirror/language-data";
import { app, toast } from "./store";
import { codeHighlight, codeTheme } from "./codeblock";
import { attachmentUrl, fetchAttachmentBlob, prepareAttachment, saveAttachmentAs } from "./api";

/** design/svg/document-file-html.svg：HTML 附件的 32×32 文件图标 */
const HTML_ICON =
  '<svg version="1.1" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" fill="currentColor" aria-hidden="true"><path d="M19 13h10.006c1.654 0 2.994 1.343 2.994 2.999v7.002c0 1.657-1.341 2.999-2.994 2.999h-10.006v2.009c0 1.093-0.894 1.991-1.997 1.991h-15.005c-1.107 0-1.997-0.899-1.997-2.007v-22.985c0-1.109 0.897-2.007 2.003-2.007h10.997l6 7v3zM18 26h-12.006c-1.654 0-2.994-1.343-2.994-2.999v-7.002c0-1.657 1.341-2.999 2.994-2.999h12.006v-2h-4.002c-1.103 0-1.998-0.887-1.998-2.006v-4.994h-10.004c-0.55 0-0.996 0.455-0.996 0.995v23.009c0 0.55 0.455 0.995 1 0.995h15c0.552 0 1-0.445 1-0.993v-2.007zM13 4.5v4.491c0 0.557 0.451 1.009 0.997 1.009h3.703l-4.7-5.5zM6.007 14c-1.109 0-2.007 0.9-2.007 1.992v7.016c0 1.1 0.898 1.992 2.007 1.992h22.985c1.109 0 2.007-0.9 2.007-1.992v-7.016c0-1.1-0.898-1.992-2.007-1.992h-22.985zM29 22v1h-5v-7h1v6h4zM14 17v6h1v-6h2v-1h-5v1h2zM10 19v-3h1v7h-1v-3h-3v3h-1v-7h1v3h3zM20.5 19l-1.5-3h-1v7h1v-5l1 2h1l1-2v5h1v-7h-1l-1.5 3z"></path></svg>';

/** 预览页白底，滚动条按应用自身 10px 细条样式来，去掉 Windows 原生箭头按钮 */
const HTML_PREVIEW_CSS = `<style data-dd-preview-scrollbar>
:root { color-scheme: light; }
html, body {
  scrollbar-width: thin;
  scrollbar-color: rgba(0, 0, 0, .26) transparent;
}
::-webkit-scrollbar { width: 10px; height: 10px; }
::-webkit-scrollbar-track { background: transparent; }
::-webkit-scrollbar-thumb {
  background: rgba(0, 0, 0, .24);
  border-radius: 8px;
  border: 3px solid transparent;
  background-clip: content-box;
}
::-webkit-scrollbar-thumb:hover {
  background: rgba(0, 0, 0, .38);
  background-clip: content-box;
}
::-webkit-scrollbar-button { display: none; width: 0; height: 0; }
::-webkit-scrollbar-corner { background: transparent; }
</style>`;

function injectPreviewCss(html: string) {
  if (/<\/head>/i.test(html)) return html.replace(/<\/head>/i, `${HTML_PREVIEW_CSS}</head>`);
  const doctype = html.match(/<!doctype[^>]*>/i);
  if (doctype) return html.replace(doctype[0], `${doctype[0]}${HTML_PREVIEW_CSS}`);
  return HTML_PREVIEW_CSS + html;
}

const EXT_KIND: Record<string, string> = {
  png: "image",
  jpg: "image",
  jpeg: "image",
  gif: "image",
  webp: "image",
  svg: "image",
  bmp: "image",
  ico: "image",
  avif: "image",
  pdf: "pdf",
  doc: "doc",
  docx: "doc",
  html: "html",
  htm: "html",
  md: "doc",
  markdown: "doc",
  txt: "doc",
  rtf: "doc",
  xls: "doc",
  xlsx: "doc",
  ppt: "doc",
  pptx: "doc",
  mp4: "video",
  mov: "video",
  webm: "video",
  mkv: "video",
  ts: "video",
  m2ts: "video",
  mts: "video",
  avi: "video",
  wmv: "video",
  mp3: "audio",
  wav: "audio",
  m4a: "audio",
  flac: "audio",
  ogg: "audio",
  aac: "audio",
};

function extOf(name: string) {
  const i = name.lastIndexOf(".");
  return i >= 0 ? name.slice(i + 1).toLowerCase() : "";
}

/** 代码附件：按扩展名走只读 CodeMirror，语法高亮和行号直接复用代码块的配置 */
const CODE_EXT = new Set([
  "css", "scss", "sass", "less", "styl", "stylus",
  "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts",
  "vue", "svelte", "astro",
  "json", "json5", "jsonc", "jsonl",
  "yaml", "yml", "toml", "ini", "conf", "cfg", "env", "properties",
  "xml", "xsl", "xslt", "plist",
  "sql", "graphql", "gql", "prisma", "proto",
  "sh", "bash", "zsh", "fish", "ksh", "ps1", "psm1", "bat", "cmd",
  "py", "pyw", "rb", "go", "rs", "java", "kt", "kts",
  "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "cs", "php", "swift", "dart",
  "lua", "r", "rmd", "scala", "groovy", "gradle", "pl", "pm",
  "ex", "exs", "erl", "hrl", "hs", "lhs", "clj", "cljs", "cljc", "edn",
  "fs", "fsi", "fsx", "vb", "zig", "nim", "cr", "v", "sol", "move",
  "asm", "s", "dockerfile", "makefile", "mk", "cmake", "tf", "hcl",
  "nginx", "gitignore", "dockerignore", "editorconfig",
]);

const CODE_FILE_NAMES = new Set([
  "dockerfile", "makefile", "cmakelists.txt", "jenkinsfile", "rakefile",
  "gemfile", "procfile", ".gitignore", ".dockerignore", ".editorconfig", ".env",
]);

function isCodeFile(name: string) {
  const base = (name.split(/[\\/]/).pop() || "").toLowerCase();
  if (CODE_FILE_NAMES.has(base)) return true;
  return CODE_EXT.has(extOf(name));
}

/** .ts/.m2ts 既可能是 TypeScript，也可能是 MPEG-TS 视频：读头部看是不是纯文本 */
function looksLikeText(buf: ArrayBuffer) {
  const bytes = new Uint8Array(buf);
  if (!bytes.length) return true;
  let bad = 0;
  for (const b of bytes) {
    if (b === 0) return false;
    if (b < 9 || (b > 13 && b < 32)) bad++;
  }
  return bad < bytes.length * 0.02;
}

const CODE_PREVIEW_LIMIT = 512 * 1024;

function kindOf(name: string) {
  return EXT_KIND[extOf(name)] ?? "other";
}

function fmtSize(n: number) {
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
}

function fmtClock(sec: number) {
  if (!Number.isFinite(sec) || sec <= 0) return "0:00";
  const s = Math.floor(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
  return `${m}:${String(r).padStart(2, "0")}`;
}

/** 音频播放器：mp3/m4a/wav 等直接交给 <audio>；裸 AAC（ADTS）WebView 不认，
 * 但 Web Audio 能解码，用 AudioBufferSourceNode 模拟同一套播放接口。 */
type AudioDeck = {
  readonly duration: number;
  currentTime: number;
  volume: number;
  readonly ended: boolean;
  readonly playing: boolean;
  play: () => Promise<void>;
  pause: () => void;
  destroy: () => void;
};

function nativeAudioDeck(audio: HTMLAudioElement): AudioDeck {
  return {
    get duration() {
      return audio.duration;
    },
    get currentTime() {
      return audio.currentTime;
    },
    set currentTime(v: number) {
      audio.currentTime = v;
    },
    get volume() {
      return audio.volume;
    },
    set volume(v: number) {
      audio.volume = Math.min(1, Math.max(0, v));
    },
    get ended() {
      return audio.ended;
    },
    get playing() {
      return !audio.paused && !audio.ended;
    },
    play: () => audio.play(),
    pause: () => audio.pause(),
    destroy: () => {
      audio.pause();
      audio.removeAttribute("src");
      audio.load();
    },
  };
}

function bufferAudioDeck(ctx: AudioContext, buffer: AudioBuffer, notify: () => void): AudioDeck {
  let offset = 0;
  let startedAt = 0;
  let playing = false;
  let ended = false;
  let source: AudioBufferSourceNode | null = null;
  let level = 1;
  const gain = ctx.createGain();
  gain.gain.value = level;
  gain.connect(ctx.destination);

  const startSource = () => {
    const s = ctx.createBufferSource();
    s.buffer = buffer;
    s.connect(gain);
    source = s;
    startedAt = ctx.currentTime;
    playing = true;
    s.onended = () => {
      if (s !== source) return;
      source = null;
      playing = false;
      ended = true;
      offset = buffer.duration;
      notify();
    };
    s.start(0, Math.max(0, offset));
  };

  const deck: AudioDeck = {
    get duration() {
      return buffer.duration;
    },
    get currentTime() {
      if (ended) return buffer.duration;
      const live = playing ? offset + (ctx.currentTime - startedAt) : offset;
      return Math.min(buffer.duration, Math.max(0, live));
    },
    set currentTime(v: number) {
      const wasPlaying = playing;
      if (wasPlaying) deck.pause();
      offset = Math.min(buffer.duration, Math.max(0, v));
      ended = offset >= buffer.duration;
      if (wasPlaying && !ended) void deck.play();
      notify();
    },
    get volume() {
      return level;
    },
    set volume(v: number) {
      level = Math.min(1, Math.max(0, v));
      gain.gain.value = level;
    },
    get ended() {
      return ended;
    },
    get playing() {
      return playing;
    },
    async play() {
      if (playing) return;
      if (ended || offset >= buffer.duration) {
        offset = 0;
        ended = false;
      }
      await ctx.resume();
      startSource();
      notify();
    },
    pause() {
      if (!playing) return;
      offset = deck.currentTime;
      playing = false;
      const s = source;
      source = null;
      try {
        s?.stop();
      } catch {
        /* 已经停止 */
      }
      notify();
    },
    destroy() {
      deck.pause();
      void ctx.close();
    },
  };
  return deck;
}

function labelOf(kind: string, name: string) {
  if (kind === "pdf") return "PDF";
  if (kind === "html") return "HTML";
  if (kind === "doc") return extOf(name).toUpperCase() || "DOCUMENT";
  if (kind === "video") return "VIDEO";
  if (kind === "audio") return "AUDIO";
  if (kind === "image") return "IMAGE";
  return extOf(name).toUpperCase() || "FILE";
}

function iconName(kind: string, name = "") {
  if (extOf(name) === "docx") return "docx";
  if (kind === "image") return "img";
  if (kind === "audio") return "music";
  if (kind === "video") return "film";
  if (kind === "html") return "html";
  if (kind === "pdf" || kind === "doc") return "file";
  if (isCodeFile(name)) return "codeBlock";
  return "inbox";
}

type PreviewMode = "pdf" | "docx" | "text" | "code" | "html" | "video" | "audio" | "none";

function previewMode(name: string): PreviewMode {
  const ext = extOf(name);
  if (ext === "pdf") return "pdf";
  if (ext === "docx") return "docx";
  if (ext === "html" || ext === "htm") return "html";
  // .ts / .m2ts 先按视频处理，真正打开前再读头部判断是不是 TypeScript 源码
  if (ext === "ts" || ext === "m2ts" || ext === "mts") return "video";
  if (isCodeFile(name)) return "code";
  if (ext === "txt" || ext === "md" || ext === "markdown") return "text";
  if (kindOf(name) === "video") return "video";
  if (kindOf(name) === "audio") return "audio";
  return "none";
}

/* ------------------------------ Markdown 节点 ------------------------------ */

export const attachmentSchema = $nodeSchema("attachment", () => ({
  group: "block",
  atom: true,
  selectable: true,
  draggable: true,
  attrs: {
    id: { default: "" },
    name: { default: "附件" },
  },
  parseDOM: [
    {
      tag: "div[data-doc-attachment]",
      getAttrs: (dom: HTMLElement) => ({
        id: dom.dataset.docAttachment ?? "",
        name: dom.dataset.name ?? "附件",
      }),
    },
  ],
  toDOM: (node) => [
    "div",
    {
      class: "md-attachment",
      "data-doc-attachment": node.attrs.id,
      "data-name": node.attrs.name,
    },
    String(node.attrs.name ?? "附件"),
  ],
  parseMarkdown: {
    match: (node) => {
      if (node.type !== "paragraph") return false;
      const children = Array.isArray(node.children) ? node.children : [];
      if (children.length !== 1 || children[0]?.type !== "link") return false;
      return /^(docimg:\/\/@|https?:\/\/docimg\.localhost\/att\/)[A-Za-z0-9_-]+$/.test(
        String(children[0].url ?? "")
      );
    },
    runner: (state, node, type) => {
      const link = node.children?.[0];
      const id = String(link?.url ?? "")
        .replace(/^docimg:\/\/@/, "")
        .replace(/^https?:\/\/docimg\.localhost\/att\//, "");
      const text =
        link?.children?.map((x: any) => String(x.value ?? "")).join("").trim() ||
        id ||
        "附件";
      state.addNode(type, { id, name: text });
    },
  },
  toMarkdown: {
    match: (node) => node.type.name === "attachment",
    runner: (state, node) => {
      const id = String(node.attrs.id ?? "");
      const name = String(node.attrs.name ?? "附件");
      state.addNode("paragraph", [
        {
          type: "link",
          url: `docimg://@${id}`,
          children: [{ type: "text", value: name }],
        } as any,
      ]);
    },
  },
}));

/* ------------------------------ NodeView ------------------------------ */

const ICON_PATHS: Record<string, string> = {
  file:
    '<path d="M6.5 3.5h7l3.5 3.5v11.5a1 1 0 0 1-1 1H6.5a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1Z"/><path d="M13.5 3.5v3.5H17"/><path d="M8.5 12h6M8.5 15h4"/>',
  // Word 文档单独一个「W」标记，别再和 PDF / 普通文件共用同一个图标
  docx:
    '<path d="M6.5 3.5h8l4.5 4.5v12.5a1 1 0 0 1-1 1H6.5a1 1 0 0 1-1-1V4.5a1 1 0 0 1 1-1Z"/><path d="M14.5 3.5v4.5H19"/><path d="M8.6 11.2l1.8 5.4 1.9-3.6 1.9 3.6 1.8-5.4"/>',
  film:
    '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M10 9.2l4.6 2.8-4.6 2.8Z"/><path d="M8 2.8v2.2M16 2.8v2.2"/>',
  music:
    '<path d="M9 19.4V7.2l11-2.1v10.8"/><circle cx="6.4" cy="19.6" r="2.7" fill="currentColor" stroke="none"/><circle cx="17.4" cy="15.8" r="2.7" fill="currentColor" stroke="none"/>',
  codeBlock:
    '<path d="M9.2 7.2 4.8 12l4.4 4.8"/><path d="M14.8 7.2 19.2 12l-4.4 4.8"/><path d="M13.2 5.2 10.8 18.8"/>',
  inbox:
    '<path d="M4 8.5l2.2-4h11.6L20 8.5v8a1.5 1.5 0 0 1-1.5 1.5H5.5A1.5 1.5 0 0 1 4 16.5z"/><path d="M4 12.5h4l1.5 2.5h5l1.5-2.5H20"/>',
};

function iconEl(name: string) {
  const span = document.createElement("span");
  span.className = "md-att-ic";
  span.setAttribute("aria-hidden", "true");
  if (name === "html") {
    // 图标本身是 32×32 的 IcoMoon SVG，保留它自己的 viewBox
    span.innerHTML = HTML_ICON;
    return span;
  }
  const paths = ICON_PATHS[name] ?? ICON_PATHS.inbox;
  span.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">${paths}</svg>`;
  return span;
}

const view: NodeViewConstructor = (node, editorView, getPos) => {
  const dom = document.createElement("div");
  dom.className = "md-attachment-card";
  dom.contentEditable = "false";

  let id = String(node.attrs.id ?? "");
  let name = String(node.attrs.name ?? "附件");
  dom.dataset.docAttachment = id;
  dom.dataset.name = name;
  let previewOpen = false;
  let destroyed = false;
  let rendered = false;
  let renderSeq = 0;
  let activeVideo: HTMLVideoElement | null = null;
  let activeTs: { destroy: () => void } | null = null;
  let activeDeck: AudioDeck | null = null;
  let audioPlaying = false;
  let audioVolume = 1;
  let audioStatus: HTMLElement | null = null;
  let audioRaf = 0;
  let codeView: EditorView | null = null;
  /** .ts 之类的歧义扩展名：第一次读头部确认是代码后固定走代码预览 */
  let forceCode = false;

  const head = document.createElement("div");
  head.className = "md-att-head";
  const ic = iconEl(iconName(kindOf(name), name));
  const text = document.createElement("div");
  text.className = "md-att-text";
  const title = document.createElement("b");
  title.textContent = name;
  const meta = document.createElement("span");
  text.append(title, meta);
  const actions = document.createElement("div");
  actions.className = "md-att-acts";
  const previewBtn = document.createElement("button");
  previewBtn.type = "button";
  const collapseBtn = document.createElement("button");
  collapseBtn.type = "button";
  collapseBtn.textContent = "收起";
  collapseBtn.title = "收起音频播放器";
  collapseBtn.hidden = true;
  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.textContent = "另存为";
  saveBtn.title = "把附件解密后另存到电脑上";
  actions.append(previewBtn, collapseBtn, saveBtn);
  const grip = document.createElement("div");
  grip.className = "md-att-grip";
  grip.title = "拖动调整附件顺序";
  grip.setAttribute("aria-label", "拖动调整附件顺序");
  grip.innerHTML =
    '<svg viewBox="0 0 8 16" fill="currentColor" aria-hidden="true"><circle cx="2" cy="3" r="1.1"/><circle cx="6" cy="3" r="1.1"/><circle cx="2" cy="8" r="1.1"/><circle cx="6" cy="8" r="1.1"/><circle cx="2" cy="13" r="1.1"/><circle cx="6" cy="13" r="1.1"/></svg>';
  head.append(grip, ic, text, actions);

  const panel = document.createElement("div");
  panel.className = "md-att-preview";
  dom.append(head, panel);

  function fillMeta() {
    const a = app.attachments.find((x) => x.id === id);
    const kind = forceCode ? "other" : a?.kind ?? kindOf(name);
    meta.textContent = `${labelOf(kind, name)}${a ? ` · ${fmtSize(a.size)}` : ""}`;
    const pm = forceCode ? "code" : previewMode(name);
    previewBtn.textContent =
      pm === "audio"
        ? audioPlaying
          ? "暂停"
          : "播放"
        : previewOpen
          ? "收起"
          : pm === "none"
            ? "无法预览"
            : "预览";
    previewBtn.disabled = pm === "none";
    collapseBtn.hidden = !(pm === "audio" && previewOpen);
    previewBtn.title =
      pm === "none"
        ? "这种格式暂时不能在编辑器里预览，可以点“另存为”保存原文件"
        : pm === "html"
          ? "在编辑器里静态预览 HTML，脚本不会运行"
          : pm === "video"
            ? "在编辑器里边下边播，拖动进度只取需要的片段"
            : pm === "audio"
              ? audioPlaying
                ? "暂停音频"
                : "播放音频"
              : pm === "code"
                ? "在编辑器里查看代码，带语法高亮和行号"
                : "在编辑器里预览";
    previewBtn.classList.toggle("on", pm === "audio" ? audioPlaying : previewOpen);
  }

  function playAudio() {
    const a = activeDeck;
    if (!a) return;
    if (a.ended || (Number.isFinite(a.duration) && a.currentTime >= a.duration - 0.05)) {
      a.currentTime = 0;
    }
    audioPlaying = true;
    fillMeta();
    a.play()
      .then(() => {
        if (destroyed || a !== activeDeck) return;
        audioStatus?.remove();
      })
      .catch((e: any) => {
        if (destroyed || a !== activeDeck) return;
        audioPlaying = false;
        fillMeta();
        const st = audioStatus;
        if (!st) return;
        st.className = "md-att-preview-state error";
        st.textContent =
          e?.name === "NotAllowedError"
            ? "浏览器拦了自动播放，请再点一次“播放”"
            : `音频播放失败：${e?.message ?? e}`;
        if (!st.isConnected) panel.prepend(st);
      });
  }

  function disposeCodePreview() {
    const v = codeView;
    codeView = null;
    if (!v) return;
    try {
      v.destroy();
    } catch {
      /* 卸载时节点可能已经被面板一起移除 */
    }
  }

  async function renderPreview() {
    if (!previewOpen || rendered || destroyed) return;
    let pm = forceCode ? "code" : previewMode(name);
    if (pm === "none") return;
    rendered = true;
    const seq = ++renderSeq;
    disposeCodePreview();
    panel.innerHTML = "";
    panel.classList.add("open");
    const state = document.createElement("div");
    state.className = "md-att-preview-state";
    state.textContent = "正在读取附件…";
    panel.appendChild(state);

    // 先把附件在后台线程解密进缓存。docimg 协议只负责内存切片，
    // 大视频不会在 WebView 协议线程里现解十几秒，把整个窗口卡住。
    try {
      await prepareAttachment(`docimg://@${id}`);
    } catch {
      /* 附件缺失 / 解不开时，下面的分支各自给错误提示 */
    }
    if (destroyed || !previewOpen || seq !== renderSeq) return;

    // .ts 可能是 TypeScript 源码，也可能是 MPEG-TS 视频：读前 8 KB 判一次。
    // 只有纯文本才改走代码预览，真正的 TS 视频还走 mpegts.js。
    if (pm === "video" && ["ts", "m2ts", "mts"].includes(extOf(name))) {
      try {
        const head = await (await fetchAttachmentBlob(id)).slice(0, 8192).arrayBuffer();
        if (looksLikeText(head)) {
          forceCode = true;
          pm = "code";
          ic.innerHTML = iconEl("codeBlock").innerHTML;
          fillMeta();
        }
      } catch {
        /* 读不到头部就按视频处理，让视频分支给具体错误 */
      }
      if (destroyed || !previewOpen || seq !== renderSeq) return;
    }

    state.textContent =
      pm === "docx"
        ? "正在排版 Word 文档…"
        : pm === "video"
          ? "正在加载视频…"
          : pm === "audio"
            ? "正在加载音频…"
            : pm === "code"
              ? "正在加载代码…"
              : "正在加载预览…";

    try {
      if (pm === "video") {
        // MP4 / MOV / WebM 交给 WebView 自己的媒体栈：preload=metadata 只先取头部，
        // docimg 协议支持 Range 后，播放/拖动才会按需取后面的片段。
        // TS / M2TS 原生不认，动态加载 mpegts.js 用 MSE 现场转封装。
        const isTs = ["ts", "m2ts", "mts"].includes(extOf(name));
        const wrap = document.createElement("div");
        wrap.className = "md-att-video";
        const video = document.createElement("video");
        video.controls = true;
        video.preload = "metadata";
        video.playsInline = true;
        // 视频默认静音：打开预览不会突然出声，想听再点音量。
        video.muted = true;
        video.defaultMuted = true;
        video.setAttribute("muted", "");
        video.setAttribute("aria-label", name);
        const reveal = () => {
          if (state.isConnected) state.remove();
        };
        const fail = (msg: string) => {
          if (destroyed || seq !== renderSeq) return;
          state.className = "md-att-preview-state error md-att-video-error";
          state.textContent = msg;
          if (!state.isConnected) wrap.appendChild(state);
        };
        video.addEventListener("loadedmetadata", reveal);
        video.addEventListener("loadeddata", reveal);
        video.addEventListener("error", () => {
          if (destroyed) return;
          fail(
            isTs
              ? "这个 TS 视频的编码当前 WebView 解不了，可以点“另存为”用本地播放器打开"
              : "这个视频的编码当前 WebView 播不了，可以点“另存为”用本地播放器打开"
          );
        });
        activeVideo = video;
        wrap.append(video, state);
        panel.appendChild(wrap);

        if (isTs) {
          try {
            const mod: any = await import("mpegts.js");
            if (destroyed || !previewOpen || seq !== renderSeq) return;
            const mpegts = mod?.default ?? mod;
            if (!mpegts?.isSupported?.()) {
              throw new Error("当前 WebView 没有 MSE，无法播放 TS");
            }
            const player = mpegts.createPlayer(
              { type: "mpegts", isLive: false, url: attachmentUrl(id) },
              {
                enableWorker: true,
                enableStashBuffer: false,
                lazyLoad: true,
                lazyLoadMaxDuration: 120,
                lazyLoadRecoverDuration: 20,
                autoCleanupSourceBuffer: true,
              }
            );
            player.on(mpegts.Events.ERROR, (_type: string, _detail: string, msg: string) => {
              fail(`TS 播放失败：${msg || "媒体数据不完整或编码不受支持"}`);
            });
            player.attachMediaElement(video);
            player.load();
            activeTs = player;
          } catch (e: any) {
            fail(`TS 播放器加载失败：${e?.message ?? e}`);
          }
          return;
        }

        video.src = attachmentUrl(id);
        video.load();
        return;
      }
      if (pm === "audio") {
        const wrap = document.createElement("div");
        wrap.className = "md-att-audio";
        const cur = document.createElement("span");
        cur.className = "md-att-audio-time";
        cur.textContent = "0:00";
        const total = document.createElement("span");
        total.className = "md-att-audio-time";
        total.textContent = "0:00";
        const bar = document.createElement("div");
        bar.className = "md-att-audio-bar";
        bar.title = "点击进度条跳转";
        const fill = document.createElement("i");
        bar.appendChild(fill);
        const volBox = document.createElement("div");
        volBox.className = "md-att-audio-vol";
        const volIcon = document.createElement("span");
        volIcon.className = "md-att-audio-vol-icon";
        volIcon.setAttribute("aria-hidden", "true");
        volIcon.innerHTML =
          '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5v5h3.5L12 18V6l-4.5 3.5H4Z"/><path d="M15.5 8.5c1 .9 1.6 2.1 1.6 3.5s-.6 2.6-1.6 3.5"/><path d="M18.5 6c1.6 1.5 2.5 3.6 2.5 6s-.9 4.5-2.5 6"/></svg>';
        const vol = document.createElement("input");
        vol.type = "range";
        vol.min = "0";
        vol.max = "1";
        vol.step = "0.01";
        vol.value = String(audioVolume);
        vol.title = "音量";
        vol.setAttribute("aria-label", "音量");
        const paintVolume = () => {
          vol.style.setProperty("--vol", `${Math.round(audioVolume * 100)}%`);
        };
        paintVolume();
        vol.addEventListener("input", () => {
          audioVolume = Math.min(1, Math.max(0, Number(vol.value)));
          if (activeDeck) activeDeck.volume = audioVolume;
          paintVolume();
        });
        volBox.append(volIcon, vol);
        wrap.append(cur, bar, total, volBox);
        panel.appendChild(wrap);
        audioStatus = state;

        const paint = () => {
          const deck = activeDeck;
          if (!deck || destroyed) return;
          const dur = Number.isFinite(deck.duration) ? deck.duration : 0;
          const pos = Math.min(deck.currentTime, dur || deck.currentTime);
          cur.textContent = fmtClock(pos);
          total.textContent = fmtClock(dur);
          fill.style.width = `${dur > 0 ? Math.min(100, (pos / dur) * 100) : 0}%`;
        };

        bar.addEventListener("pointerdown", (ev) => {
          ev.preventDefault();
          ev.stopPropagation();
          const deck = activeDeck;
          if (!deck || !Number.isFinite(deck.duration) || deck.duration <= 0) return;
          const rect = bar.getBoundingClientRect();
          const ratio = Math.min(1, Math.max(0, (ev.clientX - rect.left) / rect.width));
          deck.currentTime = ratio * deck.duration;
          paint();
        });

        const ext = extOf(name);
        if (ext === "aac") {
          // WebView 的 <audio> 不认裸 AAC(ADTS)，Web Audio 能解码。
          try {
            const bytes = await (await fetch(attachmentUrl(id))).arrayBuffer();
            if (destroyed || !previewOpen || seq !== renderSeq) return;
            const ctx = new AudioContext();
            let decoded: AudioBuffer;
            try {
              decoded = await ctx.decodeAudioData(bytes);
            } catch (e) {
              await ctx.close();
              throw e;
            }
            if (destroyed || !previewOpen || seq !== renderSeq) {
              await ctx.close();
              return;
            }
            let deck: AudioDeck;
            const tick = () => {
              audioRaf = 0;
              if (destroyed || deck !== activeDeck) return;
              paint();
              if (deck.playing) audioRaf = requestAnimationFrame(tick);
            };
            deck = bufferAudioDeck(ctx, decoded, () => {
              if (destroyed || deck !== activeDeck) return;
              audioPlaying = deck.playing;
              paint();
              fillMeta();
              if (deck.playing && !audioRaf) audioRaf = requestAnimationFrame(tick);
            });
            activeDeck = deck;
            deck.volume = audioVolume;
            state.remove();
            paint();
            playAudio();
          } catch (e: any) {
            if (destroyed || !previewOpen || seq !== renderSeq) return;
            audioPlaying = false;
            fillMeta();
            state.className = "md-att-preview-state error";
            state.textContent = `AAC 录音解码失败：${e?.message ?? e}`;
            if (!state.isConnected) panel.prepend(state);
          }
          return;
        }

        const audio = new Audio();
        audio.preload = "metadata";
        audio.src = attachmentUrl(id);
        const deck = nativeAudioDeck(audio);
        activeDeck = deck;
        deck.volume = audioVolume;

        audio.addEventListener("loadedmetadata", () => {
          state.remove();
          paint();
        });
        audio.addEventListener("durationchange", paint);
        audio.addEventListener("timeupdate", paint);
        audio.addEventListener("canplay", () => {
          state.remove();
          paint();
        });
        audio.addEventListener("play", () => {
          if (activeDeck !== deck) return;
          audioPlaying = true;
          state.remove();
          fillMeta();
        });
        audio.addEventListener("pause", () => {
          if (activeDeck !== deck) return;
          audioPlaying = false;
          fillMeta();
        });
        audio.addEventListener("ended", () => {
          if (activeDeck !== deck) return;
          audioPlaying = false;
          paint();
          fillMeta();
        });
        audio.addEventListener("error", () => {
          if (destroyed || activeDeck !== deck) return;
          audioPlaying = false;
          fillMeta();
          state.className = "md-att-preview-state error";
          state.textContent = "音频加载失败，可能是编码不被 WebView 支持";
          if (!state.isConnected) panel.prepend(state);
        });
        audio.load();
        playAudio();
        return;
      }
      if (pm === "pdf") {
        const frame = document.createElement("iframe");
        frame.className = "md-att-pdf";
        frame.src = attachmentUrl(id);
        frame.title = name;
        state.remove();
        panel.appendChild(frame);
        return;
      }
      if (pm === "html") {
        // 附件库里 HTML 的 MIME 可能是 application/octet-stream，直接给 iframe URL 会被当成下载。
        // 读到明文后用 srcdoc 交给沙箱 iframe，静态样式照常渲染，脚本不会执行。
        const html = await (await fetch(attachmentUrl(id))).text();
        if (destroyed) return;
        const frame = document.createElement("iframe");
        frame.className = "md-att-pdf md-att-html";
        frame.title = name;
        frame.setAttribute("sandbox", "");
        frame.referrerPolicy = "no-referrer";
        frame.srcdoc = injectPreviewCss(html);
        state.remove();
        panel.appendChild(frame);
        return;
      }
      if (pm === "code") {
        const blob = await fetchAttachmentBlob(id);
        const truncated = blob.size > CODE_PREVIEW_LIMIT;
        const text = await (truncated ? blob.slice(0, CODE_PREVIEW_LIMIT) : blob).text();
        if (destroyed || !previewOpen || seq !== renderSeq) return;
        state.remove();
        const wrap = document.createElement("div");
        wrap.className = "md-att-code";
        const body = document.createElement("div");
        body.className = "md-att-code-body";
        wrap.appendChild(body);
        panel.appendChild(wrap);

        let language: any = null;
        try {
          const desc = LanguageDescription.matchFilename(codeLanguages, name);
          if (desc) language = await desc.load();
        } catch {
          /* 语言包没加载出来就退化成带行号的纯文本 */
        }
        if (destroyed || !previewOpen || seq !== renderSeq) {
          wrap.remove();
          return;
        }

        const extensions: any[] = [
          lineNumbers(),
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          syntaxHighlighting(codeHighlight),
          codeTheme,
          EditorState.tabSize.of(2),
          EditorView.contentAttributes.of({
            spellcheck: "false",
            "aria-label": `代码预览：${name}`,
          }),
        ];
        if (language) extensions.push(language);
        codeView = new EditorView({
          state: EditorState.create({ doc: text, extensions }),
          parent: body,
        });
        if (truncated) {
          const note = document.createElement("div");
          note.className = "md-att-code-note";
          note.textContent = `文件较大，只显示前 ${Math.round(CODE_PREVIEW_LIMIT / 1024)} KB`;
          wrap.appendChild(note);
        }
        return;
      }
      if (pm === "text") {
        const text = await (await fetch(attachmentUrl(id))).text();
        if (destroyed) return;
        state.remove();
        const pre = document.createElement("pre");
        pre.className = "md-att-text-preview";
        pre.textContent = text;
        panel.appendChild(pre);
        return;
      }
      // docx-preview 体积不小，只有第一次真的要预览 Word 时才加载
      const blob = await fetchAttachmentBlob(id);
      const { renderAsync } = await import("docx-preview");
      if (destroyed) return;
      state.remove();
      const docx = document.createElement("div");
      docx.className = "md-att-docx";
      panel.appendChild(docx);
      await renderAsync(blob, docx, docx, {
        className: "dd-docx",
        inWrapper: true,
        breakPages: false,
        ignoreWidth: true,
        ignoreHeight: true,
        renderHeaders: false,
        renderFooters: false,
        renderFootnotes: false,
        renderEndnotes: false,
      });
      if (destroyed) docx.remove();
    } catch (e: any) {
      if (destroyed) return;
      state.className = "md-att-preview-state error";
      state.textContent = `预览失败：${e?.message ?? e}`;
      if (!state.isConnected) panel.replaceChildren(state);
    }
  }

  function stopActiveVideo() {
    if (activeTs) {
      try {
        activeTs.destroy();
      } catch {
        /* 已经卸载的播放器，忽略 */
      }
      activeTs = null;
    }
    if (!activeVideo) return;
    try {
      activeVideo.pause();
      activeVideo.removeAttribute("src");
      activeVideo.load();
    } catch {
      /* 已经卸载的节点，忽略 */
    }
    activeVideo = null;
  }

  function stopActiveAudio() {
    const a = activeDeck;
    activeDeck = null;
    audioPlaying = false;
    audioStatus = null;
    if (audioRaf) {
      cancelAnimationFrame(audioRaf);
      audioRaf = 0;
    }
    if (!a) return;
    try {
      a.destroy();
    } catch {
      /* 已经卸载的音频，忽略 */
    }
  }

  function collapsePreview() {
    previewOpen = false;
    rendered = false;
    renderSeq++;
    stopActiveVideo();
    stopActiveAudio();
    disposeCodePreview();
    panel.innerHTML = "";
    panel.classList.remove("open");
    fillMeta();
  }

  previewBtn.addEventListener("click", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    const pm = previewMode(name);
    if (pm === "none") return;
    if (pm === "audio") {
      if (!activeDeck) {
        previewOpen = true;
        fillMeta();
        void renderPreview();
        return;
      }
      if (audioPlaying) {
        audioPlaying = false;
        activeDeck.pause();
        fillMeta();
      } else {
        playAudio();
      }
      return;
    }
    previewOpen = !previewOpen;
    fillMeta();
    if (previewOpen) void renderPreview();
    else collapsePreview();
  });

  collapseBtn.addEventListener("click", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    collapsePreview();
  });

  saveBtn.addEventListener("click", async (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (saveBtn.disabled) return;
    const label = saveBtn.textContent;
    saveBtn.disabled = true;
    saveBtn.textContent = "导出中…";
    try {
      const dest = await saveAttachmentAs(`docimg://@${id}`, name);
      if (dest) {
        const saved = dest.split(/[\\/]/).pop() || name;
        toast(`已另存为：${saved}`);
      }
    } catch (e: any) {
      toast(`另存为失败：${e?.message ?? e}`);
    } finally {
      saveBtn.disabled = false;
      saveBtn.textContent = label || "另存为";
    }
  });

  /* ------------------------- 拖动换位 ------------------------- */

  let dragActive = false;
  let dragFrom = -1;
  let dragNode: any = null;
  let dragTarget: HTMLElement | null = null;
  let dragAfter = false;
  let dragPointer = -1;

  function cardAt(x: number, y: number): HTMLElement | null {
    const hits = document.elementsFromPoint(x, y);
    for (const hit of hits) {
      if (!(hit instanceof Element)) continue;
      const card = hit.closest(".md-attachment-card") as HTMLElement | null;
      if (card && card !== dom) return card;
    }
    return null;
  }

  function clearDropMark() {
    if (!dragTarget) return;
    dragTarget.classList.remove("drop-before", "drop-after");
    dragTarget = null;
  }

  function onDragMove(ev: PointerEvent) {
    if (!dragActive) return;
    const target = cardAt(ev.clientX, ev.clientY);
    const targetChanged = target !== dragTarget;
    if (targetChanged) {
      clearDropMark();
      dragTarget = target;
    }
    if (!target) return;
    const rect = target.getBoundingClientRect();
    const after = ev.clientY > rect.top + rect.height / 2;
    if (targetChanged || after !== dragAfter) {
      target.classList.toggle("drop-before", !after);
      target.classList.toggle("drop-after", after);
      dragAfter = after;
    }
  }

  function cleanupDrag() {
    window.removeEventListener("pointermove", onDragMove);
    window.removeEventListener("pointerup", onDrop);
    window.removeEventListener("pointercancel", cancelDrag);
    if (dragPointer >= 0) {
      try {
        grip.releasePointerCapture?.(dragPointer);
      } catch {
        /* 指针已经释放，忽略 */
      }
    }
    dragActive = false;
    dragFrom = -1;
    dragNode = null;
    dragPointer = -1;
    clearDropMark();
    dragAfter = false;
    dom.classList.remove("dragging");
    document.body.classList.remove("dd-att-dragging");
  }

  function cancelDrag() {
    cleanupDrag();
  }

  function onDrop() {
    if (!dragActive) return;
    const from = dragFrom;
    const moving = dragNode;
    const target = dragTarget;
    const after = dragAfter;
    cleanupDrag();
    if (from < 0 || !moving || !target) return;

    const doc = editorView.state.doc;
    const current = doc.nodeAt(from);
    if (!current || current.type !== node.type) return;

    // posAtDOM(card, 0) 落在卡片节点之前；targetNode 用来算插到它前面还是后面
    const targetPos = editorView.posAtDOM(target, 0);
    const targetNode = doc.nodeAt(targetPos);
    if (!targetNode || targetNode.type !== node.type) return;

    let dest = targetPos + (after ? targetNode.nodeSize : 0);
    if (from < dest) dest -= current.nodeSize;
    if (dest === from) return;

    const tr = editorView.state.tr.delete(from, from + current.nodeSize);
    tr.insert(dest, current);
    editorView.dispatch(tr);
  }

  function onDragStart(ev: PointerEvent) {
    if (app.mode !== "edit") return;
    if (ev.button !== 0 || dragActive) return;
    const pos = getPos();
    if (typeof pos !== "number") return;
    const current = editorView.state.doc.nodeAt(pos);
    if (!current || current.type !== node.type) return;
    ev.preventDefault();
    ev.stopPropagation();
    dragActive = true;
    dragFrom = pos;
    dragNode = current;
    dragTarget = null;
    dragAfter = false;
    dragPointer = ev.pointerId;
    dom.classList.add("dragging");
    document.body.classList.add("dd-att-dragging");
    window.addEventListener("pointermove", onDragMove);
    window.addEventListener("pointerup", onDrop);
    window.addEventListener("pointercancel", cancelDrag);
    try {
      grip.setPointerCapture(ev.pointerId);
    } catch {
      /* 某些环境不支持捕获，window 监听已经够用 */
    }
  }

  grip.addEventListener("pointerdown", onDragStart);
  grip.addEventListener("click", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
  });
  grip.draggable = false;
  dom.addEventListener("dragstart", (ev) => {
    if (!dragActive) return;
    ev.preventDefault();
    ev.stopPropagation();
  });

  // 卡片本身不抢编辑器的拖拽 / 选择；只有按钮响应
  dom.addEventListener("mousedown", (ev) => {
    if ((ev.target as HTMLElement)?.closest("button")) ev.stopPropagation();
  });

  fillMeta();
  setTimeout(() => {
    if (!destroyed && editorView.dom.isConnected) fillMeta();
  }, 0);

  return {
    dom,
    update: (next) => {
      if (next.type !== node.type) return false;
      const nextId = String(next.attrs.id ?? "");
      const nextName = String(next.attrs.name ?? "附件");
      if (nextId !== id || nextName !== name) {
        id = nextId;
        name = nextName;
        forceCode = false;
        dom.dataset.docAttachment = id;
        dom.dataset.name = name;
        title.textContent = name;
        ic.innerHTML = iconEl(iconName(kindOf(name), name)).innerHTML;
        collapsePreview();
        fillMeta();
      }
      return true;
    },
    ignoreMutation: () => true,
    destroy: () => {
      destroyed = true;
      cleanupDrag();
      stopActiveVideo();
      stopActiveAudio();
      disposeCodePreview();
      dom.remove();
    },
  };
};

export const attachmentView = $view(attachmentSchema.node, () => view);

export const attachmentPlugins = [attachmentSchema, attachmentView];
