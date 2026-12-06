/**
 * 编辑器实验台：只给开发时看样式和交互用，不参与正式打包。
 * 打开 /lab.html 就能看到一篇写满各种块的样例文档。
 */
import { createApp, h } from "vue";
import MilkdownEditor from "../components/MilkdownEditor.vue";
import ContextMenu from "../components/ContextMenu.vue";
import { app } from "../lib/store";
import * as editor from "../lib/editor";
import "../styles/index.scss";

// 调试用把手：CDP 里可以直接调编辑器命令
(window as any).__dd = editor;

const code = [
  "type ShotMode = \"region\" | \"full\";",
  "",
  "export async function startShot(mode: ShotMode) {",
  "  const overlay = await createOverlay(mode);",
  "  overlay.on(\"commit\", async (png: Blob, action: string) => {",
  "    if (action === \"copy\") {",
  "      await writeClipboard(png);",
  "    } else if (action === \"save\") {",
  "      const path = await pickPath();",
  "      await writeFile(path, png);",
  "    } else {",
  "      const name = suggestedName();",
  "      await commitToInbox(png, name);",
  "    }",
  "    overlay.close();",
  "  });",
  "  overlay.on(\"cancel\", () => overlay.close());",
  "  return overlay;",
  "}",
  "",
  "// 24 行左右，够触发折叠",
  "const FOLD_ROWS = 6;",
  "const OPEN_ROWS = 18;",
  "export const rows = { FOLD_ROWS, OPEN_ROWS };",
].join("\n");

const md = `# 编辑器实验台

这一段用来看看正文的排版：字号、行距、段间距，以及**加粗**、*斜体* 和 \`行内代码\` 的效果。

## 代码块

\`\`\`ts
${code}
\`\`\`

## 公式

行内公式 $E = mc^2$ 和块级公式：

$$
\\int_{-\\infty}^{\\infty} e^{-x^2} \\, dx = \\sqrt{\\pi}
$$

## 流程图

\`\`\`mermaid
flowchart TD
  A[按下快捷键] --> B{有没有权限}
  B -->|有| C[抓屏]
  B -->|没有| D[弹提示]
  C --> E[框选]
  E --> F[标注]
  F --> G[复制或保存]
\`\`\`

## 统计图

\`\`\`chart
type: bar
title: 月度新增文档
labels: 1月, 2月, 3月, 4月
data: 12, 35, 28, 41
\`\`\`
`;

app.mode = "edit";
app.settings.mathEnabled = true;
app.settings.mermaidEnabled = true;
app.settings.chartEnabled = true;

createApp({
  setup() {
    return () =>
      h("div", null, [
        h("div", { class: "paper", style: "padding: 40px 56px; max-width: 860px; margin: 0 auto" }, [
          h(MilkdownEditor, { markdown: md, docPath: "lab.md" }),
        ]),
        h(ContextMenu),
      ]);
  },
}).mount("#app");