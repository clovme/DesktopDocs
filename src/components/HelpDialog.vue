<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import Icon from "./Icon.vue";
import { openDoc, refreshTree, toast } from "../lib/store";
import { ensureWelcomeDoc } from "../lib/api";

const props = defineProps<{ open: boolean }>();
const emit = defineEmits<{ (e: "close"): void }>();

const NAV = [
  { id: "start", name: "快速开始", icon: "info" },
  { id: "edit", name: "编辑与插入", icon: "pen" },
  { id: "attach", name: "附件与预览", icon: "clip" },
  { id: "secure", name: "加密与找回", icon: "shield" },
  { id: "backup", name: "备份与恢复", icon: "cloudSync" },
  { id: "shot", name: "截图", icon: "shot" },
  { id: "voice", name: "语音朗读", icon: "volume" },
  { id: "keys", name: "快捷键", icon: "key" },
  { id: "data", name: "数据在哪", icon: "database" },
];

const active = ref("start");
const manualBusy = ref(false);

/** 弹窗自己监听 Esc：即使刚好自动锁定、主界面不再处理快捷键，也能关掉 */
function onKey(e: KeyboardEvent) {
  if (!props.open || e.key !== "Escape") return;
  e.preventDefault();
  emit("close");
}
watch(
  () => props.open,
  (v) => {
    if (v) window.addEventListener("keydown", onKey);
    else window.removeEventListener("keydown", onKey);
  },
  { immediate: true }
);
onBeforeUnmount(() => window.removeEventListener("keydown", onKey));

/** 打不开内置说明时至少让用户看到原因，不要静默 */
async function openManual() {
  if (manualBusy.value) return;
  manualBusy.value = true;
  try {
    const path = await ensureWelcomeDoc();
    await refreshTree();
    await openDoc(path);
    emit("close");
  } catch (e) {
    toast(`打开使用文档失败：${e instanceof Error ? e.message : e}`);
  } finally {
    manualBusy.value = false;
  }
}
</script>

<template>
  <Teleport to="body">
    <div v-if="props.open" class="dd-modal" @click.self="emit('close')">
      <div class="dd-modal-card fade-up help-card">
        <header class="help-hd">
          <div class="help-title">
            <span class="help-logo"><Icon name="help" /></span>
            <div>
              <h3>帮助</h3>
              <p>DesktopDocs 使用手册</p>
            </div>
          </div>
          <button class="help-x" title="关闭 (Esc)" @click="emit('close')">
            <Icon name="close" size="sm" />
          </button>
        </header>

        <div class="help-body">
          <nav class="help-nav">
            <button
              v-for="n in NAV"
              :key="n.id"
              class="help-nav-item"
              :class="{ on: active === n.id }"
              @click="active = n.id"
            >
              <Icon :name="n.icon" size="sm" />
              <span>{{ n.name }}</span>
            </button>
          </nav>

          <div class="help-main">
            <section v-if="active === 'start'">
              <h4>开始使用</h4>
              <ul>
                <li>左侧是目录树，中间是编辑区，右侧是大纲 / 属性 / 附件。</li>
                <li><kbd>Ctrl</kbd> + <kbd>N</kbd> 新建文档，<kbd>Ctrl</kbd> + <kbd>S</kbd> 立即保存；停笔约两秒也会自动保存。</li>
                <li><kbd>Ctrl</kbd> + <kbd>K</kbd> 搜索标题、标签和正文；编辑 / 源码 / 阅读三种视图随时切换。</li>
                <li>第一次打开新数据文件夹会要求设置数据库密码，正式版不能跳过。</li>
              </ul>
              <div class="help-tip"><Icon name="info" size="sm" />左侧目录树的顺序可以拖动调整，顺序存在数据文件夹的设置里，会跟着备份走。</div>
            </section>

            <section v-else-if="active === 'edit'">
              <h4>编辑与插入</h4>
              <ul>
                <li>工具栏可以插入链接、图片、附件、表格、公式、图表和分隔线。</li>
                <li>图片和附件都会先加密收进库里，正文只保存引用，不塞 base64，也不在数据文件夹留明文。</li>
                <li>公式、Mermaid、统计图需要先在「设置 › 编辑器扩展」打开，插入后单击图形可就地改源码。</li>
                <li>源码视图改的是 Markdown 原文；阅读视图只用于看，不会改内容。</li>
                <li>剪贴板里的图片可以直接粘贴，自动进附件库并插到光标处。</li>
              </ul>
            </section>

            <section v-else-if="active === 'attach'">
              <h4>附件与预览</h4>
              <ul>
                <li>拖文件进编辑区，或用工具栏的纸夹按钮；<kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>A</kbd> 打开附件库。</li>
                <li>图片、音视频直接在卡片里播放；PDF、Word、PPT、Excel、PSD 由内置渲染器显示。</li>
                <li>预览默认在内存里解密；超过「设置 › 附件预览 › 预览内存上限」的大文件才解密到本机临时目录，按需读取，不常驻内存。</li>
                <li>用系统程序打开会写一份临时副本，文件名只用附件 id，不暴露原始文件名；锁定、退出、启动都会自动清，也能在「设置 › 通用」手动清。</li>
                <li>「另存为」会把文件解密到你选择的位置，这一步是你主动要求的导出。</li>
              </ul>
            </section>

            <section v-else-if="active === 'secure'">
              <h4>加密与找回</h4>
              <ul>
                <li><b>数据库密码</b>锁住库文件本身，没有它打不开库。</li>
                <li><b>恢复密钥</b>在首次设密后建议开启：忘记数据库密码时用它重置。密钥只显示一次，用过一次会换新的，请抄下来或存进密码管理器。</li>
                <li><b>访问密码</b>是应用层锁屏，可以留空；它和数据库密码不是一回事，互不替代。</li>
                <li><kbd>Ctrl</kbd> + <kbd>L</kbd> 立即锁定；空闲自动锁定时间在「设置 › 通用」。</li>
                <li>正文和附件都是 AES-GCM 密文，搜索索引只存 HMAC 前缀，单独拿到索引文件也还原不出正文。</li>
              </ul>
              <div class="help-warn"><Icon name="shield" size="sm" />恢复密钥不要放进文档库、备份目录或笔记里。</div>
            </section>

            <section v-else-if="active === 'backup'">
              <h4>备份与恢复</h4>
              <ul>
                <li>「设置 › 备份」把整个数据文件夹做成 Git 快照：每次一个 <code>snap-时间</code> 标签，不推进分支，不会冲突。</li>
                <li>可以设置自动提交、自动推送、保留数量和推送间隔；建议使用私有仓库。</li>
                <li>正文和附件是密文，但仓库里仍能看到文件名和目录结构，敏感命名要注意。</li>
                <li>「从快照恢复」会恢复到<b>新文件夹</b>，不覆盖当前库；恢复后可以一键切换过去，加密库需要重新输数据库密码。</li>
                <li>快照列表只列本机已有的标签；别的机器推上去的新快照，需要先同步到本机才会出现在列表里。</li>
              </ul>
            </section>

            <section v-else-if="active === 'shot'">
              <h4>截图</h4>
              <ul>
                <li>默认快捷键 <kbd>Alt</kbd> + <kbd>A</kbd>，可在「设置 › 通用 › 后台与快捷键」里修改。</li>
                <li>框选后有四角和四边共 8 个控制点；支持画笔、箭头、矩形、高亮、马赛克和文字标注。</li>
                <li>完成后可以保存到文件、复制到剪贴板，或直接插入当前文档（会加密进附件库）。</li>
                <li>默认去向、截图时是否隐藏主窗口，都在「设置 › 通用」里配置。</li>
              </ul>
            </section>

            <section v-else-if="active === 'voice'">
              <h4>语音朗读</h4>
              <ul>
                <li>先在「设置 › 语音」打开总开关，编辑区上方会出现朗读按钮。</li>
                <li>按段落朗读：正在读的段落会淡色高亮，点正文任意一段可以从那里接着读。</li>
                <li>默认提前合成后面 3 段，可改成 1–8 段；音色和语速也在语音设置里。</li>
                <li>合成要联网，同一段会复用本机缓存；缓存上限和清理入口也在语音设置里。</li>
                <li>一旦改动正文，朗读会立刻停下，避免段落位置错位。</li>
              </ul>
            </section>

            <section v-else-if="active === 'keys'">
              <h4>常用快捷键</h4>
              <div class="help-keys">
                <div><kbd>Ctrl</kbd><kbd>N</kbd><span>新建文档</span></div>
                <div><kbd>Ctrl</kbd><kbd>S</kbd><span>立即保存</span></div>
                <div><kbd>Ctrl</kbd><kbd>K</kbd><span>搜索文档</span></div>
                <div><kbd>Ctrl</kbd><kbd>F</kbd><span>文内查找</span></div>
                <div><kbd>Ctrl</kbd><kbd>H</kbd><span>查找替换</span></div>
            <div><kbd>Ctrl</kbd><kbd>1…6</kbd><span>设为标题级别</span></div>
                <div><kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>O</kbd><span>导入 Markdown</span></div>
                <div><kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>A</kbd><span>打开附件库</span></div>
                <div><kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>C</kbd><span>复制全文</span></div>
                <div><kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>H</kbd><span>打开帮助</span></div>
                <div><kbd>F1</kbd><span>打开帮助</span></div>
                <div><kbd>Ctrl</kbd><kbd>,</kbd><span>打开设置</span></div>
                <div><kbd>Ctrl</kbd><kbd>L</kbd><span>锁定文档库</span></div>
                <div><kbd>Alt</kbd><kbd>A</kbd><span>截图（可改）</span></div>
              </div>
            </section>

            <section v-else-if="active === 'data'">
              <h4>数据在哪</h4>
              <ul>
                <li>所有内容都在你选择的数据文件夹里：<code>documents/</code> 正文、<code>attachments/</code> 附件、<code>.desktopdocs/</code> 数据库与设置。</li>
                <li>换电脑时复制<b>整个数据文件夹</b>；只复制 <code>library.db</code> 会丢正文和附件。</li>
                <li>窗口状态、字体缓存、附件预览临时件放在 <code>%LOCALAPPDATA%\DesktopDocs</code>，不属于数据，也不进 Git 备份。</li>
                <li>升级或切换数据文件夹前，先备份整个文件夹。</li>
              </ul>
              <div class="help-tip"><Icon name="database" size="sm" />内置的「使用文档」只在新建库时自动生成；如果它丢了，下面的按钮会补一份，不会影响其他文档。</div>
            </section>
          </div>
        </div>

        <footer class="help-ft">
          <span>按 <kbd>F1</kbd> 或 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>H</kbd> 随时打开；帮助按钮可在「设置 › 通用」隐藏。</span>
          <div class="help-acts">
            <button class="btn" :disabled="manualBusy" @click="openManual">
              <Icon name="file" size="sm" />{{ manualBusy ? "打开中…" : "打开使用文档" }}
            </button>
            <button class="btn primary" @click="emit('close')">知道了</button>
          </div>
        </footer>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.help-card.dd-modal-card {
  display: flex;
  flex-direction: column;
  /* 要压过全局 .dd-modal .dd-modal-card 的 348px 固定宽度 */
  width: min(980px, calc(100vw - 48px));
  height: min(720px, calc(100vh - 48px));
  padding: 0;
  overflow: hidden;
}

.help-hd {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 16px 18px 14px;
  border-bottom: 1px solid var(--line);
}

.help-title {
  display: flex;
  align-items: center;
  gap: 12px;
}

.help-logo {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  color: var(--brand);
  background: var(--brand-soft);
  border-radius: 12px;
}

.help-logo :deep(.ic) {
  width: 22px;
  height: 22px;
}

.help-title h3 {
  margin: 0;
  font-size: 16px;
}

.help-title p {
  margin: 2px 0 0;
  font-size: 12px;
  color: var(--text-3);
}

.help-x {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  color: var(--text-2);
  background: transparent;
  border: 0;
  border-radius: 8px;
  cursor: pointer;
}

.help-x:hover {
  color: var(--text);
  background: var(--panel);
}

.help-body {
  display: flex;
  flex: 1;
  min-height: 0;
}

.help-nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 168px;
  padding: 12px 10px;
  overflow-y: auto;
  border-right: 1px solid var(--line);
}

.help-nav-item {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 8px 10px;
  font-size: 12.5px;
  color: var(--text-2);
  text-align: left;
  background: transparent;
  border: 0;
  border-radius: 8px;
  cursor: pointer;
}

.help-nav-item:hover {
  color: var(--text);
  background: var(--panel);
}

.help-nav-item.on {
  color: var(--brand);
  background: var(--brand-soft);
}

.help-main {
  flex: 1;
  min-width: 0;
  padding: 18px 22px 22px;
  overflow-y: auto;
}

.help-main h4 {
  margin: 0 0 12px;
  font-size: 14px;
}

.help-main ul {
  margin: 0;
  padding-left: 18px;
}

.help-main li {
  margin: 0 0 9px;
  font-size: 12.5px;
  line-height: 1.75;
  color: var(--text-2);
}

.help-main li b {
  color: var(--text);
}

.help-main code {
  padding: 1px 5px;
  font-family: var(--mono);
  font-size: 11.5px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 5px;
}

.help-tip,
.help-warn {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 14px;
  padding: 10px 12px;
  font-size: 12px;
  line-height: 1.7;
  color: var(--text-2);
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 9px;
}

.help-warn {
  color: var(--warn);
  background: color-mix(in srgb, var(--warn) 8%, transparent);
  border-color: color-mix(in srgb, var(--warn) 28%, transparent);
}

.help-keys {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 18px;
}

.help-keys > div {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 7px 9px;
  font-size: 12px;
  border-bottom: 1px dashed var(--line);
}

.help-keys span {
  margin-left: auto;
  color: var(--text-2);
}

kbd {
  display: inline-block;
  min-width: 20px;
  padding: 2px 5px;
  font: 600 10.5px/1.4 var(--mono);
  color: var(--text-2);
  text-align: center;
  background: var(--panel);
  border: 1px solid var(--line-2);
  border-bottom-width: 2px;
  border-radius: 5px;
}

.help-ft {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 12px 18px;
  border-top: 1px solid var(--line);
}

.help-ft > span {
  font-size: 11.5px;
  color: var(--text-3);
}

.help-acts {
  display: flex;
  flex-shrink: 0;
  gap: 8px;
}

@media (max-width: 760px) {
  .help-nav {
    display: none;
  }

  .help-keys {
    grid-template-columns: 1fr;
  }

  .help-ft {
    flex-direction: column;
    align-items: flex-start;
  }
}
</style>
