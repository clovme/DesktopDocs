// 程序显示名：写死在代码里。改名只改这一处常量（外加 tauri.conf.json 的 productName /
// 窗口 title、index.html 的 <title>、src/lib/brand.ts），改完重新打包发布。
/// 托盘 tooltip、托盘「退出 …」菜单都取这一份
pub const APP_NAME: &str = "文档笔记";
