//! Local Markdown export of the displayed transcription session.
//!
//! The document contains exactly the corpus of "Copy" (lines already formatted
//! as `[HH:MM] Name: text`) and adds the local summary already obtained for the
//! session, if any. The click freezes a snapshot, written outside the render to
//! the download folder (without ever overwriting); the line appears in the
//! download centre, a failure also shows under the actions.

use super::*;
use crate::ui::transcripts::{speaker_name, transcript_date};
use std::path::PathBuf;
use std::time::Duration;

/// Visual feedback of the export button and last write error.
#[derive(Clone, Debug, Default)]
pub(super) struct TranscriptExport {
    /// Successful export, shown briefly on the button.
    pub done: bool,
    /// Write error of the last attempt.
    pub error: Option<String>,
}

/// Markdown document: title, participants, summary then transcription.
pub(super) fn transcript_markdown(
    room_name: &str,
    date_label: &str,
    participants: &[String],
    summary: Option<&str>,
    lines: &[String],
) -> String {
    let mut document = format!(
        "# {} — {} — {}\n",
        t("transcript.title"),
        room_name.trim(),
        date_label.trim()
    );
    if !participants.is_empty() {
        document.push_str(&format!(
            "\n{}\n",
            crate::i18n::args("gpui.transcriptParticipants", &[("names", participants.join(", "))])
        ));
    }
    if let Some(summary) = summary.map(str::trim).filter(|text| !text.is_empty()) {
        document.push_str(&format!("\n## {}\n\n", t("transcript.summaryTab")));
        document.push_str(summary);
        document.push('\n');
    }
    document.push_str(&format!("\n## {}\n\n", t("transcript.title")));
    for line in lines {
        document.push_str(line.trim_end());
        document.push('\n');
    }
    document
}

/// Suggested file name: `transcript-<room>-<YYYY-MM-DD>.md`.
pub(super) fn export_file_name(room: &str, date_iso: &str) -> String {
    format!("transcript-{}-{}.md", file_part(room), date_iso.trim())
}

/// Letters (accents included), digits, `-` and `_` survive; everything else
/// becomes a single `-`, and an empty name falls back to `salon`.
fn file_part(room: &str) -> String {
    let mut part = String::new();
    for character in room.trim().chars() {
        if character.is_alphanumeric() || character == '-' || character == '_' {
            part.push(character);
        } else if !part.ends_with('-') {
            part.push('-');
        }
    }
    let part = part.trim_matches('-');
    if part.is_empty() {
        "salon".to_owned()
    } else {
        part.to_owned()
    }
}

fn export_date_iso(ts: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ts)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

impl SionApp {
    /// Reference timestamp of the document: start of the session being looked
    /// at, otherwise first line of the corpus (older lines without an id).
    fn export_reference_ts(&self, room: &str) -> i64 {
        let model = self.transcript_model(room);
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        let ts = match viewed {
            Some(id) if id.is_empty() || id.starts_with("legacy:") => {
                self.transcript_scope(viewed).segments.first().map(|segment| segment.t0)
            }
            Some(id) => self
                .transcript_entry(room, id)
                .map(|entry| entry.started_at),
            None => model.current.as_ref().map(|session| session.ts),
        };
        ts.unwrap_or_else(|| chrono::Utc::now().timestamp_millis())
    }

    /// Speakers of the displayed corpus, in order of appearance.
    fn export_participants(&self, room: &str) -> Vec<String> {
        let users = self.transcript_room_users(room);
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        let mut participants: Vec<String> = Vec::new();
        for segment in self.transcript_scope(viewed).segments {
            let name = speaker_name(&segment.sender, &users);
            if !participants.iter().any(|known| known == &name) {
                participants.push(name);
            }
        }
        participants
    }

    /// "Export .md" click: snapshot of the displayed session, written outside
    /// the render to the download folder.
    pub(super) fn transcript_export(&mut self, cx: &mut Context<Self>) {
        let (account, room, session) = self.transcript_summary_parts();
        let (_, lines) = self.transcript_corpus_lines();
        if lines.is_empty() {
            return;
        }
        let voice_room = self.transcript_voice_room().unwrap_or_default();
        let room_name = self
            .rooms
            .iter()
            .find(|candidate| candidate.id == voice_room)
            .map(|candidate| candidate.name.clone())
            .unwrap_or_else(|| voice_room.clone());
        let participants = self.export_participants(&voice_room);
        let reference_ts = self.export_reference_ts(&voice_room);
        let summary = self
            .transcript_published_summary(&room, session.as_deref().unwrap_or_default())
            .map(|summary| summary.text)
            .or_else(|| {
                self.transcript_summary
                    .linked_result(&account, &room, session.as_deref())
                    .map(|result| result.text.clone())
            });
        let document = transcript_markdown(
            &room_name,
            &transcript_date(reference_ts),
            &participants,
            summary.as_deref(),
            &lines,
        );
        let file_name = export_file_name(&room_name, &export_date_iso(reference_ts));
        self.transcript_export.done = false;
        self.transcript_export.error = None;
        cx.notify();
        // Stored in the download folder without a question, like "Save"; the
        // line appears in the centre (downloads.rs). Harness probe: writes to
        // the imposed place, so that the content of the file can be checked.
        let forced_path = std::env::var_os("SION_GPUI_TEST_EXPORT_PATH").map(PathBuf::from);
        let dir = self.download_dir();
        let id = self.downloads.begin(
            super::downloads::DownloadKind::Transcript,
            &file_name,
            "",
            false,
        );
        // The disk write runs on the Tokio runtime of the backend, like the
        // other GPUI exports; the outcome comes back through a channel.
        let (written_tx, written_rx) = tokio::sync::oneshot::channel();
        self.backend.runtime.spawn(async move {
            let size = document.len() as u64;
            let written: Result<PathBuf, String> = match forced_path {
                Some(path) => std::fs::write(&path, document.as_bytes())
                    .map(|()| path)
                    .map_err(|error| error.to_string()),
                None => super::downloads::write_unique(&dir, &file_name, document.as_bytes())
                    .map_err(|error| error.to_string()),
            };
            let _ = written_tx.send(written.map(|path| (path, size)));
        });
        cx.spawn(async move |view, cx| {
            let Ok(written) = written_rx.await else {
                return;
            };
            let ok = written.is_ok();
            let _ = view.update(cx, |this, cx| {
                this.transcript_export.done = ok;
                this.transcript_export.error = written.as_ref().err().cloned();
                this.finish_download(id, written.map(Some), cx);
            });
            if ok {
                // Brief confirmation, without touching a more recent export.
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = view.update(cx, |this, cx| {
                    if this.transcript_export.done {
                        this.transcript_export.done = false;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{export_file_name, transcript_markdown};
    use crate::i18n::{args, t};

    fn lines() -> Vec<String> {
        vec![
            "[10:00] Alice : Bonjour".to_owned(),
            "[10:01] Bob : Salut".to_owned(),
        ]
    }

    #[test]
    fn markdown_has_title_participants_summary_and_lines() {
        let participants = vec!["Alice".to_owned(), "Bob".to_owned()];
        let document = transcript_markdown(
            "Salon Général",
            "22/11/2026",
            &participants,
            Some("Décisions prises."),
            &lines(),
        );
        assert!(document.starts_with(&format!(
            "# {} — Salon Général — 22/11/2026\n",
            t("transcript.title")
        )));
        assert!(document.contains(&args(
            "gpui.transcriptParticipants",
            &[("names", "Alice, Bob".to_owned())]
        )));
        assert!(document.contains(&format!("## {}\n\nDécisions prises.", t("transcript.summaryTab"))));
        assert!(document.contains(&format!("## {}\n\n[10:00] Alice : Bonjour", t("transcript.title"))));
        assert!(document.ends_with("[10:01] Bob : Salut\n"));
    }

    #[test]
    fn markdown_omits_empty_optional_blocks() {
        let document = transcript_markdown("Salon", "22/11/2026", &[], None, &lines());
        assert!(!document.contains("Participants"));
        assert!(!document.contains(&format!("## {}", t("transcript.summaryTab"))));
        assert!(document.contains(&format!("## {}", t("transcript.title"))));
        let blank_summary = transcript_markdown("Salon", "22/11/2026", &[], Some("  "), &lines());
        assert!(!blank_summary.contains(&format!("## {}", t("transcript.summaryTab"))));
    }

    #[test]
    fn file_name_keeps_accented_letters_and_digits() {
        assert_eq!(
            export_file_name("Salon Général 2", "2026-11-22"),
            "transcript-Salon-Général-2-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("réunion_équipe-1", "2026-11-22"),
            "transcript-réunion_équipe-1-2026-11-22.md"
        );
    }

    #[test]
    fn file_name_sanitizes_separators_and_path_like_names() {
        assert_eq!(
            export_file_name("a/b", "2026-11-22"),
            "transcript-a-b-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("..", "2026-11-22"),
            "transcript-salon-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("  ..  ", "2026-11-22"),
            "transcript-salon-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("a//b   c", "2026-11-22"),
            "transcript-a-b-c-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("🎉 fête", "2026-11-22"),
            "transcript-fête-2026-11-22.md"
        );
        assert_eq!(
            export_file_name("", "2026-11-22"),
            "transcript-salon-2026-11-22.md"
        );
    }
}
