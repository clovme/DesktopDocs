import { createApp } from "vue";
import App from "./App.vue";
import MdWindow from "./views/MdWindow.vue";
import "./styles/index.scss";
import { APP_NAME } from "./lib/brand";

// 后端另开的临时预览窗口会带 ?mdwin=1：挂只读预览，不挂主界面，
// 这样预览窗口不碰主窗口的任何状态（当前文档、编辑中内容、锁）。
const previewWin = new URLSearchParams(location.search).has("mdwin");

// 页面 title 跟着程序名常量走（index.html 里那份是静态兜底）
if (!previewWin) document.title = APP_NAME;

createApp(previewWin ? MdWindow : App).mount("#app");
