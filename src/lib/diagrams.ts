/**
 * 图表起步模板。
 *
 * 工具栏的「插入图表」和正文右键菜单共用这一份：插进去就能出图，点一下再改内容。
 */

export const DIAGRAM_TEMPLATES = {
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
  mermaid: `flowchart LR
  A[一] --> B[二]`,
} as const;

export type DiagramKind = keyof typeof DIAGRAM_TEMPLATES;

export const CHART_TEMPLATES = {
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

export type ChartKind = keyof typeof CHART_TEMPLATES;

/**
 * 剥掉「内容为空」的图表代码块（```mermaid / ```chart）。
 * 解析阶段这类块会被直接丢掉；写回正文（markdownUpdated）前再兜一层，
 * 避免编辑器内部事务的中间态把空围栏漏存到文件里。
 */
export function stripEmptyDiagramFences(md: string): string {
  const cleaned = md.replace(
    /^```(?:mermaid|chart)[^\n]*\r?\n(?:[ \t]*\r?\n)*```[ \t]*(?=\r?\n|$)/gm,
    ""
  );
  return cleaned.trim() ? cleaned : "";
}
