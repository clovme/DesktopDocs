import * as api from "../api";
import type { Security, Settings, TreeNode, VaultProbe } from "../types";
import { app, toast } from "./base";
import { openDoc, saveAll } from "./docs";
import { refreshGit } from "./git";
import { applyAppearance, applyTheme, readIndexMap, writeTreePref } from "./settings";
import { refreshTree } from "./tree";

/* --------------------------- 密码与门锁（库内 + 凭据） --------------------------- */

export const enc = new TextDecoder();
const dec = new TextEncoder();

function b64(buf: ArrayBuffer | ArrayBufferView) {
  const arr = buf instanceof Uint8Array ? buf : new Uint8Array(buf as ArrayBuffer);
  return btoa(String.fromCharCode(...arr));
}

async function pbkdf2(pwd: string, salt: string, iterations: number): Promise<ArrayBuffer> {
  const key = await crypto.subtle.importKey("raw", dec.encode(pwd), "PBKDF2", false, ["deriveBits"]);
  return crypto.subtle.deriveBits(
    { name: "PBKDF2", salt: dec.encode(salt), iterations, hash: "SHA-256" },
    key,
    256
  );
}

export async function deriveHash(pwd: string, salt: string, iterations: number) {
  return b64(await pbkdf2(pwd, salt, iterations));
}

const ITER = 210000;
const newSalt = () => b64(crypto.getRandomValues(new Uint8Array(16)));
/** 密保答案规范化：去空白、不分大小写 */
const normAnswer = (s: string) => s.trim().toLowerCase();

/**
 * 本次进程里唯一留着的明文密码：数据库密码。
 * 访问密码、密保问题与答案的派生值都只存在库内的 security 表，不在任何元文件里。
 */
let dbPassword: string | null = null;

export function dbUnlocked() {
  return !!dbPassword;
}

/** 丢弃内存里留着的数据库密码（换库等场景用，不碰系统凭据） */
export function clearMemoryDbPassword() {
  dbPassword = null;
}

/** 读库里的门锁（访问密码 / 密保）并同步到界面状态；库必须已经打开 */
export async function refreshSecurity(): Promise<Security | null> {
  const s = await api.securityGet().catch(() => null);
  if (s) cachedSecurity = s;
  app.hasKey = !!s?.accessHash;
  app.hasRecovery = !!s?.recHash;
  app.recoveryQuestion = s?.recQuestion ?? "";
  return s;
}

/** 重新判断当前数据文件夹里那个库的状态（切换目录 / 引导时用） */
export async function refreshKeyState(): Promise<VaultProbe | null> {
  const probe = await api.vaultProbe(app.settings.vaultPath || undefined).catch(() => null);
  if (!probe) return null;
  app.secure = probe.sqlcipher;
  app.dbState = probe.dbState as any;
  app.hasDbKey = probe.dbState === "encrypted";
  app.credSaved = probe.dbState === "encrypted" ? !!(await api.credGet().catch(() => null)) : false;
  // 明文库不能打开读门锁了：数据库必须加密，等引导里加密完再读 security
  if (probe.dbState !== "encrypted") app.hasKey = false;
  return probe;
}

/** 最近一次读到的门锁记录（库关着时校验密码就靠它，不然会被误判成密码错） */
let cachedSecurity: Security | null = null;

/** 校验访问密码；库没打开时先自己把连接找回来，再拿门锁记录比 */
export async function verifyAccess(pwd: string) {
  let s = await api.securityGet().catch(() => null);
  if (!s && app.dbState === "encrypted") {
    // 锁屏时后端连接是关着的：先用这台机器记住的数据库密码把库重开一次
    if (await unlockFromCredential().catch(() => false)) {
      s = await api.securityGet().catch(() => null);
    }
    if (!s && cachedSecurity) {
      // 连不上库但门锁记录在手上：就地比哈希，别把「读不到」当成「密码错」
      s = cachedSecurity;
      const ok = b64(await pbkdf2(pwd, s.accessSalt ?? "", s.accessIter ?? ITER)) === s.accessHash;
      return ok;
    }
  }
  if (!s?.accessSalt || !s.accessHash) return false;
  return b64(await pbkdf2(pwd, s.accessSalt, s.accessIter ?? ITER)) === s.accessHash;
}

/** 设 / 改访问密码，顺手可以带一对密保；两者都写进库里的 security 表 */
export async function setAccessPassword(
  pwd: string,
  opts: { question?: string; answer?: string } = {}
) {
  if (pwd.length < 8) throw new Error("访问密码至少 8 位");
  const cur = (await api.securityGet().catch(() => null)) ?? { createdAt: Date.now() };
  const salt = newSalt();
  const s: Security = {
    ...cur,
    createdAt: cur.createdAt || Date.now(),
    accessSalt: salt,
    accessHash: b64(await pbkdf2(pwd, salt, ITER)),
    accessIter: ITER,
  };
  if (opts.question && opts.answer) {
    const recSalt = newSalt();
    s.recQuestion = opts.question.trim();
    s.recSalt = recSalt;
    s.recIter = ITER;
    s.recHash = b64(await pbkdf2(normAnswer(opts.answer), recSalt, ITER));
  }
  await api.securitySet(s);
  await refreshSecurity();
}

/**
 * 清除访问密码（连带密保，因为没密码可找回了）。
 * 调用方必须先验过原密码、并拿到手打 y 的确认。
 */
export async function clearAccessPassword() {
  const cur = await api.securityGet().catch(() => null);
  if (!cur) return;
  await api.securitySet({ createdAt: cur.createdAt || Date.now() });
  app.hasKey = false;
  app.hasRecovery = false;
  app.recoveryQuestion = "";
  app.locked = false;
  app.settings.lockOnStart = false;
  await api.saveSettings(app.settings);
  app.view = "workspace";
  toast("访问密码已清除 · 数据库密码与文档库未受影响");
}

/** 设 / 换密保问题（只用于找回访问密码） */
export async function saveRecovery(question: string, answer: string) {
  if (!question.trim()) throw new Error("先把问题写上");
  if (normAnswer(answer).length < 2) throw new Error("答案至少 2 个字");
  const cur = (await api.securityGet().catch(() => null)) ?? { createdAt: Date.now() };
  if (!cur.accessHash) throw new Error("先设一个访问密码，密保是给它用的");
  const recSalt = newSalt();
  const s: Security = {
    ...cur,
    recQuestion: question.trim(),
    recSalt,
    recIter: ITER,
    recHash: b64(await pbkdf2(normAnswer(answer), recSalt, ITER)),
  };
  await api.securitySet(s);
  app.hasRecovery = true;
  app.recoveryQuestion = s.recQuestion ?? "";
  toast("密保已保存 · 它跟密码一起存在这个文档库里");
}

export async function clearRecovery() {
  const cur = await api.securityGet().catch(() => null);
  if (!cur) return;
  const s: Security = { ...cur };
  delete s.recQuestion;
  delete s.recSalt;
  delete s.recHash;
  delete s.recIter;
  await api.securitySet(s);
  app.hasRecovery = false;
  app.recoveryQuestion = "";
  toast("密保已清除");
}

/** 密保找回：答对答案就直接换掉访问密码，不碰数据库密码，也不动库 */
export async function resetAccessByRecovery(answer: string, newPwd: string) {
  if (newPwd.length < 8) throw new Error("至少 8 位");
  const s = await api.securityGet().catch(() => null);
  if (!s?.recSalt || !s.recHash) throw new Error("这个库没设密保，只能用数据库密码清除访问密码");
  const ok = b64(await pbkdf2(normAnswer(answer), s.recSalt, s.recIter ?? ITER)) === s.recHash;
  if (!ok) throw new Error("答案不对");
  await setAccessPassword(newPwd);
  return true;
}

/* --------------------------- 数据库密码（凭据 + rekey） --------------------------- */

/** 把数据库密码记进这台电脑的凭据管理器；存不下就明说，别让用户下次干瞪眼 */
async function rememberDbPassword(pwd: string): Promise<boolean> {
  try {
    await api.credSet(pwd);
    app.credSaved = true;
    return true;
  } catch (e) {
    app.credSaved = false;
    toast("这台电脑没记下数据库密码：" + String(e instanceof Error ? e.message : e) + " · 下次启动要手输");
    return false;
  }
}

/**
 * 给明文库设数据库密码：整库加密，口令同时记进这台电脑的凭据管理器。
 * 加密后「删掉任何文件都不会露出明文」——密码只在你脑子里和系统凭据里。
 */
export async function setDbPassword(pwd: string, remember = true) {
  if (pwd.length < 8) throw new Error("数据库密码至少 8 位");
  // 只看当前这个文件夹的库文件头：全局 dbState 可能被上一次自动开库的探测覆盖过，不能拿来当依据
  const probe = await api.vaultProbe(app.settings.vaultPath || undefined).catch(() => null);
  const already = probe ? probe.dbState === "encrypted" : app.dbState === "encrypted";
  if (already) throw new Error("库已经是加密的，换密码请用「更换」");
  await api.encryptDb(pwd);
  dbPassword = pwd;
  app.hasDbKey = true;
  app.dbState = "encrypted";
  app.dbReady = true;
  if (remember) {
    await rememberDbPassword(pwd);
  } else {
    await api.credClear().catch(() => {});
    app.credSaved = false;
  }
  await reloadVault();
  toast(remember ? "文档库已加密 · 密码也记在这台电脑上" : "文档库已加密 · 这台电脑没有记密码");
}

/** 换数据库密码：整库用新口令重新加密（rekey），旧口令我直接作废。
 *  返回旧恢复密钥是否因此失效，调用方可以提醒用户重新生成。 */
export async function changeDbPassword(oldPwd: string, newPwd: string, remember = true): Promise<boolean> {
  if (newPwd.length < 8) throw new Error("新密码至少 8 位");
  const invalidated = await api.changeDbPassword(oldPwd, newPwd);
  dbPassword = newPwd;
  app.dbState = "encrypted";
  app.hasDbKey = true;
  if (remember) {
    await rememberDbPassword(newPwd);
  } else {
    await api.credClear().catch(() => {});
    app.credSaved = false;
  }
  await reloadVault();
  toast("数据库密码已更换 · 整库已重新加密");
  return invalidated;
}

/* --------------------------- 恢复密钥 --------------------------- */

export async function fetchRecoveryStatus() {
  return api.recoveryStatus();
}

/** 开启恢复密钥：会先校验当前数据库密码，返回只展示一次的密钥 */
export async function enableRecoveryKey(password: string) {
  return api.recoveryEnable(password);
}

/** 重新生成：旧密钥立刻作废 */
export async function regenerateRecoveryKey(password: string) {
  return api.recoveryRegenerate(password);
}

export async function disableRecoveryKey(password: string) {
  await api.recoveryDisable(password);
}

/**
 * 忘记数据库密码时用恢复密钥重置：
 * 后端解出旧密码并整库 rekey，这里只负责同步内存状态和本机凭据。
 * 返回新的恢复密钥。
 */
export async function resetDbPasswordWithRecovery(key: string, newPwd: string): Promise<string> {
  if (newPwd.length < 8) throw new Error("新数据库密码至少 8 位");
  const secret = await api.recoveryUnlock(key, newPwd);
  dbPassword = newPwd;
  app.dbReady = true;
  app.dbState = "encrypted";
  app.hasDbKey = true;
  // 旧凭据里的密码已经作废，清掉，避免下次启动拿错密码
  await api.credClear().catch(() => {});
  app.credSaved = false;
  await refreshSecurity();
  await reloadVault();
  toast("数据库密码已重置 · 请保存新的恢复密钥");
  return secret.key;
}

/** 输对数据库密码才开库；开库后读库里的门锁，有访问密码就交给锁屏那一关 */
export async function unlockWithDbPassword(pwd: string) {
  await api.unlockDb(pwd);
  dbPassword = pwd;
  app.dbReady = true;
  app.dbState = "encrypted";
  app.hasDbKey = true;
  if (!app.credSaved) {
    await rememberDbPassword(pwd);
  }
  await refreshSecurity();
}

/** 凭据里记着这台机器的数据库密码：静默开库。没有或失效返回 false */
export async function unlockFromCredential(): Promise<boolean> {
  const p = await api.credGet().catch(() => null);
  if (!p) return false;
  try {
    await api.unlockDb(p);
  } catch {
    // 记着的那份打不开（库换过密码 / 被拷到了别的库）：删掉它，转手输
    await api.credClear().catch(() => {});
    app.credSaved = false;
    return false;
  }
  dbPassword = p;
  app.dbReady = true;
  app.credSaved = true;
  await refreshSecurity();
  return true;
}

/** 锁屏回到主解锁页时，用内存里的口令把库重新连上（不用再输长密码） */
export async function resumeEncryptedDb(): Promise<boolean> {
  if (app.dbState !== "encrypted" || app.dbReady) return true;
  if (!dbPassword) return false;
  try {
    await api.unlockDb(dbPassword);
  } catch {
    dbPassword = null;
    return false;
  }
  app.dbReady = true;
  return true;
}

/** 忘掉这台电脑记住的数据库密码（库本身不动，下次要手输） */
export async function forgetDevicePassword() {
  await api.credClear().catch(() => {});
  app.credSaved = false;
  toast("已清除这台电脑记住的数据库密码 · 下次需要手输");
}

/* ------------------------------- 启动 / 进入 / 锁定 ------------------------------- */

/**
 * 按「这个库本身的状态」决定怎么进：
 * 密文库 → 先数据库密码（凭据里有就直接开），再（库里有访问密码才）问访问密码；
 * 明文库 / 新库 → 不再直接打开，统一回到引导第 2 步，必须先建 / 加密成密文库。
 */
export async function enterVault() {
  app.blocked = "";
  let probe;
  try {
    probe = await api.vaultProbe(app.settings.vaultPath);
  } catch (e) {
    console.warn("probe failed", e);
    probe = { path: app.settings.vaultPath, hasDb: false, dbState: "none", sqlcipher: app.secure };
  }
  app.secure = probe.sqlcipher;
  app.dbState = probe.dbState as any;
  app.hasDbKey = probe.dbState === "encrypted";

  if (probe.dbState === "corrupt") {
    app.blocked = "文档库文件读不出文件头，可能是被中断的写入或拷贝损坏了。";
    app.locked = true;
    app.view = "lock";
    return;
  }

  if (probe.dbState === "encrypted") {
    if (!app.secure) {
      app.blocked = "这个文档库是加密的，但当前版本不带 SQLCipher，打不开它。";
      app.locked = true;
      app.view = "lock";
      return;
    }
    const ok = await unlockFromCredential();
    if (!ok) {
      // 这台电脑没记着密码（或记错了）：锁屏上输数据库密码
      app.locked = true;
      app.view = "lock";
      return;
    }
    await afterDbOpen();
    return;
  }

  // 明文库 / 还没建库：一律不进工作区，回到引导把库加密出来
  app.blocked = probe.dbState === "plain" ? "这个文档库还是明文，必须先加密才能继续使用。" : "";
  app.locked = false;
  app.dbReady = false;
  app.view = "welcome";
}

/** 打开已解锁的加密库并装载目录 / 附件 */
async function loadVault() {
  await api.initVault(app.settings.vaultPath);
  await refreshTree();
  app.stats = await api.vaultStats();
  app.attachments = await api.listAttachments();
  app.dbReady = true;
}

/**
 * 重新把目录 / 附件 / 统计装进界面。
 * 解锁、加密、解密、换密码之后都要走一遍：这些动作要么清空过界面状态，
 * 要么换掉了库文件，界面里那份旧列表不能接着用。
 */
export async function reloadVault() {
  // 密文库还没用数据库密码打开时，后端每条命令都会拒绝，别刷错误
  if (app.dbState === "encrypted" && !app.dbReady) return;
  try {
    await loadVault();
  } catch (e) {
    console.warn("reload vault failed", e);
    toast("打开文档库失败：" + String(e instanceof Error ? e.message : e));
  }
}

/** 数据库打开之后：装界面、读门锁，再决定停在锁屏还是进工作区 */
async function afterDbOpen() {
  try {
    await loadVault();
  } catch (e) {
    console.warn("open vault after db failed", e);
    toast("打开文档库失败：" + String(e));
  }
  await refreshSecurity();
  if (app.hasKey) {
    app.locked = true;
    app.view = "lock";
    return;
  }
  app.locked = false;
  app.view = "workspace";
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
}

function fileExists(path: string): boolean {
  const walk = (n: TreeNode | null): boolean => {
    if (!n) return false;
    if (!n.isDir && n.path === path) return true;
    return n.children.some(walk);
  };
  return walk(app.tree);
}

/* --------------------------- 引导 / 进入 / 锁定 --------------------------- */

/**
 * 克隆完一个已有仓库后，先把库里那份设置读回来。
 *
 * 设置文件（`.desktopdocs/desktopdocs.cfg`）跟着库一起进备份，所以快照里就带着上次的
 * 排序、外观、朗读、备份策略。以前克隆完直接沿用内存里的默认设置，一保存就把快照
 * 那份覆盖成默认——排序退回拼音序，配置也得重设一遍。这里改成：库里的为准，
 * 只保留必须由本机重新决定的几项（数据文件夹、引导是否走完）。
 */
export async function adoptVaultSettings(dir: string, patch: Partial<Settings> = {}) {
  const snap = await api.loadSettings().catch(() => null);
  if (!snap) return;
  app.settings = {
    ...snap,
    ...patch,
    vaultPath: dir,
    recentVaults: [dir, ...(snap.recentVaults ?? []).filter((v) => v !== dir)].slice(0, 5),
    onboarded: false,
  };
  app.settings.treeSortIndex = readIndexMap(app.settings.treeSortIndex);
  // 本机副本也换成库里的顺序，免得下次启动又被旧副本顶回去
  writeTreePref();
  applyTheme(app.settings.theme);
  applyAppearance();
}

/** 首次配置：先记住数据文件夹，再判断这个文件夹里的库是什么状态 */
export async function chooseOnboardVault(dir: string) {
  app.settings.vaultPath = dir;
  app.settings.recentVaults = [dir, ...app.settings.recentVaults.filter((v) => v !== dir)].slice(0, 5);
  // 走到这一步 Git 克隆已经结束，目标文件夹肯定不是空的：
  // 现在才建 documents / attachments / .desktopdocs 和设置文件，下一步加密数据库才有地方落库。
  await api.saveSettings(app.settings);
  await api.initVault(dir);
  dbPassword = null;
  // 换了文件夹：上一把库的「已打开」不能算数，等这里重新拿到钥匙再说
  app.dbReady = false;
  await refreshKeyState();
}

/** 数据库打开之后把库装进界面（加密构建用） */
export async function openVaultAfterDb() {
  await afterDbOpen();
}

/** 从设置里重新走一遍首次配置（不动数据，只重开引导） */
export async function restartOnboarding() {
  app.settings.onboarded = false;
  await api.saveSettings(app.settings);
  app.view = "welcome";
}

/** 首次配置收尾：落主题、标记已完成，再按库状态进工作区 / 锁屏 */
export async function completeOnboarding(theme: "light" | "dark", accessVerified = false) {
  app.settings.theme = theme;
  app.settings.onboarded = true;
  applyTheme(theme);
  await api.saveSettings(app.settings);

  // 配置走完把首页数据重新装一遍：不重装的话左侧是空的，还得手动点「重载数据」
  if (app.settings.vaultPath && (app.dbState !== "encrypted" || app.dbReady)) {
    try {
      await loadVault();
      await refreshSecurity();
      await refreshGit();
    } catch (e) {
      console.warn("onboarding load vault failed", e);
    }
  }

  // 刚才在引导里亲手输过访问密码（或刚设完），就不用再锁一次让人重输
  if (app.hasKey && !accessVerified) {
    app.locked = true;
    app.view = "lock";
    return;
  }
  app.locked = false;
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
  app.view = "workspace";
  toast("配置完成，可以开始写了");
}

/** 用访问密码进门（库此时已经打开） */
export async function unlockAccess(pwd: string): Promise<boolean> {
  const ok = await verifyAccess(pwd);
  if (!ok) return false;
  app.locked = false;
  app.view = "workspace";
  // 锁定时目录 / 附件 / 统计都被清空了，进门之后必须重新装一遍，
  // 否则左侧是空的（库本身没问题，只是界面没再问后端要一次）
  await reloadVault();
  if (app.settings.lastDoc && fileExists(app.settings.lastDoc)) {
    await openDoc(app.settings.lastDoc, false);
  }
  return true;
}

/** 已经用数据库密码证明过身份时，直接清掉访问密码入口 */
export async function clearAccessByDb() {
  await clearAccessPassword();
}

/** 锁定：只清后端连接与界面；数据库密码留在内存里，下次输访问密码就能重连 */
export async function lockNow() {
  // 没有访问密码就没有解锁的门：这种库不做「锁定」这个动作
  if (!app.hasKey) return;
  if (app.dbState === "encrypted") {
    await saveAll();
    // 有访问密码：后端只关连接、口令留在内存，解锁时读门锁才打得开库
    // 没有访问密码：口令一起丢掉，否则「锁定」点一下就能被静默重连，等于没锁
    await api.lockDb(!!app.hasKey).catch(() => {});
    app.dbReady = false;
    if (!app.hasKey) dbPassword = null;
  }
  app.tabs = [];
  app.active = "";
  app.selected = "";
  app.outline = [];
  app.tree = null;
  app.attachments = [];
  app.activeAttach = "";
  app.stats = { docs: 0, size: 0, attachments: 0, drafts: 0 };
  app.locked = true;
  app.view = "lock";
}

let idleTimer: number | undefined;
export function touchActivity() {
  window.clearTimeout(idleTimer);
  const mins = app.settings.autoLockMinutes;
  // 只有设了访问密码才有「锁」这回事：没密码的库不做空闲锁定
  if (!mins || !app.hasKey || app.locked) return;
  idleTimer = window.setTimeout(() => lockNow(), mins * 60 * 1000);
}
