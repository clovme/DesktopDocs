<script setup lang="ts">
import { ref, computed, onMounted, watch } from "vue";
import Icon from "../components/Icon.vue";
import RecoveryKeyDialog from "../components/RecoveryKeyDialog.vue";
import {
  app,
  fetchRecoveryStatus,
  openVaultAfterDb,
  reloadVault,
  resetAccessByRecovery,
  resetDbPasswordWithRecovery,
  resumeEncryptedDb,
  setAccessPassword,
  setDbPassword,
  toast,
  unlockAccess,
  unlockWithDbPassword,
} from "../lib/store";

type Mode = "db" | "main" | "setup" | "forgot" | "recovery";

const mode = ref<Mode>("main");

const pwd = ref("");
const pwd2 = ref("");
const show = ref(false);
const show2 = ref(false);
const dbPwd = ref("");
const showDb = ref(false);
const ans = ref("");
const err = ref("");
const busy = ref("");
const booting = ref(true);

const q = ref("");
const a = ref("");
const wantRecovery = ref(false);

/* 恢复密钥：忘记数据库密码时的第二条路 */
const hasRec = ref(false);
const recKey = ref("");
const recPwd = ref("");
const recPwd2 = ref("");
const recSecret = ref("");
const recDialog = ref(false);
let recResolve: (() => void) | null = null;
function closeRecDialog() {
  recDialog.value = false;
  recSecret.value = "";
  recResolve?.();
  recResolve = null;
}

const strength = computed(() => {
  const p = pwd.value;
  let score = 0;
  if (p.length >= 8) score++;
  if (p.length >= 12) score++;
  if (/[^a-zA-Z0-9]/.test(p) || /\d/.test(p)) score++;
  return score;
});
const strengthLabel = computed(() => ["太短", "一般 · 建议 8 位以上", "较强 · 可再加符号", "强"][strength.value]);

onMounted(async () => {
  if (app.dbState === "encrypted") {
    fetchRecoveryStatus()
      .then((s) => {
        hasRec.value = s.enabled;
      })
      .catch(() => {});
  }
  // 加密库：锁屏之后后端连接是断的，先用内存里的数据库口令静默重连
  if (app.dbState === "encrypted" && !app.dbReady) {
    const ok = await resumeEncryptedDb();
    if (!ok) {
      // 没记着口令，只能先输数据库密码（这一步是打开库，不是「解访问锁」）
      mode.value = "db";
      booting.value = false;
      return;
    }
  }
  // 没有访问密码就没有锁屏：宁可回工作区，也不弹「设置访问密码」这张卡
  if (!app.hasKey && !app.blocked) {
    app.locked = false;
    app.view = "workspace";
    booting.value = false;
    return;
  }
  mode.value = app.hasKey ? "main" : "db";
  booting.value = false;
});

watch(mode, () => {
  err.value = "";
  pwd.value = "";
  pwd2.value = "";
  recKey.value = "";
  recPwd.value = "";
  recPwd2.value = "";
});

async function doDb() {
  err.value = "";
  if (app.blocked) return;
  if (!dbPwd.value) {
    err.value = "请输入数据库密码";
    return;
  }
  busy.value = "db";
  try {
    await unlockWithDbPassword(dbPwd.value);
  } catch (e) {
    busy.value = "";
    err.value = String(e instanceof Error ? e.message : e).includes("不对")
      ? "数据库密码不对，打不开这个库"
      : "打不开这个库：" + String(e);
    return;
  }
  dbPwd.value = "";
  busy.value = "";
  if (app.hasKey) {
    mode.value = "main";
    return;
  }
  toast("库已打开 · 这个库没有访问密码");
  await openVaultAfterDb();
}

async function doUnlock() {
  err.value = "";
  if (!pwd.value) {
    err.value = "请输入访问密码";
    return;
  }
  busy.value = "main";
  const ok = await unlockAccess(pwd.value);
  busy.value = "";
  if (!ok) err.value = "密码不正确，请重试";
}

async function doSetup() {
  err.value = "";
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
  busy.value = "setup";
  try {
    await setAccessPassword(pwd.value, {
      question: wantRecovery.value ? q.value : undefined,
      answer: wantRecovery.value ? a.value : undefined,
    });
    // 库还是明文、又填了数据库密码：这一步整库加密
    if (app.secure && !app.hasDbKey && dbPwd.value) {
      await setDbPassword(dbPwd.value);
    }
    await reloadVault();
    app.locked = false;
    app.view = "workspace";
  } catch (e) {
    err.value = "设置失败：" + String(e instanceof Error ? e.message : e);
  }
  busy.value = "";
}

const newPwd = ref("");
const newPwd2 = ref("");
const showNew = ref(false);

async function doForgot() {
  err.value = "";
  if (newPwd.value.length < 8) {
    err.value = "新访问密码至少 8 位";
    return;
  }
  if (newPwd.value !== newPwd2.value) {
    err.value = "两次输入不一致";
    return;
  }
  busy.value = "forgot";
  try {
    await resetAccessByRecovery(ans.value, newPwd.value);
    toast("访问密码已重置");
    // 改完直接进门，不用再输一遍
    await unlockAccess(newPwd.value);
  } catch (e) {
    err.value = String(e instanceof Error ? e.message : e);
  }
  busy.value = "";
}

/** 用恢复密钥重置数据库密码：成功后后端会返回一把新密钥 */
async function doRecovery() {
  err.value = "";
  if (!recKey.value.trim()) {
    err.value = "先输入恢复密钥";
    return;
  }
  if (recPwd.value.length < 8) {
    err.value = "新数据库密码至少 8 位";
    return;
  }
  if (recPwd.value !== recPwd2.value) {
    err.value = "两次输入不一致";
    return;
  }
  busy.value = "recovery";
  try {
    const key = await resetDbPasswordWithRecovery(recKey.value, recPwd.value);
    recSecret.value = key;
    recDialog.value = true;
    await new Promise<void>((resolve) => {
      recResolve = resolve;
    });
    recKey.value = "";
    recPwd.value = "";
    recPwd2.value = "";
    busy.value = "";
    if (app.hasKey) {
      mode.value = "main";
      return;
    }
    toast("库已打开 · 这个库没有访问密码");
    await openVaultAfterDb();
  } catch (e) {
    busy.value = "";
    err.value = "重置失败：" + String(e instanceof Error ? e.message : e);
  }
}
</script>

<template>
  <div class="lock-screen">
    <div v-if="booting" class="lock-card quiet">
      <div class="lock-badge"><Icon name="lock" /></div>
      <h1>正在打开文档库</h1>
      <p class="lock-sub">读文件头 → 取密码 → 连库</p>
    </div>

    <!-- 第一步：数据库密码（加密库才需要） -->
    <div v-else-if="mode === 'db'" class="lock-card">
      <div class="lock-badge"><Icon name="database" /></div>
      <h1>{{ app.blocked ? "这个库打不开" : "打开加密文档库" }}</h1>
      <p class="lock-sub">
        <span v-if="app.blocked">{{ app.blocked }}</span>
        <template v-else>
          这个库的文件头是密文，先输数据库密码把它打开<br />
          打开之后才轮到访问密码
        </template>
      </p>
      <template v-if="!app.blocked">
        <div class="lfield">
          <input
            v-model="dbPwd"
            :type="showDb ? 'text' : 'password'"
            placeholder="数据库密码"
            autofocus
            @keyup.enter="doDb"
          />
          <button type="button" tabindex="-1" class="eye" @click="showDb = !showDb">
            <Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" />
          </button>
        </div>
        <button class="lbtn" :disabled="!!busy" @click="doDb">
          <Icon name="keySolid" size="sm" />{{ busy ? "打开中…" : "打开文档库" }}
        </button>
      </template>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>
      <div class="lfoot">
        <span class="lhint">
          {{ app.credSaved ? "密码丢了就只能重建文档库（数据不加密回不来）" : "这台电脑还没记住密码 · 输一次就记住了，下次自动开" }}
        </span>
      </div>
      <div v-if="hasRec" class="lfoot">
        <a @click="mode = 'recovery'">忘记数据库密码 · 用恢复密钥重置</a>
      </div>
    </div>

    <!-- 访问密码 -->
    <div v-else-if="mode === 'main'" class="lock-card">
      <div class="lock-badge"><Icon name="lock" /></div>
      <h1>解锁文档库</h1>
      <p class="lock-sub">
        {{ app.hasDbKey ? "库已经打开，输访问密码进门" : "访问密码只做入口校验" }}
      </p>

      <div class="lfield">
        <input
          v-model="pwd"
          :type="show ? 'text' : 'password'"
          placeholder="输入访问密码"
          autofocus
          @keyup.enter="doUnlock"
        />
        <button type="button" tabindex="-1" class="eye" @click="show = !show">
          <Icon :name="show ? 'eyeOff' : 'eye'" size="sm" />
        </button>
      </div>
      <button class="lbtn" :disabled="!!busy" @click="doUnlock">
        <Icon name="keySolid" size="sm" />{{ busy ? "解锁中…" : "解锁" }}
      </button>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>

      <div v-if="app.hasRecovery" class="lfoot">
        <a @click="mode = 'forgot'">忘记密码 · 用密保找回</a>
      </div>
    </div>

    <!-- 密保找回 -->
    <div v-else-if="mode === 'forgot'" class="lock-card">
      <div class="lock-badge"><Icon name="key" /></div>
      <h1>用密保找回访问密码</h1>
      <p class="lock-sub">答案只在本机校验、不上传；找回过程不碰数据库密码</p>

      <div class="rec-q">{{ app.recoveryQuestion || "（这个库没设密保问题）" }}</div>
      <div class="lfield">
        <input v-model="ans" type="text" placeholder="密保答案" autofocus @keyup.enter="doForgot" />
      </div>
      <div class="lfield">
        <input
          v-model="newPwd"
          :type="showNew ? 'text' : 'password'"
          placeholder="新的访问密码（至少 8 位）"
          @keyup.enter="doForgot"
        />
        <button type="button" tabindex="-1" class="eye" @click="showNew = !showNew">
          <Icon :name="showNew ? 'eyeOff' : 'eye'" size="sm" />
        </button>
      </div>
      <div class="lfield">
        <input v-model="newPwd2" :type="showNew ? 'text' : 'password'" placeholder="再输入一次" @keyup.enter="doForgot" />
      </div>
      <button class="lbtn" :disabled="!!busy" @click="doForgot">
        <Icon name="check" size="sm" />{{ busy ? "校验中…" : "校验答案并重置" }}
      </button>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>
      <div class="lfoot">
        <a @click="mode = 'main'">返回解锁</a>
      </div>
    </div>

    <!-- 用恢复密钥重置数据库密码 -->
    <div v-else-if="mode === 'recovery'" class="lock-card">
      <div class="lock-badge"><Icon name="keySolid" /></div>
      <h1>用恢复密钥重置</h1>
      <p class="lock-sub">
        输入生成时保存的那把密钥；重置后整库会用新密码重新加密，并换一把新恢复密钥。
      </p>

      <div class="lfield">
        <input
          v-model="recKey"
          type="text"
          placeholder="恢复密钥（XXXX-XXXX-…）"
          autocomplete="off"
          spellcheck="false"
          autofocus
        />
      </div>
      <div class="lfield">
        <input
          v-model="recPwd"
          type="password"
          placeholder="新的数据库密码（至少 8 位）"
          autocomplete="off"
          @keyup.enter="doRecovery"
        />
      </div>
      <div class="lfield">
        <input
          v-model="recPwd2"
          type="password"
          placeholder="再输入一次新密码"
          autocomplete="off"
          @keyup.enter="doRecovery"
        />
      </div>
      <button class="lbtn" :disabled="!!busy" @click="doRecovery">
        <Icon name="check" size="sm" />{{ busy ? "重置中…" : "重置并打开" }}
      </button>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>
      <div class="lfoot">
        <a @click="mode = 'db'">返回</a>
      </div>
    </div>

    <!-- 首次设密码 -->
    <div v-else class="lock-card">
      <div class="lock-badge"><Icon name="shield" /></div>
      <h1>设置访问密码</h1>
      <p class="lock-sub">
        访问密码只负责开门，密码本身与密保都存在这个文档库里<br />
        数据库密码只负责加密库，两者分开
      </p>
      <div class="lfield">
        <input v-model="pwd" :type="show ? 'text' : 'password'" placeholder="访问密码（至少 8 位）" @keyup.enter="doSetup" />
        <button type="button" tabindex="-1" class="eye" @click="show = !show"><Icon :name="show ? 'eyeOff' : 'eye'" size="sm" /></button>
      </div>
      <div class="lfield">
        <input v-model="pwd2" :type="show2 ? 'text' : 'password'" placeholder="再输入一次" @keyup.enter="doSetup" />
        <button type="button" tabindex="-1" class="eye" @click="show2 = !show2"><Icon :name="show2 ? 'eyeOff' : 'eye'" size="sm" /></button>
      </div>
      <div class="strength"><i v-for="n in 4" :key="n" :class="{ on: n <= strength }"></i></div>
      <div class="strength-lbl">强度：{{ strengthLabel }}</div>

      <div v-if="app.secure && !app.hasDbKey" class="lfield gap">
        <input v-model="dbPwd" :type="showDb ? 'text' : 'password'" placeholder="顺便加密这个库的数据库密码（可选）" @keyup.enter="doSetup" />
        <button type="button" tabindex="-1" class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
      </div>

      <button class="lbtn ghost small" @click="wantRecovery = !wantRecovery">
        <Icon name="key" size="sm" />{{ wantRecovery ? "不设密保了" : "顺便设个密保问题（可选）" }}
      </button>
      <template v-if="wantRecovery">
        <div class="lfield">
          <input v-model="q" type="text" placeholder="问题，例如：我的第一台电脑叫什么" />
        </div>
        <div class="lfield">
          <input v-model="a" type="text" placeholder="答案（至少 2 个字，不区分大小写）" />
        </div>
        <div class="setup-tip">
          密保只用来重置访问密码：答对就能换新密码，不需要数据库密码；问题和答案都只存在这个文档库里。
        </div>
      </template>

      <button class="lbtn" :disabled="!!busy" @click="doSetup">
        {{ busy ? "创建中…" : "设置并进入" }}
      </button>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>

      <div class="lfoot">
        <a v-if="app.hasKey" @click="mode = 'main'">返回解锁</a>
        <a v-if="!app.hasDbKey" @click="app.locked = false; app.view = 'workspace'">跳过，稍后再设</a>
      </div>
    </div>

    <div class="lock-corner">
      <span class="dot">本地存储 · 未联网</span>
    </div>

    <RecoveryKeyDialog :open="recDialog" :secret="recSecret" @close="closeRecDialog" />
  </div>
</template>
