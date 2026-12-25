//! Multiplayer messages as bytes: MessagePack, compressed when large.
use serde::Serialize;

/// First byte of a compressed frame: MessagePack never uses it, so no plain
/// frame starts with it.
const COMPRESSED: u8 = 0xc1;
/// Frames from this size go compressed: a join snapshot of a big place is
/// many times the link's message limit as plain MessagePack.
const COMPRESS_FROM: usize = 64 * 1024;
/// Largest frame a compressed one may expand to.
const MAX_FRAME_BYTES: usize = 1024 * 1024 * 1024;

pub(crate) fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let plain = rmp_serde::to_vec(value).map_err(|e| format!("Cannot encode frame: {e}"))?;
    if plain.len() < COMPRESS_FROM {
        return Ok(plain);
    }
    let bound = zstd::zstd_safe::compress_bound(plain.len());
    let mut out = Vec::with_capacity(1 + bound);
    out.push(COMPRESSED);
    out.resize(1 + bound, 0);
    let n = zstd::bulk::compress_to_buffer(&plain, &mut out[1..], 1).map_err(|e| format!("Cannot compress frame: {e}"))?;
    if 1 + n >= plain.len() {
        return Ok(plain);
    }
    out.truncate(1 + n);
    Ok(out)
}

pub(crate) fn decode<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T, String> {
    decode_within(data, MAX_FRAME_BYTES)
}

/// Decodes a frame that may expand to at most `limit` bytes.
pub(crate) fn decode_within<T: serde::de::DeserializeOwned>(data: &[u8], limit: usize) -> Result<T, String> {
    let plain;
    let data = match data.split_first() {
        Some((&COMPRESSED, z)) => {
            let size = zstd::zstd_safe::get_frame_content_size(z)
                .ok()
                .flatten()
                .ok_or("Invalid frame: compressed frame without its size")?;
            if size > limit as u64 {
                return Err(format!("Invalid frame: expands to {size} bytes, limit {limit}"));
            }
            plain = zstd::bulk::decompress(z, size as usize).map_err(|e| format!("Invalid frame: {e}"))?;
            plain.as_slice()
        }
        _ => data,
    };
    let mut codec = rmp_serde::Deserializer::from_read_ref(data);
    codec.set_max_depth(128);
    T::deserialize(&mut codec).map_err(|e| format!("Invalid frame: {e}"))
}
