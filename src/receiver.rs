use crate::protocol::FrameHeader;
use image::GenericImageView;
use minifb::{Window, WindowOptions};
use scrap::{Capturer, Display};
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::UdpSocket;

pub struct ScreenReceiver {
    socket: UdpSocket,
    frame_count: u32,
    last_frame_time: Option<std::time::Instant>,
    chunk_buffers: HashMap<usize, Vec<Option<Vec<u8>>>>,
    frame_sizes: HashMap<usize, u32>,
    window: Option<Window>,
    window_width: usize,
    window_height: usize,
    image_width: usize,
    image_height: usize,
}

impl ScreenReceiver {
    pub async fn new(bind_addr: &str) -> io::Result<Self> {
        let socket = UdpSocket::bind(bind_addr).await?;

        println!("监听地址: {}", bind_addr);
        let display = Display::primary().expect("Couldn't find primary display.");
        let capturer = Capturer::new(display).expect("Couldn't begin capture.");

        Ok(Self {
            socket,
            frame_count: 0,
            last_frame_time: None,
            chunk_buffers: HashMap::new(),
            frame_sizes: HashMap::new(),
            window: None,
            window_width: capturer.width(),
            window_height: capturer.height(),
            image_width: 1920,
            image_height: 1080,
        })
    }

    // 修改为轮询方式，而不是阻塞接收
    pub async fn run(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 65536];

        println!("开始接收屏幕共享数据...");

        loop {
            // 尝试接收数据（非阻塞）
            match self.socket.try_recv_from(&mut buf) {
                Ok((size, src_addr)) => {
                    println!("收到数据包: {} 字节, 来自 {}", size, src_addr);
                    self.handle_packet(&buf[..size], src_addr).await?;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    // 没有数据可读，继续执行
                }
                Err(e) => {
                    eprintln!("接收错误: {}", e);
                }
            }

            // 更新窗口并检查是否关闭
            if let Some(window) = &mut self.window {
                if !window.is_open() {
                    println!("窗口已关闭，退出接收循环");
                    break;
                }
                window.update(); // 更新窗口事件
            }

            // 短暂休眠以避免占用过多CPU
            tokio::time::sleep(Duration::from_millis(1)).await;
        }

        Ok(())
    }

    // 或者使用定时轮询的方式
    pub async fn run_with_interval(&mut self) -> io::Result<()> {
        let mut interval = tokio::time::interval(Duration::from_millis(16)); // ~60fps
        let mut buf = [0u8; 65536];

        println!("开始接收屏幕共享数据...");

        loop {
            tokio::select! {
                _ = interval.tick() => {
                    // 处理所有待接收的数据包
                    while let Ok((size, src_addr)) = self.socket.try_recv_from(&mut buf) {
                        println!("收到数据包: {} 字节, 来自 {}", size, src_addr);
                        if let Err(e) = self.handle_packet(&buf[..size], src_addr).await {
                            eprintln!("处理数据包错误: {}", e);
                        }
                    }

                     // 更新窗口状态
                let should_close_window = if let Some(window) = &mut self.window {
                    let is_open = window.is_open();
                    window.update();
                    !is_open
                } else {
                    false
                };

                if should_close_window {
                    self.window = None;
                    println!("窗口已关闭");
                }
                }
            }
        }

        Ok(())
    }

    // 原有的 handle_packet, handle_chunked_frame, handle_complete_frame 方法保持不变
    async fn handle_packet(&mut self, data: &[u8], src_addr: SocketAddr) -> io::Result<()> {
        // ... 保持原有实现不变
        let mut cursor = io::Cursor::new(data);

        match FrameHeader::deserialize(&mut cursor) {
            Ok(header) => {
                let packet_data = &data[cursor.position() as usize..];

                if header.total_chunks > 1 {
                    self.handle_chunked_frame(header, packet_data, src_addr).await?;
                } else {
                    self.handle_complete_frame(packet_data.to_vec(), src_addr).await?;
                }
            }
            Err(e) => {
                eprintln!("解析数据包错误: {}", e);
            }
        }

        Ok(())
    }

    async fn handle_chunked_frame(&mut self, header: FrameHeader, chunk_data: &[u8], src_addr: SocketAddr) -> io::Result<()> {
        // ... 保持原有实现不变
        let frame_number = header.frame_number;

        if !self.chunk_buffers.contains_key(&frame_number) {
            let mut chunks = Vec::new();
            chunks.resize(header.total_chunks as usize, None);
            self.chunk_buffers.insert(frame_number, chunks);
            self.frame_sizes.insert(frame_number, header.total_size);
        }

        if let Some(chunks) = self.chunk_buffers.get_mut(&frame_number) {
            if (header.chunk_index as usize) < chunks.len() {
                chunks[header.chunk_index as usize] = Some(chunk_data.to_vec());
            }

            let all_received = chunks.iter().all(|chunk| chunk.is_some());

            if all_received {
                let mut frame_data = Vec::new();
                for chunk in chunks {
                    if let Some(data) = chunk {
                        frame_data.extend_from_slice(data);
                    }
                }

                if let Some(&expected_size) = self.frame_sizes.get(&frame_number) {
                    if frame_data.len() == expected_size as usize {
                        self.handle_complete_frame(frame_data, src_addr).await?;
                    } else {
                        eprintln!("帧 {} 数据大小不匹配: 期望 {}, 实际 {}",
                                  frame_number, expected_size, frame_data.len());
                    }
                }

                self.chunk_buffers.remove(&frame_number);
                self.frame_sizes.remove(&frame_number);
            }
        }

        Ok(())
    }

    async fn handle_complete_frame(&mut self, frame_data: Vec<u8>, src_addr: SocketAddr) -> io::Result<()> {
        // ... 保持原有实现不变
        let now = std::time::Instant::now();
        let fps = if let Some(last_time) = self.last_frame_time {
            let delta = now.duration_since(last_time);
            if delta.as_secs_f64() > 0.0 {
                1.0 / delta.as_secs_f64()
            } else {
                0.0
            }
        } else {
            0.0
        };
        self.last_frame_time = Some(now);

        println!("从 {} 收到完整帧: 大小={}字节, 估算FPS={:.1}",
                 src_addr, frame_data.len(), fps);

        self.display_frame(&frame_data).await?;

        Ok(())
    }

    async fn display_frame(&mut self, jpeg_data: &[u8]) -> io::Result<()> {
        // ... 保持原有实现不变，但移除窗口关闭检查
        let img = match image::load_from_memory(jpeg_data) {
            Ok(img) => img,
            Err(e) => {
                eprintln!("JPEG 解码错误: {}", e);
                return Ok(());
            }
        };

        let (orig_width, orig_height) = img.dimensions();
        let (target_width, target_height) = self.calculate_scaled_dimensions(orig_width, orig_height);

        let scaled_img = img.resize(target_width, target_height, image::imageops::FilterType::Lanczos3);
        let rgb_img = scaled_img.to_rgb8();
        let (width, height) = rgb_img.dimensions();

        if width as usize != self.window_width || height as usize != self.window_height {
            self.window_width = width as usize;
            self.window_height = height as usize;
            self.window = None;
        }

        if self.window.is_none() {
            let window = Window::new(
                "屏幕共享 - 接收端",
                self.window_width,
                self.window_height,
                WindowOptions::default(),
            ).map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

            self.window = Some(window);
        }

        let buffer: Vec<u32> = rgb_img.pixels()
            .map(|p| {
                let r = p[0] as u32;
                let g = p[1] as u32;
                let b = p[2] as u32;
                (r << 16) | (g << 8) | b
            })
            .collect();

        if let Some(window) = &mut self.window {
            // 注意：这里不再检查窗口是否关闭，因为主循环会处理
            window.update_with_buffer(&buffer, self.window_width, self.window_height)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        }

        Ok(())
    }

    fn calculate_scaled_dimensions(&self, orig_width: u32, orig_height: u32) -> (u32, u32) {
        // ... 保持原有实现不变
        let screen_width = 1920;
        let screen_height = 1080;

        let max_width = (screen_width as f32 * 0.8) as u32;
        let max_height = (screen_height as f32 * 0.8) as u32;

        let width_ratio = max_width as f32 / orig_width as f32;
        let height_ratio = max_height as f32 / orig_height as f32;
        let scale = width_ratio.min(height_ratio).min(1.0);

        (
            (orig_width as f32 * scale) as u32,
            (orig_height as f32 * scale) as u32
        )
    }
}