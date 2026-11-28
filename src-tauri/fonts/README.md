# 内置字体库

安装后位于可执行程序同级的 `fonts/` 目录，应用启动时读取 `fonts.json`，通过 `appfont://` 协议按需加载，
无需用户系统里装有这些字体。

全部字体均为 SIL Open Font License 1.1（见 `OFL.txt`），允许随应用再分发。

| id | 名称 | 用途 | 来源 |
| --- | --- | --- | --- |
| noto-sans-sc | 思源黑体 | 界面字体 | Google Fonts / Noto Sans SC |
| noto-serif-sc | 思源宋体 | 正文默认 | Google Fonts / Noto Serif SC |
| lxgw-wenkai | 霞鹜文楷 | 可选正文 | github.com/lxgw/LxgwWenKai |
| jetbrains-mono | JetBrains Mono | 代码 | Google Fonts / JetBrains Mono |

字形做了子集化：ASCII + 拉丁扩展 + 常用符号 + 中日韩标点 + GBK 全部汉字（约 2.3 万字符），
转成 woff2，四个字族合计约 19 MB。

想自己换字体：把 woff2/ttf 丢进本目录，在 `fonts.json` 里按同样的结构加一条即可，无需改代码。
