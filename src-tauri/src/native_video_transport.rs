//! Received share frames for the Android WebView.
//!
//! Chromium does not let the page reach a local socket, and `tauri::emit` would
//! turn each JPEG into base64 inside JSON. The page polls the `sion-video`
//! scheme instead ([`frames_since`]). Only the latest frame of each sender is
//! kept: a slow page creates no backlog.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

const MAGIC: &[u8; 4] = b"SVF1";
const HEADER_LEN: usize = 14;

struct Frames {
    /// Number of the last frame received, all senders together.
    sequence: u64,
    /// Latest packet of each sender, with its number.
    latest: Option<HashMap<String, (u64, Vec<u8>)>>,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames { sequence: 0, latest: None });

fn frames() -> MutexGuard<'static, Frames> {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner())
}

fn packet(sender: &str, width: u32, height: u32, jpeg: &[u8]) -> Option<Vec<u8>> {
    let sender = sender.as_bytes();
    let sender_len = u16::try_from(sender.len()).ok()?;
    let mut out = Vec::with_capacity(HEADER_LEN + sender.len() + jpeg.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&sender_len.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(sender);
    out.extend_from_slice(jpeg);
    Some(out)
}

pub fn broadcast(sender: &str, width: u32, height: u32, jpeg: &[u8]) {
    let Some(packet) = packet(sender, width, height, jpeg) else {
        return;
    };
    let mut frames = frames();
    frames.sequence += 1;
    let number = frames.sequence;
    frames.latest.get_or_insert_default().insert(sender.to_owned(), (number, packet));
}

/// Forgets the frame of a finished share, so a view opened later does not show it.
pub fn remove(sender: &str) {
    if let Some(latest) = frames().latest.as_mut() {
        latest.remove(sender);
    }
}

/// The number of the last frame (u64 LE), then the latest packet of each sender
/// received after `seen`, each one preceded by its length (u32 LE).
pub fn frames_since(seen: u64) -> Vec<u8> {
    let frames = frames();
    let mut out = frames.sequence.to_le_bytes().to_vec();
    for (number, packet) in frames.latest.iter().flat_map(HashMap::values) {
        if *number > seen {
            out.extend_from_slice(&(packet.len() as u32).to_le_bytes());
            out.extend_from_slice(packet);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_since_returns_new_frames_only() {
        broadcast("@a:hs:TEL", 64, 64, b"jpeg-a");
        let all = frames_since(0);
        let last = u64::from_le_bytes(all[..8].try_into().unwrap());
        assert!(all.len() > 8, "the frame of @a is returned");
        // Already seen: the number alone.
        assert_eq!(frames_since(last).len(), 8);
        broadcast("@a:hs:TEL", 64, 64, b"jpeg-a2");
        assert!(frames_since(last).len() > 8);
        remove("@a:hs:TEL");
        assert_eq!(frames_since(0).len(), 8);
    }

    #[test]
    fn a_packet_describes_itself() {
        let jpeg = [0xff, 0xd8, 1, 2, 0xff, 0xd9];
        let bytes = packet("@picsou:sion", 1920, 804, &jpeg).unwrap();
        assert_eq!(&bytes[..4], b"SVF1");
        let name_len = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        assert_eq!(u32::from_le_bytes(bytes[6..10].try_into().unwrap()), 1920);
        assert_eq!(u32::from_le_bytes(bytes[10..14].try_into().unwrap()), 804);
        assert_eq!(&bytes[14..14 + name_len], b"@picsou:sion");
        assert_eq!(&bytes[14 + name_len..], jpeg);
    }
}
