# tauri-plugin-shot 使用说明

一个可以直接搬进别的 Tauri 2 项目的**原生截图插件**：冻结帧 + 框选 + 整窗吸附 + 九种标注 + 复制 / 另存 / 置顶 / 交给宿主。

覆盖层完全不带 WebView —— 没有覆盖层页面、没有 HTML / Vue / Canvas、没有一笔 IPC 传位图。抓屏后的位图直接交给专用 Win32 UI 线程，用 GDI / GDI+ 双缓冲自己画。

- **平台**：仅 Windows（Windows 10 1809 及以上）。非 Windows 调用 `start` 会返回「原生截图目前仅支持 Windows」。
- **框架**：Tauri 2（`tauri = "2"`）。
- **依赖**：`xcap`（抓屏）、`image`（PNG 编码，仅保存/插入时用）、`windows-sys`（Win32）。

---

## 1. 能做什么

| 能力 | 说明 |
| --- | --- |
| 多屏冻结帧 | 每块显示器一个无边框全屏覆盖窗，画面在打开瞬间冻结，之后的操作不再受桌面变化影响 |
| 框选 / 整窗吸附 | 拖动框选；鼠标划过窗口时描边并显示窗口标题，单击即选整窗（按 Z 序取顶层窗口，并用 DWM 外框修正阴影） |
| 已有选区再调整 | 拖内部移动、拖八个控制点缩放，悬停时鼠标变成对应的缩放箭头 |
| 九种标注 | 矩形、椭圆、箭头、画笔、高亮、马赛克、文字、编号、便签 |
| 撤销 / 重做 | 整体撤销重做，标注里也支持 |
| 三种去向 | 复制到剪贴板、另存 PNG、把临时 PNG 交给宿主（走事件，不进 IPC）；另有「置顶」把画面贴回桌面 |
| 取色放大镜 | 还没圈选区时跟随光标：6 倍放大 + 十字线 + 屏幕坐标 + 色值 |
| 零额外依赖 | 复制直接写 `CF_DIB`，另存用原生保存对话框，不要求宿主装剪贴板插件 |

---

## 2. 接进一个新项目

### 2.1 把插件拷过去

把整个 `crates/tauri-plugin-shot/` 目录复制到你项目里（`permissions/`、`build.rs`、`Cargo.toml` 都要带上）。`Cargo.toml` 里的 `links = "tauri-plugin-shot"` **不能删** —— 权限清单靠它被宿主解析到。

在你的 workspace 里加成员，或者直接用路径依赖：

```toml
# src-tauri/Cargo.toml
[dependencies]
tauri-plugin-shot = { path = "../crates/tauri-plugin-shot" }
```

`windows-sys` 的各 feature 已经在插件自己的 `Cargo.toml` 里声明了，宿主不用再管。

### 2.2 注册插件并配置

```rust
// src-tauri/src/lib.rs
tauri::Builder::default()
    .plugin(tauri_plugin_shot::init())
    .setup(|app| {
        // 截图时隐藏、完成后恢复哪个窗口（不设则按 "main"）
        tauri_plugin_shot::set_main_window("main");
        // Enter / 双击的默认去向：copy | save | insert（不设则 copy）
        tauri_plugin_shot::set_default_action("copy");
        // 开截图前要不要先把自己的主窗口藏起来，避免拍到自己（默认 true）
        tauri_plugin_shot::set_hide_window(true);
        Ok(())
    })
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
```

隐藏主窗口前，插件会先关掉这个窗口的 DWM 过渡动画，等合成器提交一帧再抓屏，所以冻结帧里不会留下自己半透明的残影。

### 2.3 给主窗口加权限

```json
// src-tauri/capabilities/default.json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "windows": ["main"],
  "permissions": ["core:default", "shot:allow-start"]
}
```

- `shot:allow-start`：前端可以用 `invoke("plugin:shot|start")` 发起点截图。
- `shot:allow-cancel`：只在前端需要主动取消时才加。
- 也可以用整包默认权限 `shot:default`（= start + cancel）。

原生覆盖层本身不经过 WebView 权限模型，不需要任何 `shot-*` 窗口 capability。

> 注意：不起作用的最常见原因就是漏了这一步，`invoke` 会报 `not allowed`。

### 2.4 触发截图

**Rust 侧**（快捷键、托盘、菜单都走这个入口）：

```rust
// 每块屏都铺覆盖层，等用户框选
tauri_plugin_shot::start(&app, "region")?;

// 只处理光标所在那块屏，并且预选整屏，直接进标注阶段
tauri_plugin_shot::start(&app, "full")?;

// 取消当前会话
tauri_plugin_shot::cancel();
```

**前端侧**：

```ts
import { invoke } from "@tauri-apps/api/core";

await invoke("plugin:shot|start", { mode: "region" }); // "region" | "full"
await invoke("plugin:shot|cancel");
```

`start` 只是把请求投递到插件自己的 UI 线程，立刻返回，不会阻塞宿主事件循环。

全局快捷键请用宿主自己的 `tauri-plugin-global-shortcut` 注册，回调里调 `start`。**注意先确认组合键没被别的软件占用**（Windows 上 `Alt+A` 常被输入法或截图工具抢走，`RegisterHotKey` 会直接失败）。

---

## 3. 结果怎么拿

### copy（默认）

直接写 Windows 剪贴板的 `CF_DIB`，粘贴到画图、Office、浏览器、微信都认；不依赖宿主注册剪贴板插件。

### save

弹原生「另存为」对话框（`GetSaveFileNameW`），默认文件名带时间戳。选择路径期间会先把覆盖层隐藏，避免顶层全屏窗口挡住对话框。

### insert

插件把最终选区编码成 PNG，落到：

```
%TEMP%\tauri-plugin-shot-inbox\<名字>-<时间戳>.png
```

然后向 `set_main_window` 指定的窗口 emit 一个事件，payload 是 `{ path, name }`。宿主接住它，走自己的附件管道即可（加密入库、生成封面、正文引用这些插件一概不管）：

```ts
import { listen } from "@tauri-apps/api/event";

listen<{ path: string; name: string | null }>("shot:committed", async (e) => {
  const added = await api.importAttachments([e.payload.path]); // 你项目里的附件导入
  if (added[0]) await insertIntoActiveDoc(added[0]);
});
```

临时目录里超过 24 小时的文件会在下次插入时自动清掉。

> 事件是 `emit_to(main_window)`，所以 `set_main_window` 写的 label 必须真实存在，否则没人收到。

---

## 4. 用户操作

### 框选阶段

| 操作 | 效果 |
| --- | --- |
| 拖动 | 框出选区 |
| 框选时按住 `Shift` | 锁成正方形（边长取较长的一边，夹在屏幕内）；拖四角改尺寸时同样锁正方形 |
| 单击窗口 | 选中整个窗口 |
| 双击选区 | 按默认去向直接完成 |
| 拖选区内部 | 移动选区 |
| 拖八个控制点 | 缩放选区 |
| `Enter` | 进入标注阶段 |
| `Esc` | 取消整轮截图 |
| 鼠标移到边缘 / 四角 | 指针变成对应的缩放箭头 |

还没圈出选区时，桌面保持原样**不压暗**，只有圈定之后才把选区外压暗；同时光标旁跟一块取色放大镜（6 倍放大、十字线、屏幕坐标、`#RRGGBB` 色值），靠到屏幕边缘会自动翻到另一侧，鼠标移到工具条上时自动隐藏。

### 标注阶段

| 操作 | 效果 |
| --- | --- |
| 工具条 | 一行白色圆角浮条，右边缘与选区右边缘对齐；优先挂在选区下方，放不下翻到上方 |
| 形状族 / 线条族 | 下拉按钮组：点主体用当前工具，点小三角弹出面板（矩形·椭圆 / 箭头·画笔·高亮） |
| 同一工具再点一次 | 取消选择（药丸失去强调色、属性条收起），此时拖选区内部是移动选区 |
| 下方属性条 | 七色 + 四档线宽，与浮条左对齐；线宽档位会记住，下一轮截图仍是这一档（存在 `%TEMP%\desktopdocs-shot-width.txt`，删掉就回最细） |
| 选中工具后拖动 | 画标注 |
| 拖动时按住 `Shift` | 矩形 / 椭圆锁正方形 / 正圆，箭头 / 画笔 / 高亮锁水平或垂直 |
| `1`–`9` | 矩形、椭圆、箭头、画笔、高亮、马赛克、文字、编号、便签 |
| `Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` | 撤销 / 重做 |
| `Ctrl+C` / `Ctrl+S` | 复制 / 另存 |
| 「置顶」按钮 | 把当前画面贴回桌面原位置，成一个置顶贴图小窗 |
| `Enter` 或「完成」 | 按默认去向完成 |
| `Esc` | 取消；正在输入文字时先关掉输入框 |
| 文字 / 便签 | `Enter` 提交、`Shift+Enter` 换行、`Esc` 放弃（原生 `EDIT` 控件，中文输入法正常） |

### 置顶贴图（贴图小窗）

工具条上的「置顶」把当前选区钉在桌面上，用来一边看参照一边改东西。贴图是独立的窗口组，**不随截图会话消失**：

| 操作 | 效果 |
| --- | --- |
| 拖动贴图 | 移动位置（限制在虚拟桌面内，跑不出屏幕） |
| 滚轮 | 缩放 0.15×–4×，以窗口中心为锚点；放大上限不超过屏幕尺寸 |
| 悬停右上角 | 出现圆形 × 按钮，点它关闭 |
| 右键 / 双击 / `Esc` | 关闭贴图 |
| `Ctrl+C`（选中贴图时） | 把这张贴图复制到剪贴板 |
| 光标 | 贴图上保持普通箭头，不会变成移动十字 |

再次截图时，已经在桌面上的贴图会先自动隐藏（不挡框选、也不会被截进新图），这一轮结束后自动回来。贴图窗口类名 `DesktopDocsNativeShotPin`，状态放在 `PINS` 这个 `thread_local` 里，和 `SESSION` 分开。

---

## 5. 想改样式改哪里

配色、尺寸这些常量都在 `src/native.rs` 顶部（颜色、每屏会话一份的全局状态也在那儿），
工具条的排版常量在 `src/native/toolbar.rs`，都是逻辑像素（会乘显示器缩放）：

| 常量 | 当前值 | 作用 |
| --- | --- | --- |
| `TB_PAD` / `TB_BTN` / `TB_ICON` | 7 / 36 / 24 | 浮条内边距、按钮边长、图标视图框（图标按 24×24 视图绘制） |
| `TB_RADIUS` / `TB_PROPS_H` | 13 / 46 | 按钮圆角、属性条高度（浮条高 = `TB_PAD*2 + TB_BTN` = 50） |
| `TB_MENU_W` / `TB_MENU_ITEM` | 128 / 34 | 下拉面板宽度、单项高度 |
| `WIDTHS` | `[2, 3, 5, 8]` | 四档线宽，首次启动默认第一档（最细），之后沿用上次选的档 |
| `COLORS` | 7 色 | 属性条色板，默认第一个 |
| `ACCENT` / `DANGER` / `HOVER_BG` | 紫 / 红 / 浅灰 | 强调色、取消色、悬停底色 |
| `PIN_BORDER` / `PIN_CLOSE_BG` | 灰紫 / 近黑 | 置顶贴图的描边与关闭按钮底色 |
| `PIN_MIN_ZOOM` / `PIN_MAX_ZOOM` | 0.15 / 4.0 | 贴图滚轮缩放的上下限 |
| 边距 / 压暗 | `118/255` 不透明度 | 选区外蒙层浓度 |

默认工具是形状族 `矩形`、线条族 `箭头`，在 `Session::new` 里改 `shape_tool` / `line_tool`。

图标是 24×24 视图框里的描边路径（`Icon` 枚举 + `IconPen`），描边宽度按视图框等比缩放，所以改 `TB_ICON` 不用另外调线宽。

---

## 6. 常见坑

| 现象 | 原因 / 处理 |
| --- | --- |
| `invoke` 报 not allowed | capability 里没加 `shot:allow-start` |
| 按了快捷键没反应 | 组合键被别的程序 `RegisterHotKey` 占用了（Windows 上 `Alt+A` 最常见），换个键或给用户可配置 |
| 截图里拍到了自己的窗口 | 关掉 `set_hide_window(true)` 以外的路径，或主窗口 label 与 `set_main_window` 不一致 |
| 插入没反应 | 没监听 `shot:committed`，或 `set_main_window` 的 label 写错 |
| 覆盖层不出现 | 非 Windows 平台；或抓屏被独占全屏 / DRM 内容挡住（受底层 `xcap` 限制） |
| 多屏位置错位 | 覆盖层按物理像素 + 虚拟桌面坐标实现，混合 DPI 的多屏需要实测 |

其他已知边界：HDR 屏色彩可能偏；标注只能整体撤销重做，不支持选中单个对象再改；马赛克是固定块大小。

---

## 7. 搬走时的检查清单

- [ ] 复制 `crates/tauri-plugin-shot/` 整个目录，保留 `permissions/` 和 `build.rs`
- [ ] `Cargo.toml` 里 `links = "tauri-plugin-shot"` 保留
- [ ] 宿主 `Cargo.toml` 加 path 依赖
- [ ] `.plugin(tauri_plugin_shot::init())`
- [ ] `set_main_window` / `set_default_action` / `set_hide_window` 三行配置
- [ ] capability 加 `shot:allow-start`（需要前端取消再加 `shot:allow-cancel`）
- [ ] 需要「插入」就监听 `shot:committed` 并把临时文件接进附件管道
- [ ] 注册一个不冲突的全局快捷键，回调里 `start(&app, "region")`
- [ ] `cargo build` 确认 Windows 目标下零警告

---

## 8. 源码结构

```text
crates/tauri-plugin-shot/
  src/lib.rs       插件入口：init、三个配置项、start/cancel、restore_main
  src/native.rs    原生截图的顶层：常量、全局状态、UI 线程与消息循环、会话生命周期
  src/native/
    session.rs     会话状态、工具枚举、撤销栈、线宽记忆
    input.rs       覆盖层窗口过程、鼠标 / 键盘输入
    geom.rs        坐标换算、控制点命中、Shift 约束
    paint.rs       底图、选区蒙层、控制点、取色放大镜
    ops.rs         矩形 / 椭圆 / 箭头 / 画笔 / 高亮 / 马赛克的绘制
    toolbar.rs     工具条数据、布局、动作分发
    toolbar_view.rs 工具条绘制（浮条、按钮、下拉面板、提示）
    icons.rs       图标描边笔与 24×24 图标路径
    gfx.rs         GDI / GDI+ 基础设施（Dib、Gfx、填充描边、字体）
    pin.rs         置顶贴图小窗
    deliver.rs     合成与复制 / 另存 / 插入、文字便签输入框
  src/capture.rs   xcap 抓屏 → 内存 RGBA 位图（不做 PNG 中间层）
  src/hit.rs       Z 序枚举顶层窗口 + DWM 外框修正 + 主窗口过渡开关
  src/naming.rs    插入用临时件命名、非法字符清洗、24 小时清理
  permissions/     start / cancel 的 ACL 声明
```