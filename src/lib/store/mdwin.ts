/**
 * 外部 Markdown：挑一个桌面上的 .md，交给后端另开一个独立的编辑窗口。
 * 主窗口只管发起，正文和保存在 md-* 那个窗口里，不碰当前打开的文档。
 */
import * as api from "../api";
import { toast } from "./base";

/** 打开桌面上的 .md（给了路径就直接开，没给就弹选择框） */
export async function openLocalMarkdown(path?: string) {
  if (!api.isTauri) {
    toast("浏览器演示态打不开本地文件");
    return;
  }
  let target = path ?? "";
  if (!target) {
    target = (await api.pickMarkdown().catch(() => null)) ?? "";
    if (!target) return;
  }
  try {
    await api.openMdWindow(target);
    toast("已在新窗口打开");
  } catch (e) {
    toast("打不开这个文件：" + String(e instanceof Error ? e.message : e));
  }
}
