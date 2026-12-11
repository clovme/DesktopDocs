use crate::tts;

/// 朗读前清洗 Markdown 并切片：返回纯文本片段，前端逐段合成。
#[tauri::command]
pub(crate) async fn tts_segments(text: String) -> Result<tts::TtsSegments, String> {
    tauri::async_runtime::spawn_blocking(move || tts::segments(&text))
        .await
        .map_err(|e| format!("语音任务异常：{e}"))?
}

/// 逐段合成：每段独立缓存、独立 mp3，播完一段接下一段。
#[tauri::command]
pub(crate) async fn tts_synthesize_piece(
    text: String,
    voice: String,
    rate: i32,
    limit_mb: u32,
) -> Result<tts::TtsAudio, String> {
    tauri::async_runtime::spawn_blocking(move || {
        tts::synthesize_piece(&text, &voice, rate, limit_mb)
    })
    .await
    .map_err(|e| format!("语音任务异常：{e}"))?
}

/// 语音缓存占用：只统计加密后的文件
#[tauri::command]
pub(crate) fn tts_cache_info() -> tts::TtsCacheStats {
    tts::cache_stats()
}

/// 清理语音缓存；返回清理前的大小
#[tauri::command]
pub(crate) fn tts_clear_cache() -> tts::TtsCacheStats {
    tts::clear_cache()
}

/// 按新的上限立刻裁剪一次
#[tauri::command]
pub(crate) fn tts_trim_cache(limit_mb: u32) -> tts::TtsCacheStats {
    tts::trim_cache(limit_mb)
}

/// 音色试听：返回 base64 音频，不落缓存。
#[tauri::command]
pub(crate) async fn tts_preview(
    text: String,
    voice: String,
    rate: i32,
) -> Result<tts::TtsPreview, String> {
    tauri::async_runtime::spawn_blocking(move || tts::preview(&text, &voice, rate))
        .await
        .map_err(|e| format!("语音任务异常：{e}"))?
}
