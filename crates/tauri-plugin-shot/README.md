# tauri-plugin-shot

给 Tauri 2 桌面应用用的截图插件：**Alt+A 那种「整屏冻结 → 框选 → 标注 → 交付」的全套流程，一个 crate 带走。**

和宿主只通过三个口子打交道，所以换个项目也能直接用：

- 藏谁 / 叫回谁 —— `set_main_window("main")`
- 回车默认去哪 —— `set_default_action("copy" | "save" | "insert")`
- 插入文档怎么通知 —— emit `shot:committed`，payload `{ path, name }`

覆盖层页面（Vue 单文件 HTML）内嵌在 `assets/overlay.html`，由插件自己的 `shot://` 协议提供，**不占宿主的 `dist/`**。

---

## 接入（三步）

### 1. 加依赖

```toml
# src-tauri/Cargo.toml
[dependencies]
tauri-plugin-shot = { path = "../crates/tauri-plugin-shot" }
# 插件复制图片用官方剪贴板插件，宿主必须也注册它（见第 2 步）
tauri-plugin-clipboard-manager = "2"
```

### 2. 注册

```rust
tauri::Builder::default()
    .plugin(tauri_plugin_clipboard_manager::init())   // copy 这条要用
    .plugin(tauri_plugin_shot::init())
    .setup(|app| {
        tauri_plugin_shot::set_main_window("main");            // 截图时藏它、结束叫回它
        tauri_plugin_shot::set_default_action("copy");         // 回车默认复制
        Ok(())
    })
```

### 3. 权限（capability 两份）

```json
// src-tauri/capabilities/default.json —— 主窗口只要「能发起截图」
{ "windows": ["main"], "permissions": ["shot:allow-start"] }
```

```json
// src-tauri/capabilities/shot.json —— 覆盖层窗口要全套命令 + 关窗 + 聚焦
{
  "identifier": "shot",
  "windows": ["shot-*"],
  "permissions": [
    "core:default",
    "core:window:default",
    "core:window:allow-close",
    "core:window:allow-set-focus",
    "dialog:default",
    "shot:default"
  ]
}
```

`dialog:default` 是「另存为」用的（覆盖层调 `@tauri-apps/plugin-dialog`），所以宿主也要 `.plugin(tauri_plugin_dialog::init())`。

---

## 用法

```rust
// 框选（每个屏都开一层覆盖窗）
tauri_plugin_shot::start(app.handle(), "region")?;

// 全屏：只给光标所在那块屏开窗，进去就整屏预选
tauri_plugin_shot::start(app.handle(), "full")?;
```

前端：

```ts
import { invoke } from "@tauri-apps/api/core";
await invoke("plugin:shot|start", { mode: "region" });
```

点「插入」时，插件把 PNG 落到 `%TEMP%\tauri-plugin-shot-inbox\`（保留 24h），然后：

```ts
import { listen } from "@tauri-apps/api/event";
listen<{ path: string; name: string | null }>("shot:committed", async (e) => {
  // 自己决定怎么进文档：导入附件、插入图片、上传……插件不管
  await myImportAttachment(e.payload.path);
});
```

---

## 命令与事件

| 命令 | 作用 |
| --- | --- |
| `plugin:shot\|start { mode }` | 起一轮：`region` / `full` |
| `plugin:shot\|info { label }` | 覆盖层取自己那块屏的数据（冻结帧地址、预选区、默认去向） |
| `plugin:shot\|ready { label }` | 页面画好了，亮窗 + 抢焦点 |
| `plugin:shot\|window_at { x, y }` | 光标下的顶层窗口（整窗吸附） |
| `plugin:shot\|commit { png, action, dest, name }` | 交付：`copy` / `save` / `insert` |
| `plugin:shot\|cancel` | 取消，关窗、删冻结帧、恢复主窗口 |

| 事件 | 时机 |
| --- | --- |
| `shot:committed` | `action = insert` 且临时文件已落盘，payload `{ path, name }` |

`shot://` 协议同时提供 `mon-<n>.png`（冻结帧，只认当前会话目录）和 `overlay.html`（内嵌页面）。

---

## 覆盖层里的操作

| 操作 | 效果 |
| --- | --- |
| 拖动 | 框选 |
| 单击高亮的窗口 | 选中整个窗口 |
| 双击选区内部 | 直接完成，按默认去向交付（复制 / 另存 / 插入） |
| 双击某个窗口 | 等同「选中整窗 + 完成」，一次把那个窗口截走 |
| `Enter` | 框选阶段进标注；标注阶段完成 |
| `1`–`9` | 切标注工具 |
| `Ctrl+C` / `Ctrl+S` | 复制 / 另存 |
| `Ctrl+Z` / `Ctrl+Shift+Z` | 撤销 / 重做 |
| `Esc` | 取消（正在输入文字时先关掉输入框） |

「双击完成」只在选区里生效：双击底部工具条、文本框，或当前挂着编号工具时都不算收工——编号本来就是「点一下落一个号」，双击是在连放两个号。

---

## 改界面

覆盖层源码在宿主的 `src/shot/`（`ShotOverlay.vue` + `shot.scss`），构建资产：

```bash
pnpm build:shot-ui     # vite build --config vite.shot.config.ts && node scripts/build-shot-overlay.mjs
```

产物落在 `assets/overlay.html`（单文件，约 106 KB）。**这个文件要一起提交**，否则拷走 plugin 的人没法构建。

开发时插件自动指向宿主 Vite dev server 的 `shot.html`（`app.config().build.dev_url`），改样式有 HMR；只有打包后才吃内嵌那份。所以调 UI 时跑 `pnpm tauri dev`，出正式包前记得 `pnpm build:shot-ui`。

---

## 已知边界

- **Windows 优先**：抓屏走 `xcap`（跨平台），但「光标下是哪个窗口」是纯 Win32（`EnumWindows` + DWM 扩展边框 + 隐藏 DWM 过渡）。mac/Linux 上 `window_at` 返回 `None`，整窗吸附失效，框选与标注照常。
- **全局快捷键不在插件里**：`tauri-plugin-global-shortcut` 是单例管理器，插件自己注册会和宿主互相 `unregister_all` 踩掉。快捷键归宿主，插件只暴露 `start()`。
- **移动端不支持**：覆盖层是多窗口 + 抓屏，只有桌面。
- **插入只给路径**：插件不知道宿主的附件管道，落一个临时 PNG 就撒手，接不接、怎么接由宿主决定。