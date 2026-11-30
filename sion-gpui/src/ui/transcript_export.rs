//! Export Markdown local de la session de transcription affichée.
//!
//! Le document reprend exactement le corpus de « Copier » (lignes déjà
//! formatées `[HH:MM] Nom : texte`) et y ajoute le compte-rendu local déjà
//! obtenu pour la session, s'il existe. Le clic fige un instantané, puis le
//! dialogue d'enregistrement natif et l'écriture disque s'exécutent hors du
//! rendu : annuler ne produit rien, un échec s'affiche sous les actions.

use super::*;
use crate::ui::transcripts::{speaker_name, transcript_date};
use std::path::PathBuf;
use std::time::Duration;

/// Retour visuel du bouton d'export et dernière erreur d'écriture.
#[derive(Clone, Debug, Default)]
pub(super) struct TranscriptExport {
    /// Export réussi, affiché brièvement sur le bouton.
    pub done: bool,
    /// Erreur d'écriture du dernier essai.
    pub error: Option<String>,
}

/// Document Markdown : titre, participants, résumé puis transcription.
pub(super) fn transcript_markdown(
    room_name: &str,
    date_label: &str,
    participants: &[String],
    summary: Option<&str>,
    lines: &[String],
) -> String {
    let mut document = format!(
        "# {} — {} — {}\n",
        t("transcript.exportTitle"),
        room_name.trim(),
        date_label.trim()
    );
    if !participants.is_empty() {
        document.push_str(&format!("\nParticipants : {}\n", participants.join(", ")));
    }
    if let Some(summary) = summary.map(str::trim).filter(|text| !text.is_empty()) {
        document.push_str("\n## Résumé\n\n");
        document.push_str(summary);
        document.push('\n');
    }
    document.push_str("\n## Transcription\n\n");
    for line in lines {
        document.push_str(line.trim_end());
        document.push('\n');
    }
    document
}

/// Nom de fichier proposé : `transcript-<salon>-<AAAA-MM-JJ>.md`.
pub(super) fn export_file_name(room: &str, date_iso: &str) -> String {
    format!("transcript-{}-{}.md", file_part(room), date_iso.trim())
}

/// Lettres (accents compris), chiffres, `-` et `_` survivent ; tout le reste
/// devient un seul `-`, et un nom vide retombe sur `salon`.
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
    /// Horodatage de référence du document : début de la session regardée,
    /// sinon première ligne du corpus (anciennes lignes sans id).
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

    /// Intervenants du corpus affiché, dans l'ordre d'apparition.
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

    /// Clic « Exporter .md » : instantané de la session affichée, puis
    /// dialogue natif et écriture hors du rendu. Annuler ne fait rien.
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
        // Sonde de harnais : écrit directement à l'emplacement imposé, sans
        // dialogue, pour que le contenu du fichier soit vérifiable.
        let forced_path = std::env::var_os("SION_GPUI_TEST_EXPORT_PATH").map(PathBuf::from);
        let filter = t("transcript.exportTitle").to_owned();
        // Le dialogue natif et l'écriture disque tournent sur le runtime Tokio
        // du backend, comme les autres exports GPUI : `rfd` y attend son
        // événement, alors que l'exécuteur GPUI n'a pas de réacteur. L'issue
        // revient par un canal ; seul son attente reste sur `cx.spawn`.
        let (written_tx, written_rx) = tokio::sync::oneshot::channel();
        self.backend.runtime.spawn(async move {
            let written: Option<Result<PathBuf, String>> = if let Some(path) = forced_path {
                Some(
                    std::fs::write(&path, document.as_bytes())
                        .map(|()| path)
                        .map_err(|error| error.to_string()),
                )
            } else {
                rfd::AsyncFileDialog::new()
                    .set_file_name(&file_name)
                    .add_filter(filter.as_str(), &["md"])
                    .save_file()
                    .await
                    .map(|file| {
                        let path = file.path().to_path_buf();
                        std::fs::write(&path, document.as_bytes())
                            .map(|()| path)
                            .map_err(|error| error.to_string())
                    })
            };
            // Annuler (None) est une issue normale : rien n'est écrit.
            let _ = written_tx.send(written);
        });
        cx.spawn(async move |view, cx| {
            let Ok(written) = written_rx.await else {
                return;
            };
            let Some(result) = written else {
                return;
            };
            let error = result.err();
            let ok = error.is_none();
            let _ = view.update(cx, |this, cx| {
                this.transcript_export.done = ok;
                this.transcript_export.error = error;
                cx.notify();
            });
            if ok {
                // Confirmation brève, sans toucher à un export plus récent.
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
    use crate::i18n::t;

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
            t("transcript.exportTitle")
        )));
        assert!(document.contains("Participants : Alice, Bob"));
        assert!(document.contains("## Résumé\n\nDécisions prises."));
        assert!(document.contains("## Transcription\n\n[10:00] Alice : Bonjour"));
        assert!(document.ends_with("[10:01] Bob : Salut\n"));
    }

    #[test]
    fn markdown_omits_empty_optional_blocks() {
        let document = transcript_markdown("Salon", "22/11/2026", &[], None, &lines());
        assert!(!document.contains("Participants"));
        assert!(!document.contains("## Résumé"));
        assert!(document.contains("## Transcription"));
        let blank_summary = transcript_markdown("Salon", "22/11/2026", &[], Some("  "), &lines());
        assert!(!blank_summary.contains("## Résumé"));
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
