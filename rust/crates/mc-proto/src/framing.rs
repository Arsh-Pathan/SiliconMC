use crate::{AesCfb8, PacketReader, PacketWriter, ProtoError};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use std::io::{Read, Write};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

const MAX_PACKET_SIZE: usize = 8 * 1024 * 1024;

/// Cancel-safe reader half of a Protocol 777 TCP stream.
pub struct FramedReader {
    stream: OwnedReadHalf,
    decryptor: Option<AesCfb8>,
    compression_threshold: Option<usize>,
}

/// Writer half of a Protocol 777 TCP stream.
pub struct FramedWriter {
    stream: OwnedWriteHalf,
    encryptor: Option<AesCfb8>,
    compression_threshold: Option<usize>,
}

/// Framed Minecraft Protocol 777 TCP stream supporting optional AES-128-CFB8 encryption
/// and optional zlib packet compression.
pub struct FramedConnection {
    reader: FramedReader,
    writer: FramedWriter,
}

impl FramedConnection {
    pub fn new(stream: TcpStream) -> Self {
        let _ = stream.set_nodelay(true);
        let (read_half, write_half) = stream.into_split();
        Self {
            reader: FramedReader {
                stream: read_half,
                decryptor: None,
                compression_threshold: None,
            },
            writer: FramedWriter {
                stream: write_half,
                encryptor: None,
                compression_threshold: None,
            },
        }
    }

    pub fn enable_encryption(&mut self, shared_secret: [u8; 16]) {
        self.reader.decryptor = Some(AesCfb8::new(shared_secret));
        self.writer.encryptor = Some(AesCfb8::new(shared_secret));
    }

    pub fn set_compression_threshold(&mut self, threshold: Option<usize>) {
        self.reader.compression_threshold = threshold;
        self.writer.compression_threshold = threshold;
    }

    /// Split into independent reader and writer halves so `read_raw_packet` is never
    /// cancelled by concurrent outbound writes inside `tokio::select!`.
    pub fn into_split(self) -> (FramedReader, FramedWriter) {
        (self.reader, self.writer)
    }

    /// Read one complete packet frame and return the uncompressed `(packet_id + payload)` bytes.
    pub async fn read_raw_packet(&mut self) -> Result<Vec<u8>, ProtoError> {
        self.reader.read_raw_packet().await
    }

    /// Write one complete packet (`packet_id + payload` bytes), applying compression & encryption if active.
    pub async fn write_raw_packet(&mut self, raw_packet: &[u8]) -> Result<(), ProtoError> {
        self.writer.write_raw_packet(raw_packet).await
    }
}

impl FramedReader {
    async fn read_decrypted_byte(&mut self) -> Result<u8, ProtoError> {
        let mut b = [0u8; 1];
        match self.stream.read_exact(&mut b).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(ProtoError::Eof),
            Err(e) => return Err(ProtoError::Io(e)),
        }
        if let Some(dec) = &mut self.decryptor {
            dec.decrypt_in_place(&mut b);
        }
        Ok(b[0])
    }

    async fn read_decrypted_exact(&mut self, buf: &mut [u8]) -> Result<(), ProtoError> {
        match self.stream.read_exact(buf).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(ProtoError::Eof),
            Err(e) => return Err(ProtoError::Io(e)),
        }
        if let Some(dec) = &mut self.decryptor {
            dec.decrypt_in_place(buf);
        }
        Ok(())
    }

    async fn read_varint_async(&mut self) -> Result<i32, ProtoError> {
        let mut value: u32 = 0;
        let mut shift = 0;
        loop {
            let b = self.read_decrypted_byte().await?;
            value |= ((b & 0x7F) as u32) << shift;
            if (b & 0x80) == 0 {
                return Ok(value as i32);
            }
            shift += 7;
            if shift >= 35 {
                return Err(ProtoError::VarIntTooLong);
            }
        }
    }

    /// Read one complete packet frame and return the uncompressed `(packet_id + payload)` bytes.
    pub async fn read_raw_packet(&mut self) -> Result<Vec<u8>, ProtoError> {
        let frame_len = self.read_varint_async().await?;
        if frame_len < 0 {
            return Err(ProtoError::NegativeLength(frame_len));
        }
        if (frame_len as usize) > MAX_PACKET_SIZE {
            return Err(ProtoError::LengthExceeded(
                frame_len as usize,
                MAX_PACKET_SIZE,
            ));
        }
        let mut frame = vec![0u8; frame_len as usize];
        self.read_decrypted_exact(&mut frame).await?;
        decode_packet_frame(self.compression_threshold, frame)
    }
}

impl FramedWriter {
    /// Write one complete packet (`packet_id + payload` bytes), applying compression & encryption if active.
    pub async fn write_raw_packet(&mut self, raw_packet: &[u8]) -> Result<(), ProtoError> {
        let mut wire = encode_packet_frame(self.compression_threshold, raw_packet)?;
        if let Some(enc) = &mut self.encryptor {
            enc.encrypt_in_place(&mut wire);
        }
        self.stream.write_all(&wire).await?;
        self.stream.flush().await?;
        Ok(())
    }

    /// Write and flush a batch of packets in one coalesced TCP write.
    pub async fn write_raw_packet_batch(&mut self, packets: &[Vec<u8>]) -> Result<(), ProtoError> {
        let mut wire = Vec::with_capacity(packets.iter().map(|p| p.len() + 8).sum());
        for raw_packet in packets {
            let mut framed = encode_packet_frame(self.compression_threshold, raw_packet)?;
            if let Some(enc) = &mut self.encryptor {
                enc.encrypt_in_place(&mut framed);
            }
            wire.extend_from_slice(&framed);
        }
        self.stream.write_all(&wire).await?;
        self.stream.flush().await?;
        Ok(())
    }
}

fn decode_packet_frame(
    compression_threshold: Option<usize>,
    frame: Vec<u8>,
) -> Result<Vec<u8>, ProtoError> {
    if compression_threshold.is_some() {
        let mut r = PacketReader::new(&frame);
        let data_len = r.read_varint()?;
        if data_len < 0 {
            return Err(ProtoError::NegativeLength(data_len));
        }
        let rest = r.read_bytes(r.remaining())?;
        if data_len == 0 {
            Ok(rest.to_vec())
        } else {
            if (data_len as usize) > MAX_PACKET_SIZE {
                return Err(ProtoError::LengthExceeded(
                    data_len as usize,
                    MAX_PACKET_SIZE,
                ));
            }
            let mut dec = ZlibDecoder::new(rest);
            let mut out = Vec::with_capacity(data_len as usize);
            dec.read_to_end(&mut out)
                .map_err(|e| ProtoError::Compression(e.to_string()))?;
            Ok(out)
        }
    } else {
        Ok(frame)
    }
}

fn encode_packet_frame(
    compression_threshold: Option<usize>,
    raw_packet: &[u8],
) -> Result<Vec<u8>, ProtoError> {
    let mut frame = PacketWriter::with_capacity(raw_packet.len() + 10);
    if let Some(threshold) = compression_threshold {
        if raw_packet.len() >= threshold {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(raw_packet)
                .map_err(|e| ProtoError::Compression(e.to_string()))?;
            let compressed = enc
                .finish()
                .map_err(|e| ProtoError::Compression(e.to_string()))?;
            let mut inner = PacketWriter::with_capacity(compressed.len() + 5);
            inner.write_varint(raw_packet.len() as i32);
            inner.write_raw(&compressed);
            let inner_bytes = inner.into_bytes();
            frame.write_varint(inner_bytes.len() as i32);
            frame.write_raw(&inner_bytes);
        } else {
            let mut inner = PacketWriter::with_capacity(raw_packet.len() + 1);
            inner.write_varint(0);
            inner.write_raw(raw_packet);
            let inner_bytes = inner.into_bytes();
            frame.write_varint(inner_bytes.len() as i32);
            frame.write_raw(&inner_bytes);
        }
    } else {
        frame.write_varint(raw_packet.len() as i32);
        frame.write_raw(raw_packet);
    }
    Ok(frame.into_bytes())
}
