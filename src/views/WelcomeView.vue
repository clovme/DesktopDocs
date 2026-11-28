<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import Icon from "../components/Icon.vue";
import {
  app,
  chooseOnboardVault,
  completeOnboarding,
  refreshKeyState,
  setAccessPassword,
  setDbPassword,
  unlockWithDbPassword,
  verifyAccess,
} from "../lib/store";
import * as api from "../lib/api";
import type { DataDirs, GitRepoState } from "../lib/types";

/* 1 位置 → 2 Git → 3 密码 → 4 外观 */

const step = ref(1);
const dirs = ref<DataDirs | null>(null);
const gitInfo = ref({ installed: false, version: "", exe: "" });
const loc = ref<"documents" | "program">(app.settings.dataLocation || "documents");
const vault = ref(app.settings.vaultPath || "");
const useGit = ref(true);
const remote = ref(app.settings.gitRemote || "");
const repo = ref<GitRepoState | null>(null);
const cloned = ref(false);

const pwd = ref("");
const pwd2 = ref("");
const show = ref(false);
const show2 = ref(false);
const theme = ref<"light" | "dark">(app.settings.theme);
const busy = ref(false);
const err = ref("");

const dbPwd = ref("");
const showDb = ref(false);
const dbOk = ref(false);
const q = ref("");
const a = ref("");
const wantRecovery = ref(false);

/** 这个文件夹里的库是密文，且还没打开 → 先要数据库密码 */
const needDb = computed(() => app.dbState === "encrypted" && !dbOk && !app.dbReady);
const vaultName = computed(() => vault.value.split(/[\\/]/).filter(Boolean).pop() || "还没有选择");
const strength = computed(() => {
  const p = pwd.value;
  let s = 0;
  if (p.length >= 8) s++;
  if (p.length >= 12) s++;
  if (/[^a-zA-Z0-9]/.test(p) || /\d/.test(p)) s++;
  return s;
});
const strengthLabel = computed(() => ["太短", "一般 · 建议 8 位以上", "较强 · 可再加符号", "强"][strength.value]);
/** 这个文件夹已经是仓库了（重新引导时会看到） */
const hasRepo = computed(() => !!repo.value?.isRepo);

onMounted(async () => {
  dirs.value = await api.dataDirs().catch(() => null);
  gitInfo.value = await api.gitProbe().catch(() => ({ installed: false, version: "", exe: "" }));
  if (app.settings.vaultPath) {
    vault.value = app.settings.vaultPath;
    if (dirs.value) {
      if (app.settings.vaultPath === dirs.value.program) loc.value = "program";
      else if (app.settings.vaultPath === dirs.value.documents) loc.value = "documents";
    }
  }
});

function msgOf(e: unknown) {
  return String(e instanceof Error ? e.message : e);
}

/** 选位置：建好根目录（只建根，里面若走克隆必须是空的） */
async function pickLoc(l: "documents" | "program") {
  if (busy.value) return;
  if (l === "program" && dirs.value && !dirs.value.programOk) {
    err.value = dirs.value.programNote;
    return;
  }
  err.value = "";
  loc.value = l;
  busy.value = true;
  try {
    const p = await api.prepareDataDir(l);
    if (p !== vault.value) {
      vault.value = p;
      repo.value = null;
      cloned.value = false;
    }
  } catch (e) {
    err.value = "这个位置用不了：" + msgOf(e);
  }
  busy.value = false;
}

async function recheckGit() {
  err.value = "";
  busy.value = true;
  try {
    gitInfo.value = await api.gitProbe();
    if (!gitInfo.value.installed) err.value = "还是没找到 git，确认装完并重开一次程序";
  } catch (e) {
    err.value = msgOf(e);
  }
  busy.value = false;
}

/** 第 1 步 → 第 2 步，顺手看看这个文件夹是不是已经是仓库 */
async function toGitStep() {
  if (!vault.value) {
    err.value = "先选一个数据位置";
    return;
  }
  if (busy.value) return;
  err.value = "";
  step.value = 2;
  repo.value = await api.gitRepoState(vault.value).catch(() => null);
  if (repo.value?.remote) remote.value = repo.value.remote;
  if (repo.value?.isRepo) useGit.value = true;
}

/** 纯本地：不接 git，直接去密码那一步 */
async function finishLocal() {
  if (busy.value) return;
  busy.value = true;
  err.value = "";
  try {
    app.settings.dataLocation = loc.value;
    app.settings.gitEnabled = false;
    app.settings.gitRemote = "";
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 3;
  } catch (e) {
    err.value = "使用这个文件夹失败：" + msgOf(e);
  }
  busy.value = false;
}

/** 已经是仓库：继续用它 */
async function finishRepo() {
  if (busy.value) return;
  busy.value = true;
  err.value = "";
  try {
    app.settings.dataLocation = loc.value;
    app.settings.gitEnabled = true;
    app.settings.gitRemote = remote.value.trim() || repo.value?.remote || "";
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 3;
  } catch (e) {
    err.value = "使用这个仓库失败：" + msgOf(e);
  }
  busy.value = false;
}

/** 克隆：目标文件夹必须是空的（我们只建了根目录） */
async function startClone() {
  if (busy.value) return;
  if (!remote.value.trim()) {
    err.value = "先填仓库地址";
    return;
  }
  busy.value = true;
  err.value = "";
  try {
    await api.gitClone(remote.value.trim(), vault.value);
    cloned.value = true;
    app.settings.dataLocation = loc.value;
    app.settings.gitEnabled = true;
    app.settings.gitRemote = remote.value.trim();
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 3;
  } catch (e) {
    err.value = "克隆失败：" + msgOf(e);
  }
  busy.value = false;
}

async function openDb() {
  err.value = "";
  if (!dbPwd.value) {
    err.value = "这个库是加密的，先输数据库密码";
    return;
  }
  busy.value = true;
  try {
    await unlockWithDbPassword(dbPwd.value);
  } catch (e) {
    busy.value = false;
    err.value = "数据库密码不对，打不开这个库";
    return;
  }
  dbOk.value = true;
  dbPwd.value = "";
  busy.value = false;
}

async function next() {
  err.value = "";

  if (step.value === 3) {
    if (needDb.value) return; // 用「打开这个文档库」那个按钮

    // 这个库已经有访问密码：验一次就过
    if (app.hasKey) {
      if (!pwd.value) {
        err.value = "这个库已有访问密码，输一次确认";
        return;
      }
      busy.value = true;
      const ok = await verifyAccess(pwd.value);
      busy.value = false;
      if (!ok) {
        err.value = "访问密码不对";
        return;
      }
      step.value = 4;
      return;
    }

    if (!pwd.value) {
      step.value = 4;
      return;
    }
    if (pwd.value.length < 8) {
      err.value = "访问密码至少 8 位";
      return;
    }
    if (pwd.value !== pwd2.value) {
      err.value = "两次输入不一致";
      return;
    }
    if (dbPwd.value && dbPwd.value.length < 8) {
      err.value = "数据库密码至少 8 位";
      return;
    }
    if (wantRecovery.value && (!q.value.trim() || a.value.trim().length < 2)) {
      err.value = "密保问题要写全，答案至少 2 个字";
      return;
    }
    busy.value = true;
    try {
      await setAccessPassword(pwd.value, {
        question: wantRecovery.value ? q.value : undefined,
        answer: wantRecovery.value ? a.value : undefined,
      });
      // 普通构建没设访问密码也能进；正式版顺手把库加密
      if (app.secure && dbPwd.value) await setDbPassword(dbPwd.value);
      step.value = 4;
    } catch (e) {
      err.value = "设置失败：" + msgOf(e);
    }
    busy.value = false;
    return;
  }

  await finish();
}

function skipKey() {
  pwd.value = "";
  pwd2.value = "";
  step.value = 4;
}

async function finish() {
  busy.value = true;
  try {
    await completeOnboarding(theme.value);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <div class="welcome">
    <div class="onb">
      <div class="onb-head">
        <div class="welcome-logo">
          <svg viewBox="0 0 32 32" aria-hidden="true">
            <path d="M9.5 21.5V11L16 16.6 22.5 11v10.5" fill="none" stroke="#fff" stroke-width="2.6" stroke-linecap="round" />
            <path d="M9.5 25h13" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.8" stroke-linecap="round" />
          </svg>
        </div>
        <div class="tt">
          <h1 v-if="step === 1">先给文档安个家</h1>
          <h1 v-else-if="step === 2">要不要让这份数据跟着 Git 走</h1>
          <h1 v-else-if="step === 3">{{ needDb ? "这个库是加密的" : "给这个库加把门锁" }}</h1>
          <h1 v-else>最后挑个顺眼的样子</h1>
          <p class="p">
            <span v-if="step === 1">只有两个位置可选：跟着 Windows 账户走，或者跟着程序走。</span>
            <span v-else-if="step === 2">
              数据文件夹可以是一个 Git 仓库：换电脑时克隆下来就是同一份。私有库用 git 自己的登录窗口，应用不碰你的账号密码。
            </span>
            <span v-else-if="step === 3">
              加密与否只看这个库自己的文件头；访问密码和密保都存在库里面，删掉别的文件也不影响判断。
            </span>
            <span v-else>随时可以在设置里改回来。</span>
          </p>
        </div>
      </div>

      <div class="steps">
        <div class="st" :class="{ on: step === 1, done: step > 1 }"><i>1</i>位置</div>
        <div class="bar" :class="{ done: step > 1 }"></div>
        <div class="st" :class="{ on: step === 2, done: step > 2 }"><i>2</i>Git</div>
        <div class="bar" :class="{ done: step > 2 }"></div>
        <div class="st" :class="{ on: step === 3, done: step > 3 }"><i>3</i>{{ needDb ? "库密码" : "门锁" }}</div>
        <div class="bar" :class="{ done: step > 3 }"></div>
        <div class="st" :class="{ on: step === 4 }"><i>4</i>外观</div>
      </div>

      <!-- 1 位置：只有两个 -->
      <div v-if="step === 1" class="onb-body">
        <div class="loc-grid">
          <button class="loc" :class="{ on: loc === 'documents' }" :disabled="busy" @click="pickLoc('documents')">
            <div class="ic"><Icon name="folder" /></div>
            <b>用户文档下</b>
            <em>DesktopDocs</em>
            <span class="pth">{{ dirs?.documents || "文档 / DesktopDocs" }}</span>
            <span class="ds">跟着 Windows 账户走，重装系统前拷走这个文件夹就行。</span>
          </button>
          <button
            class="loc"
            :class="{ on: loc === 'program', off: dirs && !dirs.programOk }"
            :disabled="busy || (dirs ? !dirs.programOk : false)"
            @click="pickLoc('program')"
          >
            <div class="ic"><Icon name="disk" /></div>
            <b>程序目录下</b>
            <em>data</em>
            <span class="pth">{{ dirs?.program || "程序目录 / data" }}</span>
            <span class="ds">{{ dirs?.programOk ? "便携用法：整个程序文件夹拷到 U 盘，数据跟着走。" : dirs?.programNote || "这个位置不可写" }}</span>
          </button>
        </div>
        <div class="onb-tip">
          <Icon name="info" size="sm" />
          不再支持随便挑路径。数据文件夹里是元数据库、正文密文和附件，全部跟着这个文件夹走。
        </div>
      </div>

      <!-- 2 Git -->
      <div v-else-if="step === 2" class="onb-body">
        <div class="pathbox">
          <Icon name="folder" />
          <div class="ptxt">
            <b>{{ vaultName }}</b>
            <span>{{ vault }}</span>
          </div>
        </div>

        <!-- 已经是仓库 -->
        <template v-if="hasRepo">
          <div class="keydone" style="margin-top: 12px">
            <Icon name="checkRound" />
            <div>
              <b>这个文件夹已经是一个 Git 仓库</b>
              <span>{{ repo?.remote || "还没配远端地址" }} · 分支 {{ repo?.branch || "main" }} · {{ repo?.dirty || 0 }} 处未提交</span>
            </div>
          </div>
          <div class="onb-tip">
            <Icon name="info" size="sm" />
            继续用这个仓库就行。要换地址，装好之后在「设置 › 同步」里改，那里还能配自动提交与推送。
          </div>
        </template>

        <!-- 还没装 git -->
        <template v-else-if="!gitInfo.installed">
          <div class="onb-tip warn">
            <Icon name="info" size="sm" />
            这台机器上没找到 <b>git</b>。没有 git 也能用：数据纯本地放着，之后装了 git 再在设置里接上。
          </div>
          <div class="onb-actions">
            <button class="w-btn" :disabled="busy" @click="recheckGit">
              <Icon name="refresh" />重新检测
            </button>
            <button class="w-btn" @click="api.openExternal('https://git-scm.com/download/win')">
              <Icon name="link" />去下载 Git
            </button>
          </div>
        </template>

        <!-- 装了 git：选同步 / 纯本地 -->
        <template v-else>
          <div class="git-row">
            <div class="git-sel" :class="{ on: useGit }" @click="useGit = true">
              <Icon name="refresh" />
              <div>
                <b>用 Git 同步</b>
                <span>克隆仓库到这个文件夹；之后在设置里配自动提交、自动推送。</span>
              </div>
            </div>
            <div class="git-sel" :class="{ on: !useGit }" @click="useGit = false">
              <Icon name="disk" />
              <div>
                <b>纯本地</b>
                <span>不要 git，数据只在这台机器上；以后想接也能在设置里接。</span>
              </div>
            </div>
          </div>

          <template v-if="useGit">
            <div class="lfield" style="margin-top: 14px">
              <input
                v-model="remote"
                type="text"
                placeholder="仓库地址，例如 https://github.com/clovme/DesktopDocsData.git"
                @keyup.enter="startClone"
              />
            </div>
            <div class="onb-tip">
              <Icon name="link" size="sm" />
              私有库点「开始克隆」会弹出 git 自己的登录窗口：HTTPS 填账号 + 访问令牌（PAT），SSH 走本机已配好的 key。
            </div>
          </template>
          <div class="onb-tip">
            <Icon name="info" size="sm" />
            检测到 {{ gitInfo.version }}<template v-if="gitInfo.exe">（{{ gitInfo.exe }}）</template>
          </div>
        </template>
      </div>

      <!-- 3 密码 -->
      <div v-else-if="step === 3" class="onb-body">
        <template v-if="needDb">
          <div class="onb-tip">
            <Icon name="database" size="sm" />
            这个文件夹里的库文件头是密文（多半是从别的机器克隆下来的）。先输数据库密码把库打开，之后才轮到访问密码。
          </div>
          <div class="lfield">
            <input
              v-model="dbPwd"
              :type="showDb ? 'text' : 'password'"
              placeholder="数据库密码"
              autofocus
              @keyup.enter="openDb"
            />
            <button class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
          </div>
          <button class="w-btn primary" :disabled="busy" @click="openDb">
            <Icon name="database" />{{ busy ? "打开中…" : "打开这个文档库" }}
          </button>
        </template>

        <template v-else>
          <div v-if="app.hasDbKey" class="keydone">
            <Icon name="checkRound" />
            <div>
              <b>数据库已打开</b>
              <span>接下来是门锁那一段；访问密码与密保都存在库内。</span>
            </div>
          </div>

          <div v-if="app.hasKey" class="keydone">
            <Icon name="shield" />
            <div>
              <b>这个库已经有访问密码</b>
              <span>输一次确认即可进入，之后可以在设置里改或清除。</span>
            </div>
          </div>

          <div class="lfield">
            <input
              v-model="pwd"
              :type="show ? 'text' : 'password'"
              :placeholder="app.hasKey ? '已有访问密码，输一次确认' : '访问密码（至少 8 位）'"
              @keyup.enter="next"
            />
            <button class="eye" @click="show = !show"><Icon :name="show ? 'eyeOff' : 'eye'" size="sm" /></button>
          </div>
          <template v-if="!app.hasKey">
            <div class="lfield">
              <input v-model="pwd2" :type="show2 ? 'text' : 'password'" placeholder="再输入一次确认" @keyup.enter="next" />
              <button class="eye" @click="show2 = !show2"><Icon :name="show2 ? 'eyeOff' : 'eye'" size="sm" /></button>
            </div>
            <div class="strength"><i v-for="n in 4" :key="n" :class="{ on: n <= strength }"></i></div>
            <div class="strength-lbl">强度：{{ strengthLabel }}</div>

            <div v-if="app.secure && !app.hasDbKey" class="lfield gap">
              <input v-model="dbPwd" :type="showDb ? 'text' : 'password'" placeholder="顺便给库设数据库密码（可选，推荐）" @keyup.enter="next" />
              <button class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
            </div>

            <button class="w-btn ghost" @click="wantRecovery = !wantRecovery">
              <Icon name="key" />{{ wantRecovery ? "不设密保了" : "顺便设个密保问题（可选）" }}
            </button>
            <template v-if="wantRecovery">
              <div class="lfield">
                <input v-model="q" type="text" placeholder="问题，例如：我的第一台电脑叫什么" />
              </div>
              <div class="lfield">
                <input v-model="a" type="text" placeholder="答案（至少 2 个字）" />
              </div>
            </template>
          </template>

          <div class="onb-tip">
            <Icon name="key" size="sm" />
            {{
              app.hasKey
                ? "访问密码和密保都存在这个文档库里，跟着库一起走，删掉别的文件也不影响。"
                : app.secure
                  ? "访问密码可找回、可清除；真正锁住数据的是数据库密码。"
                  : "这个版本不带数据库加密，访问密码只是应用层门锁，之后可以补上。"
            }}
          </div>
        </template>
      </div>

      <!-- 4 外观 -->
      <div v-else class="onb-body">
        <div class="theme-grid">
          <button class="tcard" :class="{ on: theme === 'light' }" @click="theme = 'light'">
            <div class="preview light"><span></span><span></span></div>
            <div class="tt"><Icon name="sun" size="sm" />浅色</div>
          </button>
          <button class="tcard" :class="{ on: theme === 'dark' }" @click="theme = 'dark'">
            <div class="preview dark"><span></span><span></span></div>
            <div class="tt"><Icon name="moon" size="sm" />深色</div>
          </button>
        </div>

        <div class="summary">
          <div class="line"><span>数据文件夹</span><b>{{ vaultName }}</b></div>
          <div class="line"><span>同步</span><b>{{ app.settings.gitEnabled ? (app.settings.gitRemote || "Git 仓库") : "纯本地" }}</b></div>
          <div class="line"><span>访问密码</span><b>{{ app.hasKey ? "已设置" : "未设置" }}</b></div>
          <div class="line"><span>数据库</span><b>{{ app.hasDbKey ? "已加密" : "明文" }}</b></div>
        </div>
      </div>

      <div class="lerr"><span v-if="err">{{ err }}</span></div>

      <div class="onb-nav">
        <button v-if="step > 1" class="btn" :disabled="busy" @click="step--">
          <Icon name="chev" size="sm" class="back" />上一步
        </button>
        <span class="sp"></span>
        <button v-if="step === 3 && !app.hasKey && !app.secure" class="btn ghost" :disabled="busy" @click="skipKey">
          暂不设置
        </button>

        <!-- 第 1 步 -->
        <button v-if="step === 1" class="w-btn primary" :disabled="busy || !vault" @click="toGitStep">
          {{ busy ? "准备中…" : "下一步" }}<Icon name="arrowRight" size="sm" />
        </button>

        <!-- 第 2 步 -->
        <template v-else-if="step === 2">
          <button v-if="!gitInfo.installed" class="w-btn primary" :disabled="busy" @click="finishLocal">
            <Icon name="check" />就放本地，不用 Git
          </button>
          <button v-else-if="hasRepo" class="w-btn primary" :disabled="busy" @click="finishRepo">
            <Icon name="check" />继续用这个仓库
          </button>
          <button v-else-if="!useGit" class="w-btn primary" :disabled="busy" @click="finishLocal">
            <Icon name="check" />就用这个文件夹
          </button>
          <button v-else class="w-btn primary" :disabled="busy || !remote.trim()" @click="startClone">
            <Icon name="refresh" />{{ busy ? "克隆中…" : "开始克隆" }}
          </button>
        </template>

        <!-- 第 3 / 4 步 -->
        <button v-else class="w-btn primary" :disabled="busy || (step === 3 && needDb)" @click="next">
          {{ busy ? "处理中…" : step === 4 ? "完成，开始使用" : step === 3 && needDb ? "请先打开文档库" : "下一步" }}
          <Icon v-if="step < 4" name="arrowRight" size="sm" />
          <Icon v-else name="check" size="sm" />
        </button>
      </div>

      <div class="onb-foot">配置只走这一次，之后都能在「设置」里改</div>
    </div>
  </div>
</template>
