<script setup lang="ts">
import { nextTick, onMounted, ref } from "vue";
import Icon from "../../../components/Icon.vue";
import RecoveryKeyDialog from "../../../components/RecoveryKeyDialog.vue";
import type { RecoveryStatus } from "../../../lib/types";
import {
  app,
  askConfirm,
  askTypedConfirm,
  changeDbPassword,
  clearAccessPassword,
  clearRecovery,
  disableRecoveryKey,
  enableRecoveryKey,
  fetchRecoveryStatus,
  forgetDevicePassword,
  regenerateRecoveryKey,
  saveRecovery,
  setAccessPassword,
  setDbPassword,
  toast,
  verifyAccess,
} from "../../../lib/store";

/* ---------- 数据库密码：明文库设、加密库换（整库 rekey） ---------- */

const dbEdit = ref(false);
const dbPwd = ref("");
const dbPwd2 = ref("");
const dbBusy = ref(false);
const dbEl = ref<HTMLInputElement | null>(null);
const dbEl2 = ref<HTMLInputElement | null>(null);

async function openDbPwd() {
  dbEdit.value = true;
  dbPwd.value = "";
  dbPwd2.value = "";
  await nextTick();
  (dbEl.value ?? dbEl2.value)?.focus();
}

function closeDbPwd() {
  dbEdit.value = false;
  dbPwd.value = "";
  dbPwd2.value = "";
}

async function saveDbPwd() {
  if (dbBusy.value) return;
  dbBusy.value = true;
  try {
    if (app.hasDbKey) {
      const invalidated = await changeDbPassword(dbPwd.value, dbPwd2.value);
      if (invalidated) {
        // 旧恢复密钥包的是旧密码，已经作废；用刚输入的新密码立刻补一把
        try {
          const secret = await enableRecoveryKey(dbPwd2.value);
          recKeySecret.value = secret.key;
          recKeyDialog.value = true;
          await refreshRecKey();
        } catch (e) {
          toast("密码已更换，但恢复密钥没生成成功：" + String(e instanceof Error ? e.message : e));
          await refreshRecKey();
        }
      }
    } else {
      await setDbPassword(dbPwd2.value);
    }
    closeDbPwd();
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    dbBusy.value = false;
  }
}

/* ---------- 恢复密钥：忘记数据库密码时的第二条路 ---------- */

const recKeyStatus = ref<RecoveryStatus>({ enabled: false, created: 0 });
const recKeyMode = ref<"" | "enable" | "regenerate" | "disable">("");
const recKeyPwd = ref("");
const recKeyBusy = ref(false);
const recKeySecret = ref("");
const recKeyDialog = ref(false);
const recKeyEl = ref<HTMLInputElement | null>(null);

async function refreshRecKey() {
  try {
    recKeyStatus.value = await fetchRecoveryStatus();
  } catch {
    recKeyStatus.value = { enabled: false, created: 0 };
  }
}
onMounted(refreshRecKey);

async function startRecKey(mode: "enable" | "regenerate" | "disable") {
  recKeyMode.value = mode;
  recKeyPwd.value = "";
  await nextTick();
  recKeyEl.value?.focus();
}

function cancelRecKey() {
  recKeyMode.value = "";
  recKeyPwd.value = "";
}

function closeRecKeyDialog() {
  recKeyDialog.value = false;
  recKeySecret.value = "";
}

async function confirmRecKey() {
  if (recKeyBusy.value) return;
  if (!recKeyPwd.value) return toast("先输入当前数据库密码");
  if (recKeyMode.value === "disable") {
    const ok = await askConfirm({
      title: "关闭恢复密钥？",
      message: "关闭后忘记数据库密码就只能重建文档库；已经保存的旧密钥也会立刻作废。",
      ok: "关闭",
      danger: true,
    });
    if (!ok) return;
  }
  recKeyBusy.value = true;
  try {
    if (recKeyMode.value === "enable" || recKeyMode.value === "regenerate") {
      const secret =
        recKeyMode.value === "enable"
          ? await enableRecoveryKey(recKeyPwd.value)
          : await regenerateRecoveryKey(recKeyPwd.value);
      recKeySecret.value = secret.key;
      recKeyDialog.value = true;
      toast(recKeyMode.value === "enable" ? "恢复密钥已生成" : "恢复密钥已重新生成 · 旧密钥作废");
    } else if (recKeyMode.value === "disable") {
      await disableRecoveryKey(recKeyPwd.value);
      toast("恢复密钥已关闭");
    }
    cancelRecKey();
    await refreshRecKey();
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    recKeyBusy.value = false;
  }
}

/* ---------- 访问密码：没设就直接设，已设就验旧的再换新的 ---------- */

const keyEdit = ref(false);
const keyCur = ref("");
const keyPwd = ref("");
const keyPwd2 = ref("");
const keyBusy = ref(false);

async function openKey() {
  keyEdit.value = true;
  keyCur.value = "";
  keyPwd.value = "";
  keyPwd2.value = "";
  await nextTick();
}

function closeKey() {
  keyEdit.value = false;
  keyCur.value = "";
  keyPwd.value = "";
  keyPwd2.value = "";
}

/** 改访问密码只动 security 表里的门锁记录，不碰数据库、也不重新加密库 */
async function saveKey() {
  if (keyBusy.value) return;
  const had = app.hasKey;
  if (keyPwd.value.length < 8) return toast("访问密码至少 8 位");
  if (keyPwd.value !== keyPwd2.value) return toast("两次输入的新密码不一致");
  if (had) {
    if (!keyCur.value) return toast("先输一次现在的访问密码");
    if (!(await verifyAccess(keyCur.value))) return toast("原访问密码不对");
  }
  keyBusy.value = true;
  try {
    await setAccessPassword(keyPwd.value);
    closeKey();
    toast(had ? "访问密码已更新 · 锁屏用新密码" : "访问密码已设好 · 下次启动会先停在解锁界面");
  } catch (e) {
    toast("设访问密码失败：" + String(e instanceof Error ? e.message : e));
  } finally {
    keyBusy.value = false;
  }
}

/* ---------- 清除密码：先验原密码，再输 y 才真清 ---------- */

const clearKind = ref<"" | "access">("");
const clearPwd = ref("");
const clearBusy = ref(false);
const clearEl = ref<HTMLInputElement | null>(null);

async function openClear() {
  clearKind.value = "access";
  clearPwd.value = "";
  await nextTick();
  clearEl.value?.focus();
}

function closeClear() {
  clearKind.value = "";
  clearPwd.value = "";
}

async function doClear() {
  if (clearBusy.value) return;
  if (!clearKind.value) return;
  const p = clearPwd.value.trim();
  if (!p) {
    toast("先输原来的访问密码");
    return;
  }
  clearBusy.value = true;
  try {
    // 第一步：考验原始访问密码
    const ok = await verifyAccess(p);
    if (!ok) {
      toast("原访问密码不对");
      return;
    }
    // 第二步：必须手打 y
    const go = await askTypedConfirm({
      title: "清除访问密码？",
      message:
        "访问密码只是一把门锁：清除后启动、锁定、唤醒都不再需要它；数据库密码、库里的文档与密保之外的东西一个字都不会变（密保一起收掉）。",
      expect: "y",
      ok: "清除访问密码",
      placeholder: "输入 y 确认",
    });
    if (!go) return;
    await clearAccessPassword();
    closeClear();
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    clearBusy.value = false;
  }
}

/** 忘掉这台电脑记住的数据库密码（库本身完全不动） */
async function forgetCred() {
  const go = await askTypedConfirm({
    title: "清除记住的数据库密码？",
    message: "只会删掉 Windows 凭据里这条记录，库仍然是加密的；下次启动要自己输数据库密码。",
    expect: "y",
    ok: "清除记住的密码",
    placeholder: "输入 y 确认",
  });
  if (!go) return;
  await forgetDevicePassword();
}

/* ---------- 密保问题：只用来找回访问密码 ---------- */

const recEdit = ref(false);
const recQ = ref(app.recoveryQuestion);
const recA = ref("");
const recBusy = ref(false);

async function openRecovery() {
  recEdit.value = true;
  recQ.value = app.recoveryQuestion;
  recA.value = "";
  await nextTick();
}

async function saveRec() {
  if (recBusy.value) return;
  recBusy.value = true;
  try {
    await saveRecovery(recQ.value, recA.value);
    recEdit.value = false;
    recA.value = "";
  } catch (e) {
    toast(String(e instanceof Error ? e.message : e));
  } finally {
    recBusy.value = false;
  }
}

async function dropRec() {
  const go = await askTypedConfirm({
    title: "清除密保问题？",
    message: "清掉之后就不能用密保找回访问密码了，只能先输数据库密码再清除访问密码。",
    expect: "y",
    ok: "清除密保",
    placeholder: "输入 y 确认",
  });
  if (!go) return;
  await clearRecovery();
}
</script>

<template>
  <div class="hd">
    <h2>安全与加密</h2>
    <p>
      两个密码分工不同：访问密码只负责开门（可改、可清、可用密保找回），数据库密码只负责整库加密（丢了只能重建）。
      访问密码与密保存在这个文档库里；数据库密码不进文件夹，文件夹里也没有别的元文件。
    </p>
  </div>
  <div class="stack">
    <div class="set-card">
      <div class="t"><b>访问密码</b><span class="tag">{{ app.hasKey ? "已设置" : "未设置" }}</span></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>进入应用用这一个</b>
            <span>启动、自动锁定、从托盘唤醒都只认它；改它、清它都不碰数据库，也不会重新加密库。</span>
          </div>
          <div class="ctl">
            <button class="btn" @click="openKey">{{ app.hasKey ? "修改" : "设置" }}</button>
            <button class="btn" :disabled="!app.hasKey" @click="openClear">清除</button>
          </div>
        </div>
        <div v-if="keyEdit" class="set-row">
          <div class="txt">
            <b>{{ app.hasKey ? "换一个新的访问密码" : "给这个库设一个访问密码" }}</b>
            <span>
              {{
                app.hasKey
                  ? "先验现在这个，再输新的；只改门锁记录，数据库和文档一个字不动。"
                  : "设好之后，启动、自动锁定、从托盘唤醒都会先停在解锁界面。"
              }}
            </span>
          </div>
          <div class="ctl col">
            <input
              v-if="app.hasKey"
              v-model="keyCur"
              class="db-input wide"
              type="password"
              placeholder="现在的访问密码"
              autocomplete="off"
              @keydown.enter.prevent="saveKey"
            />
            <input
              v-model="keyPwd"
              class="db-input wide"
              type="password"
              :placeholder="app.hasKey ? '新访问密码（至少 8 位）' : '访问密码（至少 8 位）'"
              autocomplete="off"
              @keydown.enter.prevent="saveKey"
            />
            <div class="row">
              <input
                v-model="keyPwd2"
                class="db-input"
                type="password"
                placeholder="再输一次确认"
                autocomplete="off"
                @keydown.enter.prevent="saveKey"
              />
              <button class="btn" @click="closeKey">取消</button>
              <button class="btn primary" :disabled="keyBusy" @click="saveKey">
                {{ keyBusy ? "保存中…" : "保存" }}
              </button>
            </div>
          </div>
        </div>
        <div v-if="!app.hasRecovery && app.hasKey && !keyEdit" class="set-note">
          <Icon name="key" size="sm" />
          没设密保就记牢它：忘了只能先用数据库密码验证，再清除重设。
        </div>
        <div v-if="clearKind === 'access'" class="set-row">
          <div class="txt">
            <b>先验原密码，再输 y</b>
            <span>输对访问密码之后，会再让你手打一个 y 确认，避免误清。</span>
          </div>
          <div class="ctl">
            <input
              ref="clearEl"
              v-model="clearPwd"
              class="db-input"
              type="password"
              placeholder="原访问密码"
              autocomplete="off"
              @keydown.enter.prevent="doClear"
              @keydown.esc.prevent="closeClear"
            />
            <button class="btn" @click="closeClear">取消</button>
            <button class="btn danger" :disabled="clearBusy" @click="doClear">
              {{ clearBusy ? "校验中…" : "验证并清除" }}
            </button>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          {{
            app.hasKey
              ? app.hasRecovery
                ? "存在库内的 security 表 · 已设密保，忘记可以用问题答案重置"
                : "存在库内的 security 表 · 没设密保，忘记只能先用数据库密码验证再清除"
              : "还没设访问密码，这个库现在没有入口保护"
          }}
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>数据库密码</b>
        <span class="tag">{{ app.hasDbKey ? "已加密" : app.dbState === "corrupt" ? "库文件读不出" : "明文库" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>整库加密，钥匙只在你手里</b>
            <span>设了它，库文件头和内容都是密文，删掉任何配置文件也读不出文档；换一台电脑要重新输一次。</span>
          </div>
          <div class="ctl">
            <button class="btn" :disabled="!app.secure" @click="openDbPwd">{{ app.hasDbKey ? "更换" : "设置" }}</button>
          </div>
        </div>
        <div v-if="dbEdit" class="set-row">
          <div class="txt">
            <b>{{ app.hasDbKey ? "换数据库密码" : "给这个明文库设数据库密码" }}</b>
            <span>{{ app.hasDbKey ? "换密码会把整库用新口令重新加密（大库要等一会儿），旧口令立刻作废。" : "整库就地加密成密文，之后启动要先输它。" }}</span>
          </div>
          <div class="ctl col">
            <input
              v-if="app.hasDbKey"
              ref="dbEl"
              v-model="dbPwd"
              class="db-input wide"
              type="password"
              placeholder="当前数据库密码"
              autocomplete="off"
              @keydown.esc.prevent="closeDbPwd"
            />
            <div class="row">
              <input
                ref="dbEl2"
                v-model="dbPwd2"
                class="db-input"
                type="password"
                :placeholder="app.hasDbKey ? '新的密码（至少 8 位）' : '数据库密码（至少 8 位）'"
                autocomplete="off"
                @keydown.enter.prevent="saveDbPwd"
                @keydown.esc.prevent="closeDbPwd"
              />
              <button class="btn" @click="closeDbPwd">取消</button>
              <button class="btn primary" :disabled="dbBusy" @click="saveDbPwd">
                {{ dbBusy ? "处理中…" : app.hasDbKey ? "重新加密" : "加密" }}
              </button>
            </div>
          </div>
        </div>
        <div class="set-note">
          <Icon name="info" size="sm" />
          {{
            !app.secure
              ? "当前构建不带 SQLCipher，无法满足“数据库必须加密”的要求（正式版才启用）。"
              : app.hasDbKey
                ? "库已加密：打开前先输数据库密码；这台电脑记过的话会自动带上。数据库密码只能更换，不能清除回明文。"
                : "这个库还没加密。正式版要求数据库必须加密，请先设置数据库密码把它就地加密。"
          }}
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>恢复密钥</b>
        <span class="tag">{{ recKeyStatus.enabled ? "已开启" : "未开启" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>忘记数据库密码时用它重置</b>
            <span>生成一把随机密钥，用它把当前数据库密码加密保存；密钥只在生成时显示一次，后端不保存明文，也不能再次查看。</span>
          </div>
          <div class="ctl">
            <button v-if="!recKeyStatus.enabled" class="btn primary" :disabled="!app.hasDbKey" @click="startRecKey('enable')">生成</button>
            <template v-else>
              <button class="btn" @click="startRecKey('regenerate')">重新生成</button>
              <button class="btn" @click="startRecKey('disable')">关闭</button>
            </template>
          </div>
        </div>
        <div v-if="recKeyMode" class="set-row">
          <div class="txt">
            <b>{{ recKeyMode === "disable" ? "确认关闭恢复密钥" : "验证当前数据库密码" }}</b>
            <span>恢复密钥包裹的是当前密码，所以需要先验证一次；密码本身不会写入恢复文件。</span>
          </div>
          <div class="ctl col">
            <input
              ref="recKeyEl"
              v-model="recKeyPwd"
              class="db-input wide"
              type="password"
              placeholder="当前数据库密码"
              autocomplete="off"
              @keydown.enter.prevent="confirmRecKey"
              @keydown.esc.prevent="cancelRecKey"
            />
            <div class="row">
              <button class="btn" @click="cancelRecKey">取消</button>
              <button class="btn primary" :disabled="recKeyBusy" @click="confirmRecKey">
                {{ recKeyBusy ? "处理中…" : recKeyMode === "disable" ? "确认关闭" : "生成" }}
              </button>
            </div>
          </div>
        </div>
        <div class="set-note">
          <Icon name="shield" size="sm" />
          恢复密钥等于第二把能打开数据库的钥匙：只显示一次，请抄写或存进密码管理器；不要放在文档库、备份目录或本应用的笔记里。用过一次后会换新，届时需要再保存一次。
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>这台电脑记住的数据库密码</b>
        <span class="tag">{{ app.credSaved ? "已记住" : "未记住" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>启动时自动带上</b>
            <span>记住之后启动不用再输长密码；换台电脑就没有这份记忆了。</span>
          </div>
          <div class="ctl">
            <button class="btn" :disabled="!app.credSaved" @click="forgetCred">清除</button>
          </div>
        </div>
      </div>
    </div>

    <div class="set-card">
      <div class="t">
        <b>密保问题</b>
        <span class="tag">{{ app.hasRecovery ? "已设置" : "未设置" }}</span>
      </div>
      <div class="bd">
        <div class="set-row">
          <div class="txt">
            <b>忘记访问密码时用它找回</b>
            <span>问题和答案都只存在这个文档库里（答案只存派生值）；答对就直接换新访问密码，不动数据库密码。</span>
          </div>
          <div class="ctl">
            <button class="btn" :disabled="!app.hasKey" @click="openRecovery">
              {{ app.hasRecovery ? "更换" : "设置" }}
            </button>
            <button class="btn" :disabled="!app.hasRecovery" @click="dropRec">清除</button>
          </div>
        </div>
        <div v-if="recEdit" class="set-row">
          <div class="txt">
            <b>问题与答案</b>
            <span>问题明文保存（锁屏时会显示），答案只存派生值，不区分大小写。</span>
          </div>
          <div class="ctl col">
            <input v-model="recQ" class="db-input wide" type="text" placeholder="问题，例如：第一台电脑叫什么" />
            <div class="row">
              <input v-model="recA" class="db-input" type="text" placeholder="答案（至少 2 个字）" />
              <button class="btn" @click="recEdit = false">取消</button>
              <button class="btn primary" :disabled="recBusy" @click="saveRec">
                {{ recBusy ? "保存中…" : "保存" }}
              </button>
            </div>
          </div>
        </div>
        <div v-if="app.hasRecovery && !recEdit" class="set-note">
          <Icon name="key" size="sm" />
          当前问题：{{ app.recoveryQuestion }}
        </div>
      </div>
    </div>

    <div class="set-card danger-card">
      <div class="t"><b>危险操作</b></div>
      <div class="bd">
        <div class="set-row">
          <div class="txt"><b>重置文档库</b><span>清空索引与配置，Markdown 原文件与附件保留在磁盘上。</span></div>
          <div class="ctl"><button class="btn danger" @click="toast('原型阶段不执行删除')">重置</button></div>
        </div>
      </div>
    </div>

    <RecoveryKeyDialog :open="recKeyDialog" :secret="recKeySecret" @close="closeRecKeyDialog" />
  </div>
</template>
