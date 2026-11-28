import { createApp } from "vue";
import App from "./App.vue";
import "./styles/index.scss";
import { APP_NAME } from "./lib/brand";

// 页面 title 跟着程序名常量走（index.html 里那份是静态兜底）
document.title = APP_NAME;

createApp(App).mount("#app");
