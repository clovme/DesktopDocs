import { invoke } from "@tauri-apps/api/core";
import type { Security } from "../types";
import { isTauri } from "./base";
import { mem } from "./demo";

/** 用数据库密码打开库（明文库会在这一步被就地加密成密文库） */
export async function unlockDb(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("unlock_db", { password });
}

/** 只校验数据库密码，不进内存 */
export async function verifyDbPassword(password: string): Promise<boolean> {
  if (!isTauri) return true;
  return invoke<boolean>("verify_db_password", { password });
}

/** 明文库 → 密文库 */
export async function encryptDb(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("encrypt_db", { password });
}

/** 密文库换密码（rekey）；返回旧恢复密钥是否因此失效 */
export async function changeDbPassword(oldPwd: string, newPwd: string): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("change_db_password", { old: oldPwd, new: newPwd });
}

export async function lockDb(keepKey = false): Promise<void> {
  if (!isTauri) return;
  await invoke("lock_db", { keepKey });
}

/* --------------------------- Windows 凭据（记住数据库密码） --------------------------- */

export async function credGet(): Promise<string | null> {
  if (!isTauri) return null;
  return invoke<string | null>("cred_get");
}

export async function credSet(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("cred_set", { password });
}

export async function credClear(): Promise<void> {
  if (!isTauri) return;
  await invoke("cred_clear");
}

/* --------------------------- 门锁（访问密码 / 密保，存库内） --------------------------- */

export async function securityGet(): Promise<Security | null> {
  if (!isTauri) return mem.sec;
  return invoke<Security | null>("security_get");
}

export async function securitySet(s: Security): Promise<void> {
  if (!isTauri) {
    mem.sec = s;
    return;
  }
  await invoke("security_set", { security: s });
}
