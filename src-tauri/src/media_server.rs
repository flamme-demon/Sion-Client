//! Local HTTP server for the audio and video of messages.
//!
//! An `<audio>` or `<video>` element needs byte ranges to seek and to stream
//! without holding the whole file: a `blob:` URL cannot offer that, and neither
//! can the app's own `sion-media` protocol.
//!
//! It listens on `127.0.0.1` only, on a port chosen by the system, and serves
//! nothing but `/matrix/<key>`: the core downloads and decrypts that medium
//! once, `matrix_pont::deposer_media` checks the key and stores the file.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;

static PORT: OnceLock<u16> = OnceLock::new();

/// Listening port, starting the server at the first call. `0` when the socket
/// could not be opened: the caller then falls back to `blob:`.
pub fn port() -> u16 {
    *PORT.get_or_init(|| {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(listener) => listener,
            Err(err) => {
                log::error!("[Sion][vidéo] serveur média indisponible: {err}");
                return 0;
            }
        };
        let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
        log::info!("[Sion][vidéo] serveur média sur 127.0.0.1:{port}");
        std::thread::Builder::new()
            .name("sion-media-http".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    std::thread::spawn(move || {
                        if let Err(err) = serve(stream) {
                            log::debug!("[Sion][vidéo] requête média abandonnée: {err}");
                        }
                    });
                }
            })
            .ok();
        port
    })
}

/// `Range: bytes=<début>-<fin?>`: a single range, the only form a media element
/// sends in practice.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        // Suffix: the last N bytes.
        let n: u64 = end.trim().parse().ok()?;
        let n = n.min(len);
        return Some((len.saturating_sub(n), len.saturating_sub(1)));
    }
    let start: u64 = start.trim().parse().ok()?;
    if start >= len {
        return None;
    }
    let end: u64 = if end.trim().is_empty() {
        len - 1
    } else {
        end.trim().parse::<u64>().ok()?.min(len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn serve(stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();

    let mut range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("range") {
                range_header = Some(value.trim().to_string());
            }
        }
    }

    log::info!(
        "[Sion][vidéo] requête média {} {} range={}",
        method,
        target,
        range_header.as_deref().unwrap_or("-")
    );

    let mut stream = stream;
    if method != "GET" && method != "HEAD" {
        return write_status(&mut stream, 405, "Method Not Allowed");
    }
    let Some(key) = target.strip_prefix("/matrix/") else {
        return write_status(&mut stream, 404, "Not Found");
    };
    // Held before the file is stored: no purge can delete it between the
    // download and the opening.
    let _reader = crate::media_cache::matrix_name(&format!("sion-media://localhost/{key}"))
        .map(|name| crate::media_cache::retain_path(&crate::sion_media_dir().join(name)));
    let Some((name, mime)) = crate::matrix_pont::deposer_media(key) else {
        return write_status(&mut stream, 404, "Not Found");
    };
    let path = crate::sion_media_dir().join(&name);
    let _file_reader = crate::media_cache::retain_path(&path);
    let mut file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(_) => return write_status(&mut stream, 404, "Not Found"),
    };
    let len = file.metadata()?.len();

    let range = range_header.as_deref().and_then(|v| parse_range(v, len));
    let (start, end) = range.unwrap_or((0, len.saturating_sub(1)));
    let body_len = end.saturating_sub(start) + 1;

    let mut head = String::new();
    if range.is_some() {
        head.push_str("HTTP/1.1 206 Partial Content\r\n");
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{len}\r\n"));
    } else {
        head.push_str("HTTP/1.1 200 OK\r\n");
    }
    head.push_str(&format!("Content-Type: {mime}\r\n"));
    head.push_str(&format!("Content-Length: {body_len}\r\n"));
    head.push_str("Accept-Ranges: bytes\r\n");
    // The page is served by the development server or by the internal protocol
    // of Tauri: its origin always differs from this one.
    head.push_str("Access-Control-Allow-Origin: *\r\n");
    head.push_str("Cache-Control: no-store\r\n");
    // One answer per connection. Without this header, `HTTP/1.1` promises a
    // persistent connection that this server does not keep: the client sends
    // its next request on a socket already closed.
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    if method == "HEAD" {
        return Ok(());
    }

    file.seek(SeekFrom::Start(start))?;
    let mut remaining = body_len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = buf.len().min(remaining as usize);
        let read = file.read(&mut buf[..want])?;
        if read == 0 {
            break;
        }
        stream.write_all(&buf[..read])?;
        remaining -= read as u64;
    }
    Ok(())
}

fn write_status(stream: &mut TcpStream, code: u16, reason: &str) -> std::io::Result<()> {
    stream.write_all(
        format!(
            "HTTP/1.1 {code} {reason}\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
        )
            .as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_plages_couvrent_les_formes_emises_par_un_lecteur() {
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some((10, 19)));
        // End beyond the file: limited, not refused.
        assert_eq!(parse_range("bytes=90-200", 100), Some((90, 99)));
        // Suffix: the last N bytes, what a player asks for when looking for the
        // index of a WebM.
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        // Start outside the file: refused, the whole file is then returned.
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("octets=0-", 100), None);
    }
}
