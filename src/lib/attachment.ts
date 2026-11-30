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
import { app, toast } from "./store";
import { attachmentUrl, fetchAttachmentBlob, saveAttachmentAs } from "./api";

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

function kindOf(name: string) {
  return EXT_KIND[extOf(name)] ?? "other";
}

function fmtSize(n: number) {
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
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

function iconName(kind: string) {
  if (kind === "image") return "img";
  if (kind === "video" || kind === "audio") return "film";
  if (kind === "html") return "html";
  if (kind === "pdf" || kind === "doc") return "file";
  return "inbox";
}

type PreviewMode = "pdf" | "docx" | "text" | "html" | "video" | "none";

function previewMode(name: string): PreviewMode {
  const ext = extOf(name);
  if (ext === "pdf") return "pdf";
  if (ext === "docx") return "docx";
  if (ext === "html" || ext === "htm") return "html";
  if (ext === "txt" || ext === "md" || ext === "markdown") return "text";
  if (kindOf(name) === "video") return "video";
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
  film:
    '<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M10 9.2l4.6 2.8-4.6 2.8Z"/><path d="M8 2.8v2.2M16 2.8v2.2"/>',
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

const view: NodeViewConstructor = (node, editorView) => {
  const dom = document.createElement("div");
  dom.className = "md-attachment-card";
  dom.contentEditable = "false";

  let id = String(node.attrs.id ?? "");
  let name = String(node.attrs.name ?? "附件");
  let previewOpen = false;
  let destroyed = false;
  let rendered = false;
  let activeVideo: HTMLVideoElement | null = null;

  const head = document.createElement("div");
  head.className = "md-att-head";
  const ic = iconEl(iconName(kindOf(name)));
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
  const saveBtn = document.createElement("button");
  saveBtn.type = "button";
  saveBtn.textContent = "另存为";
  saveBtn.title = "把附件解密后另存到电脑上";
  actions.append(previewBtn, saveBtn);
  head.append(ic, text, actions);

  const panel = document.createElement("div");
  panel.className = "md-att-preview";
  dom.append(head, panel);

  function fillMeta() {
    const a = app.attachments.find((x) => x.id === id);
    const kind = a?.kind ?? kindOf(name);
    meta.textContent = `${labelOf(kind, name)}${a ? ` · ${fmtSize(a.size)}` : ""}`;
    const pm = previewMode(name);
    previewBtn.textContent = previewOpen ? "收起" : pm === "none" ? "无法预览" : "预览";
    previewBtn.disabled = pm === "none";
    previewBtn.title =
      pm === "none"
        ? "这种格式暂时不能在编辑器里预览，可以点“另存为”保存原文件"
        : pm === "html"
          ? "在编辑器里静态预览 HTML，脚本不会运行"
          : pm === "video"
            ? "在编辑器里边下边播，拖动进度只取需要的片段"
            : "在编辑器里预览";
    previewBtn.classList.toggle("on", previewOpen);
  }

  async function renderPreview() {
    if (!previewOpen || rendered || destroyed) return;
    const pm = previewMode(name);
    if (pm === "none") return;
    rendered = true;
    panel.innerHTML = "";
    panel.classList.add("open");
    const state = document.createElement("div");
    state.className = "md-att-preview-state";
    state.textContent =
      pm === "docx" ? "正在排版 Word 文档…" : pm === "video" ? "正在加载视频…" : "正在加载预览…";
    panel.appendChild(state);

    try {
      if (pm === "video") {
        // 交给 WebView 自己的媒体栈：preload=metadata 只先取头部，
        // docimg 协议支持 Range 后，播放/拖动才会按需取后面的片段。
        const wrap = document.createElement("div");
        wrap.className = "md-att-video";
        const video = document.createElement("video");
        video.controls = true;
        video.preload = "metadata";
        video.playsInline = true;
        video.setAttribute("aria-label", name);
        const reveal = () => {
          if (state.isConnected) state.remove();
        };
        video.addEventListener("loadedmetadata", reveal);
        video.addEventListener("loadeddata", reveal);
        video.addEventListener("error", () => {
          if (destroyed) return;
          state.className = "md-att-preview-state error md-att-video-error";
          state.textContent = "这个视频的编码当前 WebView 播不了，可以点“另存为”用本地播放器打开";
          if (!state.isConnected) wrap.appendChild(state);
        });
        video.src = attachmentUrl(id);
        activeVideo = video;
        wrap.append(video, state);
        panel.appendChild(wrap);
        video.load();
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

  function collapsePreview() {
    previewOpen = false;
    rendered = false;
    stopActiveVideo();
    panel.innerHTML = "";
    panel.classList.remove("open");
    fillMeta();
  }

  previewBtn.addEventListener("click", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    if (previewMode(name) === "none") return;
    previewOpen = !previewOpen;
    fillMeta();
    if (previewOpen) void renderPreview();
    else collapsePreview();
  });

  saveBtn.addEventListener("click", async (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    try {
      const dest = await saveAttachmentAs(`docimg://@${id}`, name);
      if (dest) {
        const saved = dest.split(/[\\/]/).pop() || name;
        toast(`已另存为：${saved}`);
      }
    } catch (e: any) {
      toast(`另存为失败：${e?.message ?? e}`);
    }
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
        title.textContent = name;
        collapsePreview();
        fillMeta();
      }
      return true;
    },
    ignoreMutation: () => true,
    destroy: () => {
      destroyed = true;
      stopActiveVideo();
      dom.remove();
    },
  };
};

export const attachmentView = $view(attachmentSchema.node, () => view);

export const attachmentPlugins = [attachmentSchema, attachmentView];
