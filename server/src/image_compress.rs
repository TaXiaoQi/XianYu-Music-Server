//! 图片压缩单点：Lanczos3 精确缩放 → RGB8 → 指定质量 JPEG 编码。
//!
//! 此前 upload / social / theme / wallpaper / admin/feedback 五处各持一份
//! 同构实现（逐字符一致，仅调用参数 max_w / quality 不同），收敛到本模块。
//! 行为零变化：缩放维度公式 `(max_w, (h * max_w / w).max(1))`、过滤器与
//! 编码路径保持逐字节等价；各调用点的失败分支语义不变（解码失败返回 None）。

/// 解码 `bytes` 并按宽度上限 `max_w`（仅缩放、不放大）重采样后编码为 JPEG。
/// 返回 JPEG 字节流；解码或编码失败返回 None。`quality` 范围 1-100
///（原实现为 `quality as u8` 直传编码器，本函数保持一致）。
pub(crate) fn compress_jpeg(bytes: &[u8], max_w: u32, quality: u32) -> Option<Vec<u8>> {
    use image::GenericImageView;
    let img = image::load_from_memory(bytes).ok()?;
    let (w, h) = img.dimensions();
    let (nw, nh) = if w > max_w {
        (max_w, (h * max_w / w).max(1))
    } else {
        (w, h)
    };
    let resized = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3);
    let rgb = resized.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality as u8)
        .encode(&rgb, nw, nh, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// 将压缩产物写入目标文件（原五处「File::create + BufWriter」落盘段收敛）。
/// 创建/写入失败返回 false，与原实现的失败语义一致。
pub(crate) fn write_jpeg_file(encoded: &[u8], target: &std::path::Path) -> bool {
    use std::io::Write;
    let file = match std::fs::File::create(target) {
        Ok(f) => f,
        Err(_) => return false,
    };
    std::io::BufWriter::new(file).write_all(encoded).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;
    use image::ImageEncoder;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        }));
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(img.as_rgb8().unwrap().as_raw(), w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    #[test]
    fn compresses_downscale_only() {
        let png = sample_png(2000, 1000);
        let jpeg = compress_jpeg(&png, 800, 82).expect("压缩成功");
        assert!(jpeg.len() > 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8, "产物必须是 JPEG");
        let dims = image::load_from_memory(&jpeg).unwrap().dimensions();
        assert_eq!(dims, (800, 400));
        // 小图不放大：保持原始尺寸
        let small = sample_png(300, 150);
        let kept = compress_jpeg(&small, 800, 82).unwrap();
        assert_eq!(image::load_from_memory(&kept).unwrap().dimensions(), (300, 150));
    }

    #[test]
    fn invalid_input_returns_none() {
        assert!(compress_jpeg(b"not an image", 800, 82).is_none());
    }

    #[test]
    fn write_file_round_trip() {
        let jpeg = compress_jpeg(&sample_png(100, 100), 50, 72).unwrap();
        let dir = std::env::temp_dir().join("server_image_compress_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.jpg");
        assert!(write_jpeg_file(&jpeg, &path));
        assert_eq!(std::fs::read(&path).unwrap(), jpeg);
        let _ = std::fs::remove_file(&path);
    }
}
