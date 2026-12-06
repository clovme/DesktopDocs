import { invoke } from "@tauri-apps/api/core";
import type { ApiClient } from "../types";
import { isTauri } from "./base";
import { mem } from "./demo";

/* ---------- 接口连接 ---------- */

export async function listApiClients(): Promise<ApiClient[]> {
  if (!isTauri) return [...mem.clients];
  return invoke<ApiClient[]>("api_clients");
}

export async function newApiClient(name = ""): Promise<ApiClient> {
  if (!isTauri) {
    const now = Math.floor(Date.now() / 1000);
    const c: ApiClient = {
      id: Math.random().toString(16).slice(2, 14),
      token: `ddkey_${Math.random().toString(16).slice(2, 14)}${Math.random().toString(16).slice(2, 14)}`,
      name: name.trim() || "未命名连接",
      host: "",
      created: now,
      lastSeen: 0,
      imports: 0,
    };
    mem.clients.unshift(c);
    return c;
  }
  return invoke<ApiClient>("api_client_new", { name });
}

export async function renameApiClient(id: string, name: string): Promise<void> {
  if (!isTauri) {
    const c = mem.clients.find((x) => x.id === id);
    if (c) c.name = name.trim() || c.name;
    return;
  }
  await invoke("api_client_rename", { id, name });
}

export async function deleteApiClient(id: string): Promise<void> {
  if (!isTauri) {
    mem.clients = mem.clients.filter((x) => x.id !== id);
    return;
  }
  await invoke("api_client_delete", { id });
}

/** 本地接口服务的真实状态：开关、端口、基础地址 */
export interface ApiStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  base: string;
}

export async function apiStatus(): Promise<ApiStatus> {
  if (!isTauri) {
    return { enabled: false, running: false, port: 0, base: "" };
  }
  return invoke<ApiStatus>("api_status");
}
