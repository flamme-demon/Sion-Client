//! Proof for direct vs isolated linkage, with no window, account or audio.
//! Validate linked ABIs before passing any version-sensitive structure to C.
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use serde_json::{Value, json};
use std::{ffi::CStr, path::Path, time::Instant};

pub fn run(path: &Path) -> Result<Value> {
    anyhow::ensure!(path.is_file(), "The probe requires a local fixture file");
    let mut protocols = Vec::new();
    let mut opaque: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: the ABI of these version/enumeration functions has not changed.
    // No FFmpeg-owned struct is inspected until all major versions match.
    let versions = unsafe {
        for _ in 0..256 {
            let name = ffmpeg::ffi::avio_enum_protocols(&mut opaque, 0);
            if name.is_null() {
                break;
            }
            protocols.push(CStr::from_ptr(name).to_string_lossy().into_owned());
        }
        [
            (
                "avformat",
                ffmpeg::ffi::avformat_version() >> 16,
                ffmpeg::ffi::LIBAVFORMAT_VERSION_MAJOR as u32,
            ),
            (
                "avcodec",
                ffmpeg::ffi::avcodec_version() >> 16,
                ffmpeg::ffi::LIBAVCODEC_VERSION_MAJOR as u32,
            ),
            (
                "avutil",
                ffmpeg::ffi::avutil_version() >> 16,
                ffmpeg::ffi::LIBAVUTIL_VERSION_MAJOR as u32,
            ),
            (
                "swscale",
                ffmpeg::ffi::swscale_version() >> 16,
                ffmpeg::ffi::LIBSWSCALE_VERSION_MAJOR as u32,
            ),
            (
                "swresample",
                ffmpeg::ffi::swresample_version() >> 16,
                ffmpeg::ffi::LIBSWRESAMPLE_VERSION_MAJOR as u32,
            ),
        ]
    };
    let mut report = json!({
        "versions":versions.iter().map(|(name,actual,expected)|json!({"library":name,"actual":actual,"expected":expected})).collect::<Vec<_>>(),
        "file_protocol":protocols.iter().any(|p|p == "file"), "protocol_count":protocols.len()
    });
    if versions
        .iter()
        .any(|(_, actual, expected)| actual != expected)
        || !protocols.iter().any(|p| p == "file")
    {
        report["compatible"] = false.into();
        report["reason"] =
            "Linked FFmpeg ABI/protocols differ from the system SDK; no decoder was opened".into();
        return Ok(report);
    }
    ffmpeg::init()?;
    let started = Instant::now();
    let mut input = ffmpeg::format::input(path)?;
    let stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .context("No video stream")?;
    let index = stream.index();
    let time_base = stream.time_base();
    let mut context = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
    context.set_threading(ffmpeg::codec::threading::Config::count(1));
    let mut decoder = context.decoder().video()?;
    let (width, height) = (decoder.width(), decoder.height());
    anyhow::ensure!(
        width > 0 && height > 0 && width <= 4096 && height <= 4096,
        "Fixture dimensions out of range"
    );
    let mut scaler = ffmpeg::software::scaling::Context::get(
        decoder.format(),
        width,
        height,
        ffmpeg::format::Pixel::BGRA,
        width,
        height,
        ffmpeg::software::scaling::Flags::BILINEAR,
    )?;
    let mut hashes = Vec::new();
    let mut timestamps = Vec::new();
    let mut receive = |decoder: &mut ffmpeg::decoder::Video| -> Result<bool> {
        let mut frame = ffmpeg::frame::Video::empty();
        while hashes.len() < 120 {
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => break,
                Err(error) => return Err(error.into()),
                Ok(()) => {}
            }
            let mut bgra = ffmpeg::frame::Video::empty();
            scaler.run(&frame, &mut bgra)?;
            let mut hash = 0xcbf29ce484222325u64;
            for row in bgra.data(0).chunks(bgra.stride(0)).take(height as usize) {
                for byte in &row[..width as usize * 4] {
                    hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
                }
            }
            hashes.push(format!("{hash:016x}"));
            timestamps.push(
                frame
                    .timestamp()
                    .map(|pts| pts as f64 * f64::from(time_base) * 1000.),
            );
        }
        Ok(hashes.len() >= 120)
    };
    let mut capped = false;
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send_packet(&packet)?;
            if receive(&mut decoder)? {
                capped = true;
                break;
            }
        }
    }
    if !capped {
        decoder.send_eof()?;
        receive(&mut decoder)?;
    }
    report["capped"] = capped.into();
    report["compatible"] = true.into();
    report["width"] = width.into();
    report["height"] = height.into();
    report["frames"] = hashes.len().into();
    report["hashes"] = json!(hashes);
    report["timestamps_ms"] = json!(timestamps);
    report["elapsed_ms"] = (started.elapsed().as_millis() as u64).into();
    Ok(report)
}
