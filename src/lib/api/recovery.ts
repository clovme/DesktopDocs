import { invoke } from "@tauri-apps/api/core";
import type { RecoverySecret, RecoveryStatus } from "../types";
import { isTauri } from "./base";

const OFF: RecoveryStatus = { enabled: false, created: 0 };

/** 恢复密钥是否已经开启（不返回密钥本身） */
export async function recoveryStatus(): Promise<RecoveryStatus> {
  if (!isTauri) return OFF;
  return invoke<RecoveryStatus>("recovery_status");
}

/** 开启恢复密钥：验证当前数据库密码后生成，密钥只返回这一次 */
export async function recoveryEnable(password: string): Promise<RecoverySecret> {
  if (!isTauri) throw new Error("浏览器预览里不能生成恢复密钥");
  return invoke<RecoverySecret>("recovery_enable", { password });
}

/** 重新生成：旧密钥立刻作废 */
export async function recoveryRegenerate(password: string): Promise<RecoverySecret> {
  if (!isTauri) throw new Error("浏览器预览里不能生成恢复密钥");
  return invoke<RecoverySecret>("recovery_regenerate", { password });
}

/** 关闭恢复密钥 */
export async function recoveryDisable(password: string): Promise<void> {
  if (!isTauri) return;
  await invoke("recovery_disable", { password });
}

/** 忘记数据库密码：用恢复密钥解出旧密码、整库 rekey，并返回新的恢复密钥 */
export async function recoveryUnlock(key: string, newPassword: string): Promise<RecoverySecret> {
  if (!isTauri) throw new Error("浏览器预览里不能重置数据库密码");
  return invoke<RecoverySecret>("recovery_unlock", { key, newPassword });
}
