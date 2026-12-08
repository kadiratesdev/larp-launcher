//! Discord Rich Presence over the local IPC pipe (`\\.\pipe\discord-ipc-N`), no extra crates.
//!
//! Frame: `op: u32 LE`, `len: u32 LE`, JSON payload. Op 0 = handshake, 1 = frame, 2 = close.
//! The client ID must come from an application the user creates in the Discord developer
//! portal; the launcher does not ship one.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const OP_HANDSHAKE: u32 = 0;
pub const OP_FRAME: u32 = 1;

pub fn encode_frame(op: u32, payload: &serde_json::Value) -> Vec<u8> {
    let body = payload.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// (op, len) from an 8-byte header.
pub fn decode_header(h: &[u8; 8]) -> (u32, u32) {
    (u32::from_le_bytes([h[0], h[1], h[2], h[3]]), u32::from_le_bytes([h[4], h[5], h[6], h[7]]))
}

/// Discord application IDs are numeric snowflakes.
pub fn valid_client_id(id: &str) -> bool {
    let id = id.trim();
    (17..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())
}

pub fn handshake_payload(client_id: &str) -> serde_json::Value {
    serde_json::json!({ "v": 1, "client_id": client_id.trim() })
}

pub fn activity_payload(pid: u32, details: &str, state: &str, start_unix: i64, nonce: &str) -> serde_json::Value {
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": {
                "details": details,
                "state": state,
                "timestamps": { "start": start_unix },
                "instance": false
            }
        },
        "nonce": nonce
    })
}

pub fn clear_payload(pid: u32, nonce: &str) -> serde_json::Value {
    serde_json::json!({ "cmd": "SET_ACTIVITY", "args": { "pid": pid }, "nonce": nonce })
}

fn read_frame(r: &mut impl Read) -> Result<(u32, serde_json::Value), String> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h).map_err(|e| e.to_string())?;
    let (op, len) = decode_header(&h);
    if len > 1 << 20 {
        return Err("Discord: çok büyük yanıt".into());
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok((op, serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null)))
}

#[cfg(windows)]
fn open_pipe() -> Result<std::fs::File, String> {
    for i in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{i}");
        if let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).open(&path) {
            return Ok(f);
        }
    }
    Err(crate::i18n::tr("Discord açık değil (IPC bağlantısı bulunamadı).").to_string())
}

#[cfg(not(windows))]
fn open_pipe() -> Result<std::fs::File, String> {
    Err("Discord IPC yalnızca Windows'ta destekleniyor.".into())
}

/// Running presence; dropping or calling `stop` clears it.
pub struct Presence {
    stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<String>>,
}

impl Presence {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Connects in a background thread and keeps the activity until stopped.
pub fn start(client_id: String, details: String, state: String, pid: u32) -> Presence {
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(String::new()));
    let (stop2, status2) = (stop.clone(), status.clone());
    let set = move |s: String| {
        if let Ok(mut g) = status2.lock() {
            *g = s;
        }
    };
    std::thread::spawn(move || {
        if !valid_client_id(&client_id) {
            set(crate::i18n::tr("Discord client ID geçersiz.").to_string());
            return;
        }
        let start_unix = chrono::Utc::now().timestamp();
        let me = std::process::id();
        let run = || -> Result<std::fs::File, String> {
            let mut f = open_pipe()?;
            f.write_all(&encode_frame(OP_HANDSHAKE, &handshake_payload(&client_id))).map_err(|e| e.to_string())?;
            let (_, ready) = read_frame(&mut f)?;
            if ready.get("evt").and_then(|v| v.as_str()) != Some("READY") {
                let msg = ready.get("data").and_then(|d| d.get("message")).and_then(|m| m.as_str()).unwrap_or("?");
                return Err(format!("Discord: {msg}"));
            }
            let _ = pid; // larp runs as its own process; Discord ties the activity to ours.
            f.write_all(&encode_frame(OP_FRAME, &activity_payload(me, &details, &state, start_unix, "larp-1")))
                .map_err(|e| e.to_string())?;
            let _ = read_frame(&mut f);
            Ok(f)
        };
        match run() {
            Ok(mut f) => {
                set(crate::i18n::tr("Discord durumu gösteriliyor.").to_string());
                while !stop2.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                }
                let _ = f.write_all(&encode_frame(OP_FRAME, &clear_payload(me, "larp-2")));
                let _ = read_frame(&mut f);
            }
            Err(e) => set(e),
        }
    });
    Presence { stop, status }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let p = handshake_payload(" 123456789012345678 ");
        let f = encode_frame(OP_HANDSHAKE, &p);
        let mut h = [0u8; 8];
        h.copy_from_slice(&f[..8]);
        let (op, len) = decode_header(&h);
        assert_eq!(op, 0);
        assert_eq!(len as usize, f.len() - 8);
        let back: serde_json::Value = serde_json::from_slice(&f[8..]).unwrap();
        assert_eq!(back["client_id"], "123456789012345678");
        assert_eq!(back["v"], 1);
        let (op2, v) = read_frame(&mut &f[..]).unwrap();
        assert_eq!((op2, v), (0, back));
    }

    #[test]
    fn activity_json() {
        let a = activity_payload(42, "CNF-Larp oynuyor", "Sürüm: v1.2.4", 1_700_000_000, "n");
        assert_eq!(a["cmd"], "SET_ACTIVITY");
        assert_eq!(a["args"]["pid"], 42);
        assert_eq!(a["args"]["activity"]["details"], "CNF-Larp oynuyor");
        assert_eq!(a["args"]["activity"]["timestamps"]["start"], 1_700_000_000i64);
        assert!(clear_payload(42, "x")["args"].get("activity").is_none());
    }

    #[test]
    fn client_id_validation() {
        assert!(valid_client_id("123456789012345678"));
        assert!(!valid_client_id(""));
        assert!(!valid_client_id("abc"));
        assert!(!valid_client_id("12345"));
    }
}
