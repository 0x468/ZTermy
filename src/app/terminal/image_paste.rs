use std::io::Cursor;

use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::*;
use image::{DynamicImage, ImageDecoder, ImageReader};
use tokio::sync::oneshot;
use ztermy::ssh::clipboard;

use super::{Command, TermMode, Terminal};

pub(in crate::app) struct ImagePasteChanged;
impl EventEmitter<ImagePasteChanged> for Terminal {}

pub(in crate::app) enum PasteProgress {
    Uploading {
        _stop: oneshot::Sender<()>,
        _wait: Task<()>,
    },
    Failed(String),
}

impl Terminal {
    pub(in crate::app) fn image_paste_status(&self) -> Option<&PasteProgress> {
        self.paste_progress.as_ref()
    }

    pub(in crate::app) fn cancel_image_paste(&mut self, cx: &mut Context<Self>) {
        if self.paste_progress.take().is_some() {
            cx.emit(ImagePasteChanged);
        }
    }

    pub(super) fn paste_clipboard(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            let payload = self.screen.paste(&text);
            if self.screen.term.mode().contains(TermMode::BRACKETED_PASTE) {
                self.send(payload.into_bytes(), cx);
            } else {
                self.send_as(payload, Command::Paste, cx);
            }
        } else if let Some(image) = clipboard_image(item) {
            self.paste_image(image, cx);
        }
    }

    pub(super) fn paste_image(&mut self, image: Image, cx: &mut Context<Self>) {
        let Some(remote) = &self.remote else {
            return;
        };
        if self.input.is_closed()
            || matches!(self.paste_progress, Some(PasteProgress::Uploading { .. }))
        {
            return;
        }
        let connection = remote.connection.clone();
        let (stop, mut cancel) = oneshot::channel();
        let job = remote.runtime.spawn(async move {
            let png = tokio::select! {
                biased;
                _ = &mut cancel => bail!("图片粘贴已取消"),
                bytes = tokio::task::spawn_blocking(move || clipboard_png(image)) => bytes??,
            };
            let sftp = tokio::select! {
                biased;
                _ = &mut cancel => bail!("图片粘贴已取消"),
                sftp = connection.files() => sftp?,
            };
            clipboard::upload(sftp, &png, cancel).await
        });
        let wait = cx.spawn(async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update(cx, |term, cx| match result {
                Ok(file) => {
                    let path = shell_path(&file.path);
                    if term.send(term.screen.paste(&path).into_bytes(), cx) {
                        file.pasted();
                    }
                }
                Err(error) => {
                    term.paste_progress =
                        Some(PasteProgress::Failed(format!("图片粘贴失败 · {error:#}")));
                    cx.emit(ImagePasteChanged);
                }
            });
        });
        self.paste_progress = Some(PasteProgress::Uploading {
            _stop: stop,
            _wait: wait,
        });
        cx.emit(ImagePasteChanged);
    }
}

pub(super) fn clipboard_image(item: ClipboardItem) -> Option<Image> {
    item.into_entries().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    })
}

fn shell_path(path: &str) -> String {
    if path
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
    {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

fn clipboard_png(image: Image) -> Result<Vec<u8>> {
    const MAX_BYTES: usize = 128 * 1024 * 1024;
    let format = match image.format {
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::Webp => image::ImageFormat::WebP,
        _ => bail!("请选择位图或复制屏幕截图"),
    };
    ensure!(image.bytes.len() <= MAX_BYTES, "剪贴板图片超过 128 MiB");
    let mut reader = ImageReader::with_format(Cursor::new(&image.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_BYTES as u64);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法读取剪贴板图片")?;
    let (width, height) = decoder.dimensions();
    ensure!(
        u64::from(width) * u64::from(height) <= 32 * 1024 * 1024
            && decoder.total_bytes() <= MAX_BYTES as u64,
        "图片尺寸超过 32 兆像素或解码超过 128 MiB"
    );
    if format == image::ImageFormat::Png {
        drop(decoder);
        return Ok(image.bytes);
    }
    let orientation = decoder.orientation()?;
    let mut pixels = DynamicImage::from_decoder(decoder)?;
    pixels.apply_orientation(orientation);
    let mut png = Cursor::new(Vec::new());
    pixels.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{clipboard_png, shell_path};
    use gpui_kit::{Image, ImageFormat};
    use image::{Rgb, RgbImage};
    use std::io::Cursor;

    #[test]
    fn windows_bitmap_pixels_survive_png_staging_and_png_is_not_reencoded() {
        let pixels = RgbImage::from_fn(3, 2, |x, y| Rgb([x as u8 * 70, y as u8 * 180, 21]));
        let mut bmp = Cursor::new(Vec::new());
        pixels.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let png = clipboard_png(Image::from_bytes(ImageFormat::Bmp, bmp.into_inner())).unwrap();
        assert_eq!(
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .unwrap()
                .to_rgb8(),
            pixels
        );
        assert_eq!(
            clipboard_png(Image::from_bytes(ImageFormat::Png, png.clone())).unwrap(),
            png
        );
    }

    #[test]
    fn a_remote_home_with_spaces_or_shell_syntax_remains_one_literal_path() {
        assert_eq!(
            shell_path("/home/test/.ztermy-paste/clip.png"),
            "/home/test/.ztermy-paste/clip.png"
        );
        assert_eq!(
            shell_path("/home/O'Brien $work/clip.png"),
            "'/home/O'\\''Brien $work/clip.png'"
        );
    }
}
