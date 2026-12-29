//! The client must never spawn an `ffmpeg`/`ffprobe` program again.
//!
//! Everything media-related goes through `crates/sion-video` (the one FFmpeg
//! that is linked into the process). This test reads the GPUI sources and
//! fails when a direct process site reappears: `Command::new("ffmpeg")`,
//! `hidden_command("ffprobe")`, `tools::resolve("ffmpeg")`, etc. Comments are
//! stripped first so documentation may still name the program.
use std::path::Path;

const BANNED: &[&str] = &[
    "Command::new(\"ffmpeg\")",
    "Command::new(\"ffprobe\")",
    "hcommand(\"ffmpeg\")",
    "hcommand(\"ffprobe\")",
    "resolve(\"ffmpeg\")",
    "resolve(\"ffprobe\")",
    "which(\"ffmpeg\")",
    "which(\"ffprobe\")",
];

fn source_without_comments(source: &str) -> String {
    let mut kept = String::with_capacity(source.len());
    let mut block = 0usize;
    for line in source.lines() {
        let mut rest = line;
        while let Some(index) = rest.find("/*") {
            let after = &rest[index + 2..];
            match after.find("*/") {
                Some(end) => rest = &after[end + 2..],
                None => {
                    block += 1;
                    rest = &rest[..index];
                    break;
                }
            }
        }
        if block > 0 {
            if let Some(end) = rest.find("*/") {
                block -= 1;
                rest = &rest[end + 2..];
            } else {
                continue;
            }
        }
        let code = match rest.find("//") {
            Some(index) => &rest[..index],
            None => rest,
        };
        kept.extend(code.chars().filter(|character| !character.is_whitespace()));
    }
    kept
}

fn scan(directory: &Path, failures: &mut Vec<String>) {
    let entries = std::fs::read_dir(directory).expect("lire les sources GPUI");
    for entry in entries {
        let path = entry.expect("entrée de répertoire").path();
        if path.is_dir() {
            scan(&path, failures);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        if path.file_name().and_then(|value| value.to_str()) == Some("no_external_ffmpeg.rs") {
            continue; // the scanner contains the patterns by construction
        }
        let source = std::fs::read_to_string(&path).expect("lire un fichier source");
        let compact = source_without_comments(&source)
            .replace("crate::hidden_command", "hcommand")
            .replace("tools::resolve", "resolve");
        for pattern in BANNED {
            if compact.contains(pattern) {
                failures.push(format!("{} : {}", path.display(), pattern));
            }
        }
    }
}

#[test]
fn no_gpui_site_spawns_ffmpeg_or_ffprobe() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut failures = Vec::new();
    scan(&root, &mut failures);
    assert!(
        failures.is_empty(),
        "Un site GPUI réintroduit le programme ffmpeg/ffprobe :\n{}",
        failures.join("\n")
    );
}
