use image::{ImageBuffer, ImageFormat, Rgba};
use scrap::{Capturer, Display};
use std::io;
use std::sync::{Arc, Mutex};

pub struct ScreenCapturer {
    inner: Arc<Mutex<ScreenCapturerInner>>,
}


struct ScreenCapturerInner {
    capturer: Option<Capturer>,
    width: u32,
    height: u32,
    initialized: bool,
}

impl ScreenCapturer {
    pub fn new() -> io::Result<Self> {
        let inner = ScreenCapturerInner::new()?;
        Ok(Self {
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    pub fn capture_screen(&self) -> io::Result<(Vec<u8>, u32, u32)> {
        let mut inner = self.inner.lock().unwrap();
        inner.capture_screen()
    }

    pub fn capture_and_resize_fast(&self, target_width: u32, target_height: u32, quality: u8) -> io::Result<Vec<u8>> {
        let mut inner = self.inner.lock().unwrap();
        inner.capture_and_resize_fast(target_width, target_height, quality)
    }
}

impl ScreenCapturerInner {
    fn new() -> io::Result<Self> {
        let display = Display::primary()?;
        let capturer = Capturer::new(display)?;
        let (width, height) = (capturer.width() as u32, capturer.height() as u32);

        Ok(Self {
            capturer: Some(capturer),
            width,
            height,
            initialized: true,
        })
    }

    fn ensure_initialized(&mut self) -> io::Result<()> {
        if !self.initialized || self.capturer.is_none() {
            self.reinitialize()?;
        }
        Ok(())
    }

    fn capture_screen(&mut self) -> io::Result<(Vec<u8>, u32, u32)> {
        self.ensure_initialized()?;

        let (w, h) = {
            let capturer = self.capturer.as_ref().unwrap();
            (capturer.width(), capturer.height())
        };

        // 限制重试次数，避免无限循环
        let max_retries = 5;
        let mut retries = 0;

        loop {
            let frame_result = {
                let capturer = self.capturer.as_mut().unwrap();
                capturer.frame()
            };

            match frame_result {
                Ok(buffer) => {
                    let mut bitflipped = Vec::with_capacity(w * h * 4);
                    let stride = buffer.len() / h;

                    for y in 0..h {
                        for x in 0..w {
                            let i = stride * y + 4 * x;
                            bitflipped.extend_from_slice(&[
                                buffer[i + 2], // R
                                buffer[i + 1], // G
                                buffer[i],     // B
                                255,           // A
                            ]);
                        }
                    }

                    return Ok((bitflipped, w as u32, h as u32));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    // std::thread::sleep(std::time::Duration::from_millis(16));
                    // continue;
                }
                Err(error) => {
                    // 发生错误时，尝试重新初始化capturer
                    eprintln!("捕获错误: {}, 尝试重新初始化capturer", error);
                    self.reinitialize()?; // 此处不会再冲突
                    retries += 1;
                    if retries >= max_retries {
                        return Err(error);
                    }
                    // continue;
                }
            }
        }
    }

    fn capture_and_resize_fast(&mut self, target_width: u32, target_height: u32, quality: u8) -> io::Result<Vec<u8>> {
        let (img_data, orig_width, orig_height) = self.capture_screen()?;

        // 如果尺寸相同，直接压缩
        if target_width == orig_width && target_height == orig_height {
            let mut jpeg_data = Vec::new();
            let img = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_vec(orig_width, orig_height, img_data)
                .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "Failed to create image buffer"))?;

            let dynamic_img = image::DynamicImage::ImageRgba8(img);
            dynamic_img.write_to(&mut std::io::Cursor::new(&mut jpeg_data), ImageFormat::Jpeg)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

            return Ok(jpeg_data);
        }

        // 手动实现简单的缩放（更快）
        let scaled_data = self.manual_resize(&img_data, orig_width, orig_height, target_width, target_height);

        let mut jpeg_data = Vec::new();
        let img = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_vec(target_width, target_height, scaled_data)
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "Failed to create scaled image buffer"))?;

        let dynamic_img = image::DynamicImage::ImageRgba8(img);
        dynamic_img.write_to(&mut std::io::Cursor::new(&mut jpeg_data), ImageFormat::Jpeg)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        Ok(jpeg_data)
    }

    fn manual_resize(&self, data: &[u8], src_width: u32, src_height: u32, dst_width: u32, dst_height: u32) -> Vec<u8> {
        let mut result = Vec::with_capacity((dst_width * dst_height * 4) as usize);

        let x_ratio = src_width as f32 / dst_width as f32;
        let y_ratio = src_height as f32 / dst_height as f32;

        for y in 0..dst_height {
            let src_y = (y as f32 * y_ratio) as u32;
            let src_y = src_y.min(src_height - 1);

            for x in 0..dst_width {
                let src_x = (x as f32 * x_ratio) as u32;
                let src_x = src_x.min(src_width - 1);

                let src_index = ((src_y * src_width + src_x) * 4) as usize;

                // 复制 RGBA 像素
                if src_index + 3 < data.len() {
                    result.push(data[src_index]);     // R
                    result.push(data[src_index + 1]); // G
                    result.push(data[src_index + 2]); // B
                    result.push(data[src_index + 3]); // A
                } else {
                    // 边界情况，填充黑色
                    result.extend_from_slice(&[0, 0, 0, 255]);
                }
            }
        }

        result
    }

    fn reinitialize(&mut self) -> io::Result<()> {
        // 先释放现有资源
        self.capturer = None;
        self.initialized = false;

        // 短暂休眠让系统回收资源
        std::thread::sleep(std::time::Duration::from_millis(100));

        // 重新初始化
        let display = Display::primary()?;
        let capturer = Capturer::new(display)?;
        let (width, height) = (capturer.width() as u32, capturer.height() as u32);

        self.capturer = Some(capturer);
        self.width = width;
        self.height = height;
        self.initialized = true;

        println!("Capturer重新初始化成功");
        Ok(())
    }
}

impl Drop for ScreenCapturerInner {
    fn drop(&mut self) {
        // 确保资源被释放
        self.capturer = None;
        self.initialized = false;
    }
}