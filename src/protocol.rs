use serde::{Deserialize, Serialize};
use byteorder::{BigEndian, ReadBytesExt, WriteBytesExt};
use std::io::{self, Read, Write};

#[derive(Debug, Serialize, Deserialize)]
pub struct FrameHeader {
    pub frame_number: usize,
    pub timestamp: u64,
    pub width: u32,
    pub height: u32,
    pub total_size: u32,
    pub chunk_index: u16,
    pub total_chunks: u16,
    pub compression_quality: u8,
}

impl FrameHeader {
    pub fn serialize(&self) -> io::Result<Vec<u8>> {
        let json = serde_json::to_string(self)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
        let mut data = Vec::new();
        data.write_u32::<BigEndian>(json.len() as u32)?;
        data.extend_from_slice(json.as_bytes());
        Ok(data)
    }

    pub fn deserialize<R: Read>(reader: &mut R) -> io::Result<Self> {
        let len = reader.read_u32::<BigEndian>()?;
        let mut json_buf = vec![0u8; len as usize];
        reader.read_exact(&mut json_buf)?;

        let header: FrameHeader = serde_json::from_slice(&json_buf)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;

        Ok(header)
    }
}

#[derive(Debug)]
pub struct FramePacket {
    pub header: FrameHeader,
    pub data: Vec<u8>,
}

impl FramePacket {
    pub fn new(frame_number: usize, data: Vec<u8>, quality: u8) -> Self {
        let header = FrameHeader {
            frame_number,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64,
            width: 0, // 在实际使用中设置
            height: 0, // 在实际使用中设置
            total_size: 0,
            chunk_index: 0,
            compression_quality: quality,
            total_chunks: 0,
        };

        Self { header, data }
    }

    pub fn serialize(&self) -> io::Result<Vec<u8>> {
        let mut result = Vec::new();

        // 序列化头部
        let header_data = self.header.serialize()?;
        result.extend_from_slice(&header_data);

        // 添加数据
        result.extend_from_slice(&self.data);

        Ok(result)
    }

    pub fn deserialize<R: Read>(reader: &mut R) -> io::Result<Self> {
        let header = FrameHeader::deserialize(reader)?;

        let mut data = vec![0u8; header.total_size as usize];
        reader.read_exact(&mut data)?;

        Ok(Self { header, data })
    }
}