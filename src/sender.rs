use crate::capture::ScreenCapturer;
use crate::protocol::{FrameHeader, FramePacket};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::Mutex;
use tokio::task;

pub struct ScreenSender {
    capturer: ScreenCapturer,
    socket: UdpSocket,
    target_addr: SocketAddr,
    frame_number: usize,
    compression_quality: u8,
    target_width: u32,
    target_height: u32,
}

impl ScreenSender {
    pub async fn new(bind_addr: &str, target_addr: &str, quality: u8, width: u32, height: u32) -> io::Result<Self> {
        let socket = UdpSocket::bind(bind_addr).await?;
        let target_addr: SocketAddr = target_addr.parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

        // 创建capturer可能会失败，需要处理
        let capturer = ScreenCapturer::new()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("Failed to create capturer: {}", e)))?;
        Ok(Self {
            capturer,
            socket,
            target_addr,
            frame_number: 0,
            compression_quality: quality,
            target_width: width,
            target_height: height,
        })
    }

    // 添加定期资源清理
    async fn periodic_cleanup(&mut self) {
        // 每100帧强制清理一次资源
        if self.frame_number % 100 == 0 {
            // 让出时间片，允许系统回收资源
            tokio::task::yield_now().await;
        }
    }

    async fn send_frame_chunked(&mut self, frame_data: Vec<u8>) -> io::Result<()> {
        const MAX_CHUNK_SIZE: usize = 50000;

        let total_chunks = (frame_data.len() + MAX_CHUNK_SIZE - 1) / MAX_CHUNK_SIZE;

        for chunk_index in 0..total_chunks {
            let start = chunk_index * MAX_CHUNK_SIZE;
            let end = std::cmp::min((chunk_index + 1) * MAX_CHUNK_SIZE, frame_data.len());
            let chunk_data = &frame_data[start..end];

            let header = FrameHeader {
                frame_number: self.frame_number,
                timestamp: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as u64,
                width: self.target_width,
                height: self.target_height,
                total_size: frame_data.len() as u32,
                chunk_index: chunk_index as u16,
                total_chunks: total_chunks as u16,
                compression_quality: self.compression_quality,
            };

            let mut packet_data = header.serialize()?;
            packet_data.extend_from_slice(chunk_data);

            self.socket.send_to(&packet_data, self.target_addr).await?;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }

        Ok(())
    }

    pub async fn start_streaming(&mut self, target_fps: u32) -> io::Result<()> {
        let frame_interval = Duration::from_millis(1000 / target_fps as u64);
        let mut last_frame_time = Instant::now();
        let mut consecutive_errors = 0;
        const MAX_CONSECUTIVE_ERRORS: u32 = 10;

        loop {
            let capture_start = Instant::now();

            // 定期资源清理
            self.periodic_cleanup().await;

            let width = self.target_width;
            let height = self.target_height;
            let quality = self.compression_quality;

            let jpeg_result = self.capturer.capture_and_resize_fast(width, height, quality);
            match jpeg_result {
                Ok(jpeg_data) => {
                    consecutive_errors = 0; // 重置错误计数

                    if let Err(e) = self.send_frame_chunked(jpeg_data).await {
                        eprintln!("发送帧失败: {}", e);
                    }

                    self.frame_number += 1;
                    let total_duration = capture_start.elapsed();
                    println!("帧 {} 总耗时: {:?}", self.frame_number, total_duration);

                    // 控制帧率
                    let elapsed = last_frame_time.elapsed();
                    if elapsed < frame_interval {
                        tokio::time::sleep(frame_interval - elapsed).await;
                    }
                    last_frame_time = Instant::now();
                }
                Err(e) => {
                    consecutive_errors += 1;
                    eprintln!("执行捕获任务时出错 (错误 #{}/{}): {}", consecutive_errors, MAX_CONSECUTIVE_ERRORS, e);

                    if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                        eprintln!("连续错误过多，程序退出");
                        return Err(io::Error::new(io::ErrorKind::Other, e));
                    }

                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
    }
}