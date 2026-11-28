<script setup lang="ts">
import { ref, computed, onMounted, watch } from "vue";
import Icon from "../components/Icon.vue";
import {
  app,
  setAccessPassword,
  setDbPassword,
  unlockAccess,
  unlockWithDbPassword,
  resumeEncryptedDb,
  openVaultAfterDb,
  resetAccessByRecovery,
  clearAccessByDb,
  askTypedConfirm,
  toast,
} from "../lib/store";

type Mode = "db" | "main" | "setup" | "forgot";

const mode = ref<Mode>("main");
/** 本次已经用数据库密码证明过身份（此时即使忘了访问密码也能清掉它） */
const verifiedDb = ref(false);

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

const strength = computed(() => {
  const p = pwd.value;
  let score = 0;
  if (p.length >= 8) score++;
  if (p.length >= 12) score++;
  if (/[^a-zA-Z0-9]/.test(p) || /\d/.test(p)) score++;
  return score;
});
const strengthLabel = computed(() => ["太短", "一般 · 建议 8 位以上", "较强 · 可再加符号", "强"][strength.value]);
const vaultName = computed(
  () => app.settings.vaultPath.split(/[\\/]/).filter(Boolean).pop() || "文档库"
);

onMounted(async () => {
  // 加密库：锁屏之后后端连接是断的，先用内存里的数据库口令静默重连
  if (app.dbState === "encrypted" && !app.dbReady) {
    const ok = await resumeEncryptedDb();
    if (!ok) {
      mode.value = "db";
      booting.value = false;
      return;
    }
  }
  mode.value = app.hasKey ? "main" : app.blocked ? "db" : "setup";
  booting.value = false;
});

watch(mode, () => {
  err.value = "";
  pwd.value = "";
  pwd2.value = "";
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
  verifiedDb.value = true;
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

async function clearLock() {
  const ok = await askTypedConfirm({
    title: "清除访问密码？",
    message: `你已经用数据库密码打开了「${vaultName}」，说明是主人。清除后这个库不再有入口密码，启动、自动锁定都不再拦人；数据库密码与文档库完全不受影响。`,
    expect: "y",
    ok: "清除访问密码",
    placeholder: "输入 y 确认",
  });
  if (!ok) return;
  await clearAccessByDb();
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
          <button class="eye" @click="showDb = !showDb">
            <Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" />
          </button>
        </div>
        <button class="lbtn" :disabled="!!busy" @click="doDb">
          <Icon name="arrowRight" size="sm" />{{ busy ? "打开中…" : "打开文档库" }}
        </button>
      </template>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>
      <div class="lfoot">
        <span class="lhint">密码丢了就只能重建文档库（数据不加密回不来）</span>
        <a @click="app.view = 'welcome'">换个文件夹</a>
      </div>
    </div>

    <!-- 访问密码 -->
    <div v-else-if="mode === 'main'" class="lock-card">
      <div class="lock-badge"><Icon name="lock" /></div>
      <h1>解锁文档库</h1>
      <p class="lock-sub">
        {{ vaultName }}<br />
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
        <button class="eye" @click="show = !show">
          <Icon :name="show ? 'eyeOff' : 'eye'" size="sm" />
        </button>
      </div>
      <button class="lbtn" :disabled="!!busy" @click="doUnlock">
        <Icon name="arrowRight" size="sm" />{{ busy ? "解锁中…" : "解锁" }}
      </button>
      <div class="lerr"><span v-if="err">{{ err }}</span></div>

      <div class="lfoot">
        <a v-if="app.hasRecovery" @click="mode = 'forgot'">忘记密码 · 用密保找回</a>
        <a v-if="verifiedDb" @click="clearLock">清除访问密码</a>
        <a v-else-if="app.hasDbKey" @click="mode = 'db'">改用数据库密码打开</a>
        <a v-else @click="app.view = 'welcome'">切换文档库</a>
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
        <button class="eye" @click="showNew = !showNew">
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
        <a @click="app.view = 'welcome'">切换文档库</a>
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
        <button class="eye" @click="show = !show"><Icon :name="show ? 'eyeOff' : 'eye'" size="sm" /></button>
      </div>
      <div class="lfield">
        <input v-model="pwd2" :type="show2 ? 'text' : 'password'" placeholder="再输入一次" @keyup.enter="doSetup" />
        <button class="eye" @click="show2 = !show2"><Icon :name="show2 ? 'eyeOff' : 'eye'" size="sm" /></button>
      </div>
      <div class="strength"><i v-for="n in 4" :key="n" :class="{ on: n <= strength }"></i></div>
      <div class="strength-lbl">强度：{{ strengthLabel }}</div>

      <div v-if="app.secure && !app.hasDbKey" class="lfield gap">
        <input v-model="dbPwd" :type="showDb ? 'text' : 'password'" placeholder="顺便加密这个库的数据库密码（可选）" @keyup.enter="doSetup" />
        <button class="eye" @click="showDb = !showDb"><Icon :name="showDb ? 'eyeOff' : 'eye'" size="sm" /></button>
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
  </div>
</template>
