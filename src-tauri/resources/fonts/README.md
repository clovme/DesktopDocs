# 内置字体库

安装后位于可执行程序同级的 `fonts/` 目录，应用启动时读取 `fonts.json`，通过 `appfont://` 协议按需加载，
无需用户系统里装有这些字体。

| id | 名称 | 用途 | 来源与授权 |
| --- | --- | --- | --- |
| noto-sans-sc | 思源黑体 | 界面字体 | Google Fonts / Noto Sans SC，OFL |
| noto-serif-sc | 思源宋体 | 正文默认 | Google Fonts / Noto Serif SC，OFL |
| lxgw-wenkai | 霞鹜文楷 | 可选正文 | github.com/lxgw/LxgwWenKai，OFL |
| jetbrains-mono | JetBrains Mono | 代码 | Google Fonts / JetBrains Mono，OFL |
| harmonyos-sans-sc | 鸿蒙黑体 | 界面 / 正文 | 华为 HarmonyOS Sans（免费商用协议，见 `HarmonyOS-Sans-LICENSE.txt`） |
| ms-yahei | Microsoft YaHei UI | 界面默认 | Windows 自带，**不随包分发**，按系统字体族名 `Microsoft YaHei UI` 引用 |
| ubuntu | Ubuntu | 西文界面 | Google Fonts / Ubuntu，OFL |
| ubuntu-mono | Ubuntu Mono | 代码 | Google Fonts / Ubuntu Mono，OFL |

思源系列与霞鹜文楷做过子集化（ASCII + 拉丁扩展 + 常用符号 + 中日韩标点 + GBK 全部汉字，约 2.3 万字符），存 woff2。

鸿蒙黑体按授权要求 **原样分发、不修改字形**，因此直接放完整 TTF，不做子集化、不做格式转换，
字体文件里自带 `LICENSE.txt`（本目录存为 `HarmonyOS-Sans-LICENSE.txt`），界面上也保留了字体名称署名。

微软雅黑是专有字体，授权不允许再分发，所以只在 `fonts.json` 里写 `"local": "Microsoft YaHei UI"`：
用装了雅黑 UI（Windows 8 及以后自带）的机器上的那一份，显示名也写作 `Microsoft YaHei UI`，没装则自动回落到思源黑体。

想自己换字体：把 woff2 / ttf 丢进本目录，在 `fonts.json` 里按同样的结构加一条即可，无需改代码。
`format` 字段写 `woff2` 或 `truetype`；只有系统字体、没有文件时写 `"files": []` 加 `"local": "<字体族名>"`。
