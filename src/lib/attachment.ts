/**
 * 文档里的文件附件卡片。
 *
 * 图片仍然走 docimg 图片节点；PDF / Word / 文本等文件不能被 <img> 显示，
 * 所以在正文里用一个块级卡片承载：Markdown 中写成普通链接
 *
 *   [项目说明.pdf](docimg://@附件id)
 *
 * 这样导出的 Markdown 仍然是可读的链接，编辑器则把它识别成卡片。
 * 卡片支持预览（PDF / DOCX / TXT / Markdown）和“另存为”。
 */
import { $nodeSchema, $view } from "@milkdown/kit/utils";
import type { NodeViewConstructor } from "@milkdown/kit/prose/view";
import { app, toast } from "./store";
import { attachmentUrl, fetchAttachmentBlob, saveAttachmentAs } from "./api";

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
  if (kind === "doc") return extOf(name).toUpperCase() || "DOCUMENT";
  if (kind === "video") return "VIDEO";
  if (kind === "audio") return "AUDIO";
  if (kind === "image") return "IMAGE";
  return extOf(name).toUpperCase() || "FILE";
}

function iconName(kind: string) {
  if (kind === "image") return "img";
  if (kind === "video" || kind === "audio") return "film";
  if (kind === "pdf" || kind === "doc") return "file";
  return "inbox";
}

type PreviewMode = "pdf" | "docx" | "text" | "none";

function previewMode(name: string): PreviewMode {
  const ext = extOf(name);
  if (ext === "pdf") return "pdf";
  if (ext === "docx") return "docx";
  if (ext === "txt" || ext === "md" || ext === "markdown") return "text";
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
      pm === "none" ? "这种格式暂时不能在编辑器里预览，可以点“另存为”保存原文件" : "在编辑器里预览";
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
    state.textContent = pm === "docx" ? "正在排版 Word 文档…" : "正在加载预览…";
    panel.appendChild(state);

    try {
      if (pm === "pdf") {
        const frame = document.createElement("iframe");
        frame.className = "md-att-pdf";
        frame.src = attachmentUrl(id);
        frame.title = name;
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

  function collapsePreview() {
    previewOpen = false;
    rendered = false;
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
      dom.remove();
    },
  };
};

export const attachmentView = $view(attachmentSchema.node, () => view);

export const attachmentPlugins = [attachmentSchema, attachmentView];
