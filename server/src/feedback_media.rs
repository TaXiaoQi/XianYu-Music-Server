//! 反馈附件统一落盘：客户端提交（submit_feedback）与后台新建/完成反馈共用同一套口径。
//!
//! 按内容 magic 分流：
//! - MP4（magic 校验）≤16MB 原样落盘（重编码会破坏封装）
//! - GIF ≤8MB 原样落盘（重编码会杀动画）
//! - 其他可解码图片 ≤8MB 重编码压成 JPEG
//!
//! 所有附件当前端以 data URL 形式提交，这里统一处理 base64 解码与大小限制。

pub(crate) const MAX_FEEDBACK_ATTACHMENTS: usize = 6;
const MAX_FEEDBACK_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_FEEDBACK_VIDEO_BYTES: usize = 16 * 1024 * 1024;
// data-url 字符数预检上限：16MB 视频 base64 后约 22.4MB，留出余量
const MAX_FEEDBACK_DATA_URL_CHARS: usize = 24 * 1024 * 1024;
// 单次反馈请求体上限：6 个 16MB 视频 base64 后约 128MB，再留 JSON 与边界余量
pub(crate) const MAX_FEEDBACK_BODY_BYTES: usize = 160 * 1024 * 1024;

fn feedback_media_dir() -> std::path::PathBuf {
    std::path::Path::new("uploads").join("feedback")
}

fn data_url_to_bytes(data_url: &str) -> Option<Vec<u8>> {
    let raw = data_url.split_once(',').map(|(_, v)| v).unwrap_or(data_url);
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(raw).ok()
}

fn compress_and_save_feedback_image(
    bytes: &[u8],
    name: &str,
    max_w: u32,
    quality: u32,
) -> Option<String> {
    let encoded = crate::image_compress::compress_jpeg(bytes, max_w, quality)?;
    let dir = feedback_media_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let path = dir.join(name);
    if !crate::image_compress::write_jpeg_file(&encoded, &path) {
        return None;
    }
    Some(format!("/uploads/feedback/{}", name))
}

fn save_raw_feedback_file(bytes: &[u8], name: &str) -> Option<String> {
    let dir = feedback_media_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    if std::fs::write(dir.join(name), bytes).is_err() {
        return None;
    }
    Some(format!("/uploads/feedback/{}", name))
}

/// 保存单个附件 data URL，返回相对 URL（`/uploads/feedback/<stem>.<ext>`）。
/// 校验失败（空内容、超限、非图片/MP4）返回 None，由调用方跳过该附件。
pub(crate) fn save_feedback_attachment(data_url: &str, stem: &str) -> Option<String> {
    if data_url.is_empty() || data_url.len() > MAX_FEEDBACK_DATA_URL_CHARS {
        return None;
    }
    let bytes = data_url_to_bytes(data_url)?;
    if bytes.is_empty() {
        return None;
    }
    if crate::admin::wallpaper::is_mp4(&bytes) {
        if bytes.len() > MAX_FEEDBACK_VIDEO_BYTES {
            return None;
        }
        save_raw_feedback_file(&bytes, &format!("{}.mp4", stem))
    } else if matches!(image::guess_format(&bytes), Ok(image::ImageFormat::Gif)) {
        if bytes.len() > MAX_FEEDBACK_IMAGE_BYTES {
            return None;
        }
        save_raw_feedback_file(&bytes, &format!("{}.gif", stem))
    } else if bytes.len() <= MAX_FEEDBACK_IMAGE_BYTES {
        compress_and_save_feedback_image(&bytes, &format!("{}.jpg", stem), 1600, 82)
    } else {
        None
    }
}

/// 生成带随机段的文件名 stem，避免 /uploads 公开目录下可预测枚举。
pub(crate) fn feedback_stem(prefix: &str, ts: u128, index: usize) -> String {
    format!(
        "{}_{}_{}_{}",
        prefix,
        ts,
        index,
        crate::handlers::helpers::random_hex(6)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_url_empty_or_invalid_rejected() {
        assert!(save_feedback_attachment("", "x").is_none());
        assert!(save_feedback_attachment("data:image/png;base64,!!!not-base64!!!", "x").is_none());
    }

    #[test]
    fn stem_has_random_suffix() {
        let a = feedback_stem("feedback", 123, 0);
        let b = feedback_stem("feedback", 123, 0);
        assert!(a.starts_with("feedback_123_0_"));
        assert_eq!(a.len(), "feedback_123_0_".len() + 12);
        assert_ne!(a, b);
    }
}
