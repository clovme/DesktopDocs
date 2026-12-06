<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import Icon from "../components/Icon.vue";
import RecoveryKeyDialog from "../components/RecoveryKeyDialog.vue";
import {
  adoptVaultSettings,
  app,
  askConfirm,
  chooseOnboardVault,
  completeOnboarding,
  enableRecoveryKey,
  refreshKeyState,
  refreshSecurity,
  setAccessPassword,
  setDbPassword,
  unlockWithDbPassword,
  verifyAccess,
} from "../lib/store";
import * as api from "../lib/api";
import type { DataDirs, GitRepoState } from "../lib/types";

/* 1 Git → 2 数据库密码（核对 / 加密）→ 3 访问密码 → 4 外观 */

const step = ref(1);
const dirs = ref<DataDirs | null>(null);
const gitInfo = ref({ installed: false, version: "", exe: "" });
const loc = ref<"documents">("documents");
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
const dbPwd2 = ref("");
const showDb = ref(false);

/* 恢复密钥弹窗：只展示一次 */
const recSecret = ref("");
const recDialog = ref(false);
let recResolve: (() => void) | null = null;
function closeRecDialog() {
  recDialog.value = false;
  recSecret.value = "";
  recResolve?.();
  recResolve = null;
}
const showDb2 = ref(false);
const dbOk = ref(false);
/** 刚才在这一步亲手输过访问密码：进工作区就不用再锁一次 */
const accessOk = ref(false);
const q = ref("");
const a = ref("");
const wantRecovery = ref(false);

/** 第 2 步的形态由「这个文件夹里的库到底是什么」决定，探完就钉死，避免跟全局状态互相打架 */
type DbMode = "loading" | "verify" | "create" | "unsupported" | "bad";
const dbMode = ref<DbMode>("loading");
/** 这个文件夹里现在是什么：none = 还没有库，plain = 已经有明文的数据 */
const dbKind = ref<"none" | "plain">("none");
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
const dbStrength = computed(() => {
  const p = dbPwd.value;
  let s = 0;
  if (p.length >= 8) s++;
  if (p.length >= 12) s++;
  if (/[^a-zA-Z0-9]/.test(p) || /\d/.test(p)) s++;
  return s;
});
const dbStrengthLabel = computed(() => ["还没设", "一般 · 建议 12 位以上", "较强 · 够用了", "强"][dbStrength.value]);
/** 这个文件夹已经是仓库了（重新引导时会看到） */
const hasRepo = computed(() => !!repo.value?.isRepo);

onMounted(async () => {
  dirs.value = await api.dataDirs().catch(() => null);
  gitInfo.value = await api.gitProbe().catch(() => ({ installed: false, version: "", exe: "" }));
  // 位置不让用户挑：固定在用户文档下的 DesktopDocs
  vault.value = app.settings.vaultPath || (await api.prepareDataDir().catch(() => ""));
  repo.value = await api.gitRepoState(vault.value).catch(() => null);
  if (repo.value?.remote) remote.value = repo.value.remote;
  if (repo.value?.isRepo) useGit.value = true;
  // 旧明文库被 enterVault 拦回引导：直接落到数据库密码这一步，只做「就地把库加密」
  if (app.settings.vaultPath && app.dbState === "plain") {
    step.value = 2;
    await probeDbStep();
  }
});

/**
 * 探这个文件夹里的库头，定第 2 步长什么样：
 * 密文 → 只给「输密码打开」；
 * 没有库 / 明文库 → 必须设数据库密码，不允许保持明文；
 * 非加密构建 → 明确拦住；文件头读不出 → 提示恢复备份，不能继续。
 */
async function probeDbStep() {
  dbMode.value = "loading";
  const probe = await refreshKeyState().catch(() => null);
  const st = probe?.dbState ?? (app.dbState === "encrypted" ? "encrypted" : "none");
  dbKind.value = st === "plain" ? "plain" : "none";
  if (st === "encrypted") dbMode.value = "verify";
  else if (st === "corrupt") dbMode.value = "bad";
  else if (!app.secure) dbMode.value = "unsupported";
  else dbMode.value = "create";
  // 每次走到这一步都当没验过：钥匙必须当场再输一遍
  dbOk.value = false;
}

// 每次走到第 2 步都重新探一次库文件头：不要拿启动时（甚至是上一个文件夹）的判断凑数，
// 否则界面会显示「数据库已打开」，其实这个库根本没被打开、钥匙也不在本机
watch(step, async (v) => {
  if (v !== 2) return;
  await probeDbStep();
});

function msgOf(e: unknown) {
  return String(e instanceof Error ? e.message : e);
}

/** 换了文件夹 / 仓库就不算验证过：数据库密码要重新确认一次 */
function resetDbProof() {
  dbOk.value = false;
  dbPwd.value = "";
  dbPwd2.value = "";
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

/** 纯本地：不接 git，直接去密码那一步 */
async function finishLocal() {
  if (busy.value) return;
  busy.value = true;
  err.value = "";
  try {
    app.settings.dataLocation = loc.value;
    app.settings.gitEnabled = false;
    app.settings.gitRemote = "";
    resetDbProof();
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 2;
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
    resetDbProof();
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 2;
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
    // 快照里的设置（排序、外观、朗读、备份策略）先读回来，再往下走，
    // 否则下一步保存设置时会把它覆盖成默认
    await adoptVaultSettings(vault.value);
    app.settings.dataLocation = loc.value;
    app.settings.gitEnabled = true;
    app.settings.gitRemote = remote.value.trim();
    resetDbProof();
    await chooseOnboardVault(vault.value);
    await refreshKeyState();
    step.value = 2;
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

  /* 第 2 步：数据库密码。密文库只验证；新库 / 明文旧库必须先加密，不能跳过 */
  if (step.value === 2) {
    if (dbMode.value === "verify") {
      if (!dbOk.value) {
        err.value = "先输数据库密码把库打开";
        return;
      }
      step.value = 3;
      return;
    }
    if (dbMode.value === "bad") {
      err.value = "这个库的文件头读不出来，不能继续。先去设置里查备份或恢复库文件。";
      return;
    }
    if (dbMode.value === "unsupported") {
      err.value = "当前构建不带 SQLCipher，无法建立加密库；请使用正式安装版。";
      return;
    }
    if (dbMode.value !== "create") {
      err.value = "还在检查库文件，请稍候";
      return;
    }
    if (dbPwd.value.length < 8) {
      err.value = "数据库密码至少 8 位。正式版要求数据库必须加密，不能跳过";
      return;
    }
    if (dbPwd.value !== dbPwd2.value) {
      err.value = "两次输入的数据库密码不一致";
      return;
    }
    busy.value = true;
    try {
      const password = dbPwd.value;
      await setDbPassword(password);
      // 旧明文库可能本来就带访问密码：加密后重新读一遍门锁，下一步才不会误当新库
      await refreshSecurity();
      // 刚设完密码，本就是对钥匙的确认，下一步直接过
      dbOk.value = true;
      dbPwd.value = "";
      dbPwd2.value = "";

      // 主动开启：设密成功后问一次，不强迫
      const want = await askConfirm({
        title: "生成恢复密钥？",
        message:
          "忘记数据库密码时，可以用它重置。恢复密钥只显示一次，请抄写或存进密码管理器；不要放进文档库、备份目录或本应用的笔记里。",
        ok: "生成",
      });
      if (want) {
        try {
          const secret = await enableRecoveryKey(password);
          recSecret.value = secret.key;
          recDialog.value = true;
          await new Promise<void>((resolve) => {
            recResolve = resolve;
          });
        } catch (e) {
          err.value = "恢复密钥生成失败：" + msgOf(e);
        }
      }
    } catch (e) {
      const m = msgOf(e);
      // 状态和实际文件对不上（比如这个文件夹的库其实是密文）：切到验证形态
      if (m.includes("已经是加密")) {
        await probeDbStep();
        err.value = "这个库其实是加密的，先输数据库密码把它打开";
        busy.value = false;
        return;
      }
      err.value = "设数据库密码失败：" + m;
      busy.value = false;
      return;
    }
    busy.value = false;
    step.value = 3;
    return;
  }

  /* 第 3 步：访问密码（可留空，密保只跟访问密码有关） */
  if (step.value === 3) {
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
      accessOk.value = true;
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
      // 普通构建没设访问密码也能进；这里只负责应用层门锁
      accessOk.value = true;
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

/** 回到上一步：退回数据库密码那一步时，之前那次核对作废，必须重新输一遍 */
function back() {
  if (step.value === 3) {
    resetDbProof();
    accessOk.value = false;
  } else if (step.value === 2) {
    resetDbProof();
  }
  step.value = Math.max(1, step.value - 1);
}

async function finish() {
  busy.value = true;
  try {
    await completeOnboarding(theme.value, accessOk.value);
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
          <h1 v-if="step === 1">要不要让这份数据跟着 Git 走</h1>
          <h1 v-else-if="step === 2">
            {{
              dbMode === "verify"
                ? "这个库是加密的，先核对密码"
                : dbMode === "unsupported"
                  ? "这版不能给库加密"
                  : dbMode === "bad"
                    ? "库文件头读不出来"
                    : dbKind === "plain"
                      ? "这个库现在是明文，必须加密"
                      : "给新库设数据库密码"
            }}
          </h1>
          <h1 v-else-if="step === 3">{{ app.hasKey ? "确认这个库的访问密码" : "再给库设个访问密码" }}</h1>
          <h1 v-else>最后挑个顺眼的样子</h1>
          <p class="p">
            <span v-if="step === 1">
              数据文件夹可以是一个 Git 仓库：换电脑时克隆下来就是同一份。私有库用 git 自己的登录窗口，应用不碰你的账号密码。
            </span>
            <span v-else-if="step === 2">
              {{
                dbMode === "verify"
                  ? "这个文件夹里的库已经是密文：只需要把密码输对，把它打开；加密方式这里不改。"
                  : dbMode === "unsupported"
                    ? "当前构建不带 SQLCipher，无法建立加密库。正式版不允许明文库，请换用正式安装版。"
                    : dbMode === "bad"
                      ? "库文件头读不出，先别动它，去设置里查备份或恢复库文件；恢复前不能继续。"
                      : "正式版要求数据库必须加密：下面给它设一个数据库密码，没有跳过选项。访问密码在下一步，可留空。"
              }}
            </span>
            <span v-else-if="step === 3">
              访问密码和密保都存在库里面，跟着库一起走；忘了可以用密保找回，也能在设置里清掉。
            </span>
            <span v-else>随时可以在设置里改回来。</span>
          </p>
        </div>
      </div>

      <div class="steps">
        <div class="st" :class="{ on: step === 1, done: step > 1 }"><i>1</i>Git</div>
        <div class="bar" :class="{ done: step > 1 }"></div>
        <div class="st" :class="{ on: step === 2, done: step > 2 }"><i>2</i>数据库密码</div>
        <div class="bar" :class="{ done: step > 2 }"></div>
        <div class="st" :class="{ on: step === 3, done: step > 3 }"><i>3</i>访问密码</div>
        <div class="bar" :class="{ done: step > 3 }"></div>
        <div class="st" :class="{ on: step === 4 }"><i>4</i>外观</div>
      </div>

      <!-- 1 Git -->
      <div v-if="step === 1" class="onb-body">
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
              <span>{{ repo?.remote || "还没配远端地址" }} · {{ repo?.snapshots || 0 }} 个快照 · {{ repo?.dirty || 0 }} 处未备份</span>
            </div>
          </div>
          <div class="onb-tip">
            <Icon name="info" size="sm" />
            继续用这个仓库就行。要换地址，装好之后在「设置 › 备份」里改，那里还能配自动打快照与推送。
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

        <!-- 装了 git：选备份 / 纯本地 -->
        <template v-else>
          <div class="git-row">
            <div class="git-sel" :class="{ on: useGit }" @click="useGit = true">
              <Icon name="refresh" />
              <div>
                <b>用 Git 备份</b>
                <span>克隆仓库到这个文件夹；之后每次备份只推一个快照标签，不会有版本冲突。</span>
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
                placeholder="仓库地址，例如 https://github.com/clovme/docs.git"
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

      <!-- 2 数据库密码：密文库只验证；新库 / 明文库才谈加密 -->
      <div v-else-if="step === 2" class="onb-body">
        <!-- 形态 1：库已经是密文 → 只有「输密码打开」 -->
        <template v-if="dbMode === 'verify'">
          <div class="onb-tip">
            <Icon name="database" size="sm" />
            这个文件夹里的库文件头是密文。先输一次数据库密码：既是把库打开，也是确认这把钥匙确实在你手里（这台电脑记过密码也要再确认一次）。
          </div>

          <div v-if="dbOk" class="keydone">
            <Icon name="checkRound" />
            <div>
              <b>数据库已打开 · 刚才核对过钥匙</b>
              <span>点「下一步」去设访问密码；库本身已经是加密的，这里不再改它。</span>
            </div>
          </div>

          <template v-else>
            <div class="lfield">
              <input
                v-model="dbPwd"
                :type="showDb ? 'text' : 'password'"
                placeholder="数据库密码"
                autofocus
                @keyup.enter="openDb"
              />
              <button type="button" tabindex="-1" class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
            </div>
            <button class="w-btn primary full" :disabled="busy" @click="openDb">
              <Icon name="database" />{{ busy ? "打开中…" : "核对并打开文档库" }}
            </button>
          </template>
        </template>

        <!-- 形态 2：新库 / 明文库 → 才问要不要加密 -->
        <template v-else-if="dbMode === 'loading'">
          <div class="onb-tip">
            <Icon name="refresh" size="sm" />
            正在检查这个文件夹里的库…
          </div>
        </template>

        <template v-else-if="dbMode === 'bad'">
          <div class="onb-tip warn">
            <Icon name="info" size="sm" />
            这个文件夹里的库文件头读不出来（文件可能坏了）。这里不能继续，先去「设置 › 安全」查备份或恢复库文件。
          </div>
        </template>

        <template v-else-if="dbMode === 'unsupported'">
          <div class="onb-tip warn">
            <Icon name="info" size="sm" />
            当前构建没有带 SQLCipher，建不了加密库。正式版要求数据库必须加密，请使用正式安装版。
          </div>
        </template>

        <!-- 形态 3：明文库 / 空文件夹 → 强制设数据库密码，没有跳过 -->
        <template v-else>
          <div class="onb-tip">
            <Icon name="database" size="sm" />
            <span>
              <template v-if="dbKind === 'plain'">检测到这个文件夹里已经有数据，而且库还是明文（没加密）。必须就地把整库加密后才能继续使用。</template>
              <template v-else>这个文件夹还没有库，第一次打开会新建一个加密库。</template>
              正式版数据库必须加密，不能跳过；访问密码在下一步，可以留空。
            </span>
          </div>

          <div class="git-row">
            <div class="git-sel on">
              <Icon name="lock" />
              <div>
                <b>设置数据库密码（必填）</b>
                <span>把库文件本身变成密文：别人拿到文件也打不开，忘了密码只能靠备份找回。</span>
              </div>
            </div>
          </div>

          <div class="lfield" style="margin-top: 14px">
            <input
              v-model="dbPwd"
              :type="showDb ? 'text' : 'password'"
              placeholder="数据库密码（至少 8 位）"
              autofocus
              @keyup.enter="next"
            />
            <button type="button" tabindex="-1" class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
          </div>
          <div v-if="dbPwd" class="lfield">
            <input
              v-model="dbPwd2"
              :type="showDb2 ? 'text' : 'password'"
              placeholder="再输一次确认"
              @keyup.enter="next"
            />
            <button type="button" tabindex="-1" class="eye" @click="showDb2 = !showDb2"><Icon :name="showDb2 ? 'eyeOff' : 'eye'" size="sm" /></button>
          </div>
          <div class="strength" v-if="dbPwd"><i v-for="n in 4" :key="n" :class="{ on: n <= dbStrength }"></i></div>
          <div class="strength-lbl" v-if="dbPwd">强度：{{ dbStrengthLabel }}</div>

          <div class="onb-tip">
            <Icon name="shield" size="sm" />
            数据库密码锁的是库文件本身，忘了只能靠备份；访问密码是下一步的应用层门锁，两者互不替代。
          </div>
        </template>
      </div>

      <!-- 3 访问密码 -->
      <div v-else-if="step === 3" class="onb-body">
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
            :placeholder="app.hasKey ? '已有访问密码，输一次确认' : '访问密码（至少 8 位，留空就跳过）'"
            @keyup.enter="next"
          />
          <button type="button" tabindex="-1" class="eye" @click="show = !show"><Icon :name="show ? 'eyeOff' : 'eye'" size="sm" /></button>
        </div>

        <template v-if="!app.hasKey">
          <div class="lfield">
            <input v-model="pwd2" :type="show2 ? 'text' : 'password'" placeholder="再输入一次确认" @keyup.enter="next" />
            <button type="button" tabindex="-1" class="eye" @click="show2 = !show2"><Icon :name="show2 ? 'eyeOff' : 'eye'" size="sm" /></button>
          </div>
          <div class="strength" v-if="pwd"><i v-for="n in 4" :key="n" :class="{ on: n <= strength }"></i></div>
          <div class="strength-lbl" v-if="pwd">强度：{{ strengthLabel }}</div>

          <button type="button" class="linkbtn" @click="wantRecovery = !wantRecovery">
            <Icon name="key" size="sm" />
            {{ wantRecovery ? "不设密保了" : "设一个密保问题（可选，忘了密码能找回）" }}
          </button>
          <template v-if="wantRecovery">
            <div class="recbox">
              <div class="recbox-h"><Icon name="shield" size="sm" />密保问题 · 忘了访问密码时靠它找回</div>
              <div class="lfield">
                <input v-model="q" type="text" placeholder="问题，例如：我的第一台电脑叫什么" />
              </div>
              <div class="lfield">
                <input v-model="a" type="text" placeholder="答案（至少 2 个字）" />
              </div>
            </div>
          </template>
        </template>

        <div class="onb-tip">
          <Icon name="info" size="sm" />
          {{
            app.hasKey
              ? "访问密码和密保都存在这个文档库里，跟着库一起走，删掉别的文件也不影响。"
              : app.secure
                ? "访问密码可找回、可清除；真正锁住数据的是上一步的数据库密码。"
                : "这个版本不带数据库加密，访问密码只是应用层门锁，之后可以补上。"
          }}
        </div>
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
          <div class="line"><span>备份</span><b>{{ app.settings.gitEnabled ? (app.settings.gitRemote || "Git 仓库") : "纯本地" }}</b></div>
          <div class="line"><span>访问密码</span><b>{{ app.hasKey ? "已设置" : "未设置" }}</b></div>
          <div class="line"><span>数据库</span><b>{{ app.hasDbKey ? "已加密" : "明文" }}</b></div>
        </div>
      </div>

      <div class="lerr"><span v-if="err">{{ err }}</span></div>

      <div class="onb-nav">
        <button v-if="step > 1" class="btn" :disabled="busy" @click="back">
          <Icon name="chev" size="sm" class="back" />上一步
        </button>
        <span class="sp"></span>
        <button v-if="step === 3 && !app.hasKey" class="btn ghost" :disabled="busy" @click="skipKey">
          暂不设置
        </button>

        <!-- 第 1 步：Git -->
        <template v-if="step === 1">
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

        <!-- 第 2 / 3 / 4 步 -->
        <button
          v-else
          class="w-btn primary"
          :disabled="
            busy ||
            (step === 2 && dbMode === 'verify' && !dbOk) ||
            (step === 2 && dbMode === 'loading') ||
            (step === 2 && dbMode === 'bad') ||
            (step === 2 && dbMode === 'unsupported')
          "
          @click="next"
        >
          {{
            busy
              ? "处理中…"
              : step === 4
                ? "完成，开始使用"
                : step === 2 && dbMode === "loading"
                  ? "正在检查库…"
                  : step === 2 && dbMode === "bad"
                    ? "库文件损坏，先恢复备份"
                    : step === 2 && dbMode === "unsupported"
                      ? "当前构建不支持加密"
                      : step === 2 && dbMode === "verify" && !dbOk
                        ? "请先核对数据库密码"
                        : "下一步"
          }}
          <Icon v-if="step < 4" name="arrowRight" size="sm" />
          <Icon v-else name="check" size="sm" />
        </button>
      </div>

      <div class="onb-foot">配置只走这一次，之后都能在「设置」里改</div>
    </div>
  </div>

  <RecoveryKeyDialog :open="recDialog" :secret="recSecret" @close="closeRecDialog" />
</template>
