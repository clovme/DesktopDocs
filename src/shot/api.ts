// 截图覆盖层与后端之间的窄接口：只这几个命令，别的都不碰
import { invoke } from "@tauri-apps/api/core";

export interface ShotMonitor {
  index: number;
  /** 这块屏在虚拟桌面里的左上角（物理像素） */
  x: number;
  y: number;
  width: number;
  height: number;
  scale: number;
  url: string;
}

export interface ShotRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ShotPage {
  mode: "region" | "full";
  monitor: number;
  monitors: ShotMonitor[];
  preselect: ShotRect | null;
  defaultAction: string;
}

export interface ShotHit {
  x: number;
  y: number;
  w: number;
  h: number;
  title: string;
}

export interface ShotDone {
  action: string;
  path: string | null;
}

export const shotInfo = (label: string) => invoke<ShotPage>("shot_info", { label });

export const shotReady = (label: string) => invoke<void>("shot_ready", { label });

export const shotWindowAt = (x: number, y: number) =>
  invoke<ShotHit | null>("shot_window_at", { x, y });

export const shotCommit = (
  png: string,
  action: "copy" | "save" | "insert",
  dest?: string | null,
  name?: string | null,
) => invoke<ShotDone>("shot_commit", { png, action, dest: dest ?? null, name: name ?? null });

export const shotCancel = () => invoke<void>("shot_cancel");