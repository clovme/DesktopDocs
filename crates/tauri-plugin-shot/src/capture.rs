// 抓屏与冻结帧：只保留内存位图，不再编码 PNG、写临时目录或经过 WebView 解码。

use image::RgbaImage;

/// 一块显示器的冻结帧。坐标和尺寸都是 Windows 虚拟桌面里的物理像素。
pub struct CapturedMonitor {
    pub index: usize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub image: RgbaImage,
}

/// 抓取所有显示器。xcap 返回的 RGBA 图像直接交给原生覆盖层。
pub fn capture_all() -> Result<Vec<CapturedMonitor>, String> {
    let list = xcap::Monitor::all().map_err(|e| format!("枚举显示器失败：{e}"))?;
    if list.is_empty() {
        return Err("没找到可截图的显示器".into());
    }

    let mut out = Vec::with_capacity(list.len());
    for (i, m) in list.iter().enumerate() {
        let image = m
            .capture_image()
            .map_err(|e| format!("抓取屏幕 {} 失败：{e}", i + 1))?;
        let (width, height) = (image.width(), image.height());
        if width == 0 || height == 0 {
            return Err("抓到的画面是空的".into());
        }
        out.push(CapturedMonitor {
            index: i,
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            width,
            height,
            scale: m.scale_factor().map(|v| v as f64).unwrap_or(1.0),
            image,
        });
    }
    Ok(out)
}
