//! Out-of-process VAAPI H264 probe used before a screen share.
//!
//! A driver bug in the encode path aborts the process (`*** buffer overflow
//! detected ***` inside radeonsi), so hardware encoding must be tried in a
//! child process before the call UI commits to it. The result is cached by
//! (Mesa version, kernel, size) so later shares start instantly.
//!
//! Decision rules live in `screenshare_options::decide_share_encoder` and are
//! unit-tested; this module only performs I/O and process management.

use crate::screenshare_options::{
    EncoderProbe, ShareEncoderDecision, ShareEncoderPreference, decide_share_encoder,
    share_encoder_preference,
};
use std::path::PathBuf;

const CACHE_FILE: &str = "vaapi-encode-probe.txt";

/// Parse the `--probe-vaapi-encode=WxH` child argument.
#[cfg(any(test, all(target_os = "linux", feature = "native-voice")))]
pub fn parse_probe_arg(arg: &str) -> Option<(u32, u32)> {
    let (width, height) = arg.split_once('x')?;
    let width = width.trim().parse::<u32>().ok()?;
    let height = height.trim().parse::<u32>().ok()?;
    (width >= 2 && height >= 2 && width <= 16384 && height <= 16384).then_some((width, height))
}

/// Body of the `--probe-vaapi-encode=WxH` child process. Returns the process
/// exit code; a driver abort terminates it with a signal before the return.
#[cfg(all(target_os = "linux", feature = "native-voice"))]
pub fn run_probe_child(spec: &str) -> i32 {
    let Some((width, height)) = parse_probe_arg(spec) else {
        eprintln!("[Sion][partage] sonde VAAPI: taille invalide {spec}");
        return 2;
    };
    // SAFETY: the probe only touches its own encoder/display; it is called from
    // the dedicated child process before any GPUI thread is started.
    unsafe { webrtc_sys::sion_vaapi_h264_probe(width as i32, height as i32) }
}

/// Probe (or reuse a cached verdict) and combine it with `SION_SHARE_ENCODER`.
pub fn decide_hardware_share(width: u32, height: u32) -> ShareEncoderDecision {
    let preference = share_encoder_preference(std::env::var("SION_SHARE_ENCODER").ok().as_deref());
    let probe = match preference {
        ShareEncoderPreference::Auto => probe_cached(width, height),
        _ => EncoderProbe::NotRun,
    };
    let decision = decide_share_encoder(preference, probe);
    log::info!(
        "[Sion][partage] encodeur {}x{}: hardware={} ({})",
        width,
        height,
        decision.hardware,
        decision.reason
    );
    decision
}

fn probe_cached(width: u32, height: u32) -> EncoderProbe {
    let key = cache_key(width, height);
    if let Some(verdict) = read_cache(&key) {
        log::info!("[Sion][partage] sonde VAAPI {width}x{height}: cache={verdict:?}");
        return verdict;
    }
    let verdict = run_probe_process(width, height);
    if verdict != EncoderProbe::NotRun {
        write_cache(&key, verdict);
    }
    verdict
}

#[cfg(target_os = "linux")]
fn run_probe_process(width: u32, height: u32) -> EncoderProbe {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const PROBE_TIMEOUT: Duration = Duration::from_secs(12);

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            log::warn!("[Sion][partage] sonde VAAPI impossible (current_exe): {error}");
            return EncoderProbe::NotRun;
        }
    };
    let argument = format!("--probe-vaapi-encode={width}x{height}");
    let mut child = match Command::new(exe)
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            log::warn!("[Sion][partage] sonde VAAPI impossible (lancement): {error}");
            return EncoderProbe::NotRun;
        }
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                if status.success() {
                    log::info!("[Sion][partage] sonde VAAPI {width}x{height}: OK");
                    return EncoderProbe::Ok;
                }
                // 2 = taille refusée, 3 = pas d'encodeur VAAPI H264 (NVIDIA,
                // Intel sans VAAPI, VM…). Dans ce cas le matériel peut être
                // NVENC ou autre : ne pas le désactiver, laisser WebRTC choisir.
                if matches!(status.code(), Some(2) | Some(3)) {
                    log::info!(
                        "[Sion][partage] sonde VAAPI indisponible ({}), choix matériel laissé à WebRTC",
                        exit_detail(&status)
                    );
                    return EncoderProbe::NotRun;
                }
                log::warn!(
                    "[Sion][partage] encodeur matériel refusé par la sonde : {} ({width}x{height}) {}",
                    exit_detail(&status),
                    log_tail(&stderr)
                );
                return EncoderProbe::Refused;
            }
            Ok(None) if started.elapsed() < PROBE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                log::warn!(
                    "[Sion][partage] encodeur matériel refusé par la sonde : délai dépassé ({width}x{height})"
                );
                return EncoderProbe::Refused;
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                log::warn!("[Sion][partage] sonde VAAPI interrompue: {error}");
                return EncoderProbe::NotRun;
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn run_probe_process(_width: u32, _height: u32) -> EncoderProbe {
    EncoderProbe::NotRun
}

#[cfg(target_os = "linux")]
fn exit_detail(status: &std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("signal {signal}");
        }
    }
    "statut inconnu".to_string()
}

#[cfg(target_os = "linux")]
fn log_tail(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().filter(|line| !line.is_empty()).collect();
    let start = lines.len().saturating_sub(4);
    lines[start..].join(" | ")
}

fn cache_key(width: u32, height: u32) -> String {
    format!(
        "mesa={};kernel={};{}x{}",
        mesa_version(),
        kernel_version(),
        width,
        height
    )
}

fn mesa_version() -> String {
    // Arch ships the gallium driver as a symlink whose target carries the Mesa
    // version (libgallium-26.2.4-arch1.1.so). Other layouts expose the driver
    // name directly; the key only needs to change when the driver changes.
    for path in [
        "/usr/lib/dri/radeonsi_drv_video.so",
        "/usr/lib64/dri/radeonsi_drv_video.so",
        "/usr/lib/x86_64-linux-gnu/dri/radeonsi_drv_video.so",
    ] {
        let Ok(target) = std::fs::read_link(path) else {
            continue;
        };
        let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix("libgallium-") {
            if let Some(version) = rest.strip_suffix(".so") {
                return version.to_string();
            }
        }
        return name.to_string();
    }
    "inconnu".to_string()
}

fn kernel_version() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|release| release.trim().to_string())
        .unwrap_or_else(|_| "inconnu".to_string())
}

fn cache_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("SION_VAAPI_PROBE_CACHE") {
        return Some(PathBuf::from(path));
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("sion").join(CACHE_FILE))
}

fn read_cache(key: &str) -> Option<EncoderProbe> {
    let content = std::fs::read_to_string(cache_path()?).ok()?;
    for line in content.lines() {
        let Some((cached_key, verdict)) = line.split_once('\t') else {
            continue;
        };
        if cached_key == key {
            return match verdict {
                "ok" => Some(EncoderProbe::Ok),
                "refused" => Some(EncoderProbe::Refused),
                _ => None,
            };
        }
    }
    None
}

fn write_cache(key: &str, verdict: EncoderProbe) {
    let value = match verdict {
        EncoderProbe::Ok => "ok",
        EncoderProbe::Refused => "refused",
        EncoderProbe::NotRun => return,
    };
    let Some(path) = cache_path() else {
        return;
    };
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with(key))
        .map(str::to_string)
        .collect();
    lines.push(format!("{key}\t{value}"));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, lines.join("\n") + "\n");
}

#[cfg(test)]
mod tests {
    use super::{cache_key, parse_probe_arg};

    #[test]
    fn parse_probe_arg_valide_les_tailles() {
        assert_eq!(parse_probe_arg("2560x720"), Some((2560, 720)));
        assert_eq!(parse_probe_arg(" 1920x1080 "), Some((1920, 1080)));
        assert_eq!(parse_probe_arg("0x720"), None);
        assert_eq!(parse_probe_arg("2560"), None);
        assert_eq!(parse_probe_arg("a x b"), None);
        assert_eq!(parse_probe_arg("20000x720"), None);
    }

    #[test]
    fn cache_key_change_avec_la_taille() {
        let a = cache_key(2560, 720);
        let b = cache_key(2560, 1440);
        assert!(a.contains("2560x720"));
        assert!(b.contains("2560x1440"));
        assert_ne!(a, b);
    }
}
