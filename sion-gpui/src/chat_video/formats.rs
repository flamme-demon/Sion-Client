//! Analysis and download share the ranking of yt-dlp. Its formats go from the
//! least to the most preferred: taking the last one of each resolution avoids
//! showing the size of an HLS stream then downloading a DASH one.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Keep the requested resolution, then prefer the AV1 already encoded by the
/// source. yt-dlp keeps its VP9/H.264 fallbacks when AV1 is missing.
pub const TRI_FORMATS: &str = "res,vcodec:av1,acodec:opus";

fn codec(v: &str) -> &'static str {
    if v.starts_with("av01") || v.starts_with("av1") {
        "AV1"
    } else if v.starts_with("vp9") || v.starts_with("vp09") {
        "VP9"
    } else if v.starts_with("avc") || v.starts_with("h264") {
        "H.264"
    } else {
        "?"
    }
}

fn piste<'a>(format: &'a Value, nom: &str) -> &'a str {
    format.get(nom).and_then(Value::as_str).unwrap_or("none")
}

fn taille(format: &Value, duree: u64, debits: &[&str]) -> u64 {
    for cle in ["filesize", "filesize_approx"] {
        if let Some(n) = format.get(cle).and_then(Value::as_u64).filter(|n| *n > 0) {
            return n;
        }
    }
    for cle in debits {
        if let Some(debit) = format.get(cle).and_then(Value::as_f64).filter(|n| *n > 0.0) {
            return (debit * 1000.0 / 8.0 * duree as f64) as u64;
        }
    }
    0
}

/// Metadata of `yt-dlp --dump-json -S TRI_FORMATS`, without a download.
pub fn resume(metadata: &Value) -> Value {
    let duree = metadata
        .get("duration")
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as u64;
    let titre = metadata.get("title").and_then(Value::as_str).unwrap_or("");
    let formats = metadata
        .get("formats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    // The same `ba` as that of the download: do not estimate a small Opus track
    // when yt-dlp will take a heavier/better ranked one.
    let audio = formats
        .iter()
        .rev()
        .find(|f| piste(f, "vcodec") == "none" && piste(f, "acodec") != "none");
    let taille_audio = audio
        .map(|f| taille(f, duree, &["abr", "tbr"]))
        .unwrap_or(0);

    let mut meilleures = BTreeMap::new();
    for format in formats.iter().rev() {
        let video = piste(format, "vcodec");
        if video == "none" {
            continue;
        }
        let Some(hauteur) = format
            .get("height")
            .and_then(Value::as_u64)
            .filter(|h| *h > 0)
        else {
            continue;
        };
        meilleures.entry(hauteur).or_insert_with(|| {
            let taille_video = taille(format, duree, &["tbr", "vbr"]);
            let separe = piste(format, "acodec") == "none" && audio.is_some();
            // An unknown track must not be presented as a video that fits under
            // the limit by only counting the other one.
            let total = if taille_video == 0 || (separe && taille_audio == 0) {
                0
            } else {
                taille_video.saturating_add(if separe { taille_audio } else { 0 })
            };
            json!({
                "height": hauteur,
                "codec": codec(video),
                "ext": format.get("ext").and_then(Value::as_str).unwrap_or("mp4"),
                "size": total,
            })
        });
    }
    let mut options: Vec<Value> = meilleures.into_values().collect();

    // Some X/Twitter GIFs have neither a height nor a codec.
    if options.is_empty()
        && let Some(format) = formats
            .iter()
            .rev()
            .find(|f| f.get("url").and_then(Value::as_str).is_some())
        {
            options.push(json!({
                "height": 0,
                "codec": "?",
                "ext": format.get("ext").and_then(Value::as_str).unwrap_or("mp4"),
                "size": taille(format, duree, &["tbr", "vbr"]),
            }));
        }
    json!({ "duration": duree, "title": titre, "options": options, "audio_size": taille_audio })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_av1_1080p_tient_sans_conversion() {
        // Sizes announced for a real video (100 s, 1080p60), in the order
        // returned by yt-dlp with TRI_FORMATS. The VP9 HLS came first, and
        // keeping its estimate would announce more than 60 MB.
        let info = resume(
            &json!({"duration": 100, "title": "Bande-annonce", "formats": [
                {"vcodec": "none", "acodec": "opus", "filesize": 1690422},
                {"height": 1080, "vcodec": "avc1.64002A", "acodec": "none", "filesize": 50918079},
                {"height": 1080, "vcodec": "vp09.00.41.08", "acodec": "none", "tbr": 5551.848},
                {"height": 1080, "vcodec": "vp9", "acodec": "none", "filesize": 31380505},
                {"height": 1080, "vcodec": "av01.0.09M.08", "acodec": "none", "filesize": 18081423, "ext": "mp4"}
            ]}),
        );
        assert_eq!(info["options"][0]["codec"], "AV1");
        assert_eq!(info["options"][0]["size"], 19771845u64);
        assert!(info["options"][0]["size"].as_u64().unwrap() < 20 * 1024 * 1024);
    }

    #[test]
    fn sans_av1_prend_le_vp9_dash_qui_sera_telecharge() {
        let info = resume(&json!({"duration": 100, "formats": [
            {"vcodec": "none", "acodec": "opus", "filesize": 1000},
            {"height": 720, "vcodec": "avc1", "acodec": "none", "filesize": 5000000},
            {"height": 720, "vcodec": "vp09", "acodec": "none", "tbr": 4000},
            {"height": 720, "vcodec": "vp9", "acodec": "none", "filesize": 3000000}
        ]}));
        assert_eq!(info["options"][0]["codec"], "VP9");
        assert_eq!(info["options"][0]["size"], 3001000);
    }

    #[test]
    fn conserve_le_h264_superieur_quand_av1_nexiste_que_plus_bas() {
        let info = resume(&json!({"formats": [
            {"height": 720, "vcodec": "av1", "acodec": "opus", "filesize": 2000},
            {"height": 1080, "vcodec": "h264", "acodec": "aac", "filesize": 4000}
        ]}));
        assert_eq!(info["options"][0]["height"], 720);
        assert_eq!(info["options"][0]["codec"], "AV1");
        assert_eq!(info["options"][1]["height"], 1080);
        assert_eq!(info["options"][1]["codec"], "H.264");
    }

    #[test]
    fn utilise_la_piste_audio_selectionnee_et_ne_la_compte_pas_deux_fois() {
        let info = resume(&json!({"formats": [
            {"vcodec": "none", "acodec": "opus", "filesize": 1000},
            {"vcodec": "none", "acodec": "opus", "filesize": 2000},
            {"height": 480, "vcodec": "h264", "acodec": "aac", "filesize": 3000},
            {"height": 720, "vcodec": "av01", "acodec": "none", "filesize": 4000}
        ]}));
        assert_eq!(info["options"][0]["size"], 3000);
        assert_eq!(info["options"][1]["size"], 6000);
    }

    #[test]
    fn hls_estime_sur_le_debit_et_taille_inconnue_reste_inconnue() {
        let info = resume(&json!({"duration": 10, "formats": [
            {"vcodec": "none", "acodec": "opus", "abr": 128},
            {"height": 480, "vcodec": "vp9", "acodec": "none", "tbr": 800},
            {"height": 720, "vcodec": "av01", "acodec": "none"}
        ]}));
        assert_eq!(info["options"][0]["size"], 1160000);
        assert_eq!(info["options"][1]["size"], 0);
        let sans_audio_connu = resume(&json!({"formats": [
            {"vcodec": "none", "acodec": "opus"},
            {"height": 720, "vcodec": "av1", "acodec": "none", "filesize": 4000}
        ]}));
        assert_eq!(sans_audio_connu["options"][0]["size"], 0);
    }

    #[test]
    fn l_estimation_audio_suit_la_piste_que_ba_telechargera() {
        // The last audio-only track is the one `ba/b` takes; the 40 MB guard of
        // the sound reads this number, never the size of the video.
        let info = resume(&json!({"duration": 100, "formats": [
            {"vcodec": "none", "acodec": "opus", "filesize": 1000},
            {"vcodec": "none", "acodec": "opus", "filesize": 2500},
            {"height": 720, "vcodec": "av01", "acodec": "none", "filesize": 4000}
        ]}));
        assert_eq!(info["audio_size"], 2500);
        let sans_piste = resume(&json!({"formats": [
            {"height": 720, "vcodec": "av01", "acodec": "aac", "filesize": 4000}
        ]}));
        assert_eq!(sans_piste["audio_size"], 0);
    }

    #[test]
    fn gif_sans_metadonnees_et_video_muet_conservent_leur_taille() {
        let gif = resume(
            &json!({"formats": [{"url": "https://example.org/gif", "ext": "mp4", "filesize_approx": 1234}]}),
        );
        assert_eq!(gif["options"][0]["height"], 0);
        assert_eq!(gif["options"][0]["size"], 1234);
        let muet = resume(
            &json!({"formats": [{"height": 720, "vcodec": "av1", "acodec": "none", "filesize": 4321}]}),
        );
        assert_eq!(muet["options"][0]["size"], 4321);
    }
}
