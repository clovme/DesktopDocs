import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./base";

/** 朗读前清洗 Markdown 并切片：返回纯文本片段 */
export async function ttsSegments(
  text: string,
): Promise<{ segments: string[]; chars: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_segments", { text });
}

/** 朗读：逐段合成，返回解密后的 base64 mp3；磁盘上只保存密文 */
export async function ttsSynthesizePiece(
  text: string,
  voice: string,
  rate: number,
  limitMb: number,
): Promise<{ audio: string; chars: number; cached: boolean; playbackRate: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_synthesize_piece", { text, voice, rate, limitMb });
}

/** 语音缓存占用（只统计加密文件） */
export async function ttsCacheInfo(): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_cache_info");
}

/** 清理语音缓存，返回清理前的大小 */
export async function ttsClearCache(): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_clear_cache");
}

/** 按新上限立刻裁剪缓存 */
export async function ttsTrimCache(limitMb: number): Promise<{ bytes: number; files: number }> {
  if (!isTauri) return { bytes: 0, files: 0 };
  return invoke("tts_trim_cache", { limitMb });
}

/** 音色试听：返回 base64 编码的 mp3，以及播放器还需要补的倍率 */
export async function ttsPreview(
  text: string,
  voice: string,
  rate: number,
): Promise<{ audio: string; playbackRate: number }> {
  if (!isTauri) throw new Error("浏览器预览里没有语音合成");
  return invoke("tts_preview", { text, voice, rate });
}
