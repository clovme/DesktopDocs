import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./base";

export async function draftSave(path: string, content: string): Promise<void> {
  if (!isTauri) return;
  await invoke("draft_save", { path, content });
}

export async function draftGet(path: string): Promise<{ content: string; updated: number } | null> {
  if (!isTauri) return null;
  return invoke<{ content: string; updated: number } | null>("draft_get", { path });
}

export async function draftClear(path: string): Promise<void> {
  if (!isTauri) return;
  await invoke("draft_clear", { path });
}
