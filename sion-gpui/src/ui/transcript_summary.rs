//! Compte-rendu local d'une session de transcription.
//!
//! La génération est un effet explicite : elle part au clic, jamais au rendu,
//! et jamais deux fois pour la même cible. L'id est réservé (`next_request`)
//! **avant** l'envoi et conservé avec le salon, la session et le compte ; une
//! réponse qui ne porte pas cet id est ignorée (ou consommée si l'id a été
//! retiré) pour qu'un résultat, une erreur ou une progression tardive ne se
//! peigne pas dans une autre session.
//!
//! Chaque session garde son compte-rendu dans un cache mémoire borné, scopé
//! compte + salon + session : rouvrir le volet ou recliquer « Voir le résumé »
//! relit le résultat sans nouvelle requête. Seuls une déconnexion, un
//! changement de compte ou un changement effectif de salon vocal vident ce
//! cache ; la fermeture du volet n'efface que la requête en vol.
//!
//! Le résultat s'ouvre dans un lecteur Markdown dédié, ancré au module,
//! large (≈ 680 px) et haut (≈ 70 % de la fenêtre), avec son propre
//! défilement, un titre, Copier, Fermer/Échap et un voile qui bloque les clics
//! derrière. Seul le vrai texte de `summary_text` est copiable ; le statut de
//! génération ne l'est jamais.

use super::*;
use crate::ui::transcripts::{legacy_key, localpart, transcript_clock, transcript_date};
use std::collections::VecDeque;

/// Largeur repère de la modale : le Markdown d'une réunion y tient sans être
/// comprimé, et la fenêtre la borne.
const READER_WIDTH: f32 = 760.;
/// En dessous, le lecteur reste utilisable mais ne descend pas sous la largeur
/// d'un volet latéral.
const READER_MIN_WIDTH: f32 = 320.;
/// Hauteur selon le viewport : une vraie surface de lecture, réellement
/// allouée (pas un `max_h`), donc son défilement fonctionne.
const READER_HEIGHT_RATIO: f32 = 0.80;
/// Plancher de hauteur du lecteur.
const READER_MIN_HEIGHT: f32 = 320.;
/// Un compte-rendu par session, six sessions récentes au plus pour ce compte.
const CACHE_LIMIT: usize = 6;
/// Un id terminé ou annulé reste consommé un moment : le moteur peut rendre un
/// `Failed`/`Completed` après coup et il ne doit pas tomber dans le routage
/// générique (erreur globale, progression d'un overlay).
const RETIRED_LIMIT: usize = 16;

/// Cible d'une génération : le compte, le salon **de session** (vocal pour le
/// legacy) et l'identifiant du corpus affiché au moment du clic. `Some("")`
/// désigne les anciennes lignes sans session ; `None` le Direct sans session
/// courante. Le salon texte actif n'entre jamais ici.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SummaryTarget {
    pub account: String,
    pub room: String,
    pub session: Option<String>,
}

impl SummaryTarget {
    fn matches(&self, account: &str, room: &str, session: Option<&str>) -> bool {
        self.account == account && self.room == room && self.session.as_deref() == session
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SummaryPhase {
    #[default]
    Idle,
    Downloading,
    Running,
}

#[derive(Clone, Debug)]
pub(super) struct SummaryResult {
    pub text: String,
    pub target: SummaryTarget,
}

/// Contexte figé au clic, nécessaire à la publication : session legacy ou
/// non, début de session, bornes du corpus et langue.
#[derive(Clone, Debug)]
struct SummaryContext {
    target: SummaryTarget,
    legacy: bool,
    started_at: i64,
    from_ts: i64,
    to_ts: i64,
    lang: String,
}

#[derive(Clone, Debug)]
struct PublishRequest {
    id: u64,
    target: SummaryTarget,
    payload: Value,
}

/// État du compte-rendu, indépendant de l'onglet et du corpus : une réponse
/// tardive ne modifie que ce bloc et le rendu décide s'il concerne la session
/// regardée.
#[derive(Default)]
pub(super) struct TranscriptSummary {
    request: Option<u64>,
    target: Option<SummaryTarget>,
    phase: SummaryPhase,
    percent: u64,
    /// Étape courante d'un résumé par parties (`summary-stage:2/4`).
    stage: Option<(u64, u64)>,
    error: Option<(String, SummaryTarget)>,
    /// Un résultat par cible (compte + salon + session), du plus ancien au
    /// plus récent, borné. Rouvrir une lecture ne régénère jamais.
    results: VecDeque<SummaryResult>,
    viewing: bool,
    retired: VecDeque<u64>,
    /// Contexte du clic (publication éventuelle), effacé avec la cible.
    context: Option<SummaryContext>,
    /// Publication en vol dans le salon de session, son erreur et le dernier
    /// payload (bouton « Réessayer » sans recalcul).
    publish: Option<PublishRequest>,
    publish_error: Option<(String, SummaryTarget)>,
    publish_payload: Option<(SummaryTarget, Value)>,
}

impl TranscriptSummary {
    pub(super) fn is_busy(&self) -> bool {
        self.request.is_some()
    }

    fn is_current(&self, id: u64) -> bool {
        self.request == Some(id)
    }

    fn is_retired(&self, id: u64) -> bool {
        self.retired.contains(&id)
    }

    fn retire(&mut self, id: u64) {
        if self.retired.contains(&id) {
            return;
        }
        self.retired.push_back(id);
        while self.retired.len() > RETIRED_LIMIT {
            self.retired.pop_front();
        }
    }

    /// Réserve l'id avant l'envoi. Un second clic pendant le vol est refusé :
    /// le moteur ne doit pas recevoir deux demandes, ni rendre deux `Failed`.
    /// Une cible qui possède déjà un compte-rendu n'est jamais recalculée :
    /// le clic doit rouvrir la lecture, pas relancer le modèle.
    fn begin(&mut self, id: u64, target: SummaryTarget) -> bool {
        if self.is_busy() || self.has_result(&target) {
            return false;
        }
        self.request = Some(id);
        self.target = Some(target);
        self.phase = SummaryPhase::Running;
        self.percent = 0;
        self.stage = None;
        self.error = None;
        self.viewing = true;
        self.context = None;
        self.publish_error = None;
        true
    }

    fn set_context(&mut self, context: SummaryContext) {
        self.context = Some(context);
    }

    /// Réserve l'envoi du résumé dans son salon de session. Un seul envoi en
    /// vol ; le payload est conservé pour « Réessayer » en cas d'échec.
    fn begin_publish(&mut self, id: u64, target: SummaryTarget, payload: Value) -> bool {
        if self.publish.is_some() {
            return false;
        }
        self.publish = Some(PublishRequest {
            id,
            target: target.clone(),
            payload: payload.clone(),
        });
        self.publish_payload = Some((target, payload));
        self.publish_error = None;
        true
    }

    fn publish_succeeded(&mut self, id: u64) -> Option<(SummaryTarget, Value)> {
        if self.publish.as_ref().map(|publish| publish.id) != Some(id) {
            return None;
        }
        let publish = self.publish.take()?;
        self.publish_error = None;
        Some((publish.target, publish.payload))
    }

    fn publish_failed(&mut self, id: u64, message: String) -> bool {
        if self.publish.as_ref().map(|publish| publish.id) != Some(id) {
            return false;
        }
        let publish = self.publish.take();
        if let Some(publish) = publish {
            self.publish_error = Some((message, publish.target));
        }
        true
    }

    pub(super) fn publish_error_for(
        &self,
        account: &str,
        room: &str,
        session: Option<&str>,
    ) -> Option<&str> {
        self.publish_error
            .as_ref()
            .filter(|(_, target)| target.matches(account, room, session))
            .map(|(message, _)| message.as_str())
    }

    fn retry_publish(&mut self, id: u64) -> Option<(SummaryTarget, Value)> {
        let (target, payload) = self.publish_payload.clone()?;
        if self.publish.is_some() {
            return None;
        }
        if !self.begin_publish(id, target.clone(), payload.clone()) {
            return None;
        }
        Some((target, payload))
    }

    /// Abandon explicite : l'id passe en consommé et l'état en vol est effacé.
    /// Le dernier résultat reste en mémoire, mais la carte se referme.
    fn cancel(&mut self) -> Option<u64> {
        let id = self.request.take()?;
        self.retire(id);
        self.phase = SummaryPhase::Idle;
        self.percent = 0;
        self.viewing = false;
        Some(id)
    }

    /// Déconnexion, changement de compte ou changement effectif de salon
    /// vocal : rien du précédent ne doit survivre, cache compris.
    fn reset(&mut self) -> Option<u64> {
        let id = self.request.take();
        if let Some(id) = id {
            self.retire(id);
        }
        self.target = None;
        self.phase = SummaryPhase::Idle;
        self.percent = 0;
        self.error = None;
        self.results.clear();
        self.viewing = false;
        self.context = None;
        self.publish = None;
        self.publish_error = None;
        self.publish_payload = None;
        id
    }

    /// Fermeture du volet Transcription : la requête en vol est abandonnée,
    /// mais les compte-rendus déjà obtenus restent en cache pour la
    /// réouverture. Aucun résultat n'est perdu, aucune requête ne survit.
    fn panel_closed(&mut self) -> Option<u64> {
        let id = self.request.take();
        if let Some(id) = id {
            self.retire(id);
        }
        self.phase = SummaryPhase::Idle;
        self.percent = 0;
        self.viewing = false;
        id
    }

    fn has_result(&self, target: &SummaryTarget) -> bool {
        self.results
            .iter()
            .any(|result| result.target == *target)
    }

    /// Enregistre un résultat unique par cible ; les plus anciens sortent quand
    /// le cache atteint sa borne.
    fn store_result(&mut self, result: SummaryResult) {
        self.results
            .retain(|existing| existing.target != result.target);
        self.results.push_back(result);
        while self.results.len() > CACHE_LIMIT {
            self.results.pop_front();
        }
    }

    /// Une progression n'est acceptée que pour l'id réservé. Une opération
    /// inconnue avec notre id est consommée sans changer la phase.
    fn progress(&mut self, id: u64, operation: &str, percent: u64) -> bool {
        if !self.is_current(id) {
            return false;
        }
        if let Some(stage) = operation
            .strip_prefix("summary-stage:")
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(stage, total)| Some((stage.parse().ok()?, total.parse().ok()?)))
            .filter(|&(stage, total): &(u64, u64)| stage >= 1 && stage <= total)
        {
            self.stage = Some(stage);
            self.phase = SummaryPhase::Running;
            return true;
        }
        let asset = operation == "llama-install-progress" || operation == "summary-model-progress";
        if !asset {
            return true;
        }
        self.percent = percent.min(100);
        // Une phase d'assets terminée rend la main à la génération ; si un
        // second asset manque, son premier événement rebascule en
        // téléchargement.
        self.phase = if self.percent >= 100 {
            SummaryPhase::Running
        } else {
            SummaryPhase::Downloading
        };
        true
    }

    /// Termine la demande. Le résultat est toujours lié à la cible du clic ;
    /// `viewing` ne s'ouvre que si la session regardée est encore la sienne.
    fn complete(
        &mut self,
        id: u64,
        text: String,
        account: &str,
        room: &str,
        session: Option<&str>,
    ) -> bool {
        if !self.is_current(id) {
            return false;
        }
        let Some(target) = self.target.clone() else {
            return false;
        };
        self.request = None;
        self.retire(id);
        self.phase = SummaryPhase::Idle;
        self.percent = 0;
        if text.trim().is_empty() {
            self.error = Some((t("gpui.ui.empty_summary").to_owned(), target));
            self.viewing = true;
            return true;
        }
        self.error = None;
        self.viewing = target.matches(account, room, session);
        self.store_result(SummaryResult { text, target });
        true
    }

    fn fail(&mut self, id: u64, message: String) -> bool {
        if !self.is_current(id) {
            return false;
        }
        let Some(target) = self.target.clone() else {
            return false;
        };
        self.request = None;
        self.retire(id);
        self.phase = SummaryPhase::Idle;
        self.percent = 0;
        self.error = Some((message, target));
        self.viewing = true;
        true
    }

    fn active(&self) -> bool {
        self.request.is_some()
            || self.viewing
            || self.error.is_some()
            || !self.results.is_empty()
    }

    pub(super) fn linked_result(
        &self,
        account: &str,
        room: &str,
        session: Option<&str>,
    ) -> Option<&SummaryResult> {
        self.results
            .iter()
            .rev()
            .find(|result| result.target.matches(account, room, session))
    }

    pub(super) fn linked_error(
        &self,
        account: &str,
        room: &str,
        session: Option<&str>,
    ) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|(_, target)| target.matches(account, room, session))
            .map(|(message, _)| message.as_str())
    }

    fn linked_text(&self, account: &str, room: &str, session: Option<&str>) -> Option<&str> {
        self.linked_result(account, room, session)
            .map(|result| result.text.as_str())
    }

    pub(super) fn busy_for(&self, account: &str, room: &str, session: Option<&str>) -> bool {
        self.request.is_some()
            && self
                .target
                .as_ref()
                .is_some_and(|target| target.matches(account, room, session))
    }

    /// `(téléchargement en cours, pourcentage)` quand une demande est en vol.
    /// État brut de la progression (téléchargement ?, pourcentage), pour
    /// les tests d'état.
    #[cfg(test)]
    fn progress_label(&self) -> Option<(bool, u64)> {
        self.request
            .map(|_| (self.phase == SummaryPhase::Downloading, self.percent))
    }

    /// Libellé de la demande en vol : téléchargement des actifs, partie en
    /// cours d'un long résumé, synthèse finale, ou passe unique.
    pub(super) fn progress_text(&self) -> Option<String> {
        self.request?;
        Some(match (self.phase, self.stage) {
            (SummaryPhase::Downloading, _) => {
                format!("{} {} %", t("transcript.summaryDownloading"), self.percent)
            }
            (_, Some((stage, total))) if total > 1 && stage == total => {
                t("gpui.ui.summary_final_stage").to_owned()
            }
            (_, Some((stage, total))) if total > 1 => t_args(
                "gpui.ui.summary_stage",
                &[("current", stage.to_string()), ("total", total.to_string())],
            ),
            _ => t("transcript.summarizing").to_owned(),
        })
    }

    pub(super) fn is_open_for(&self, account: &str, room: &str, session: Option<&str>) -> bool {
        self.viewing
            && self
                .target
                .as_ref()
                .is_some_and(|target| target.matches(account, room, session))
    }

    /// Ouvre la lecture d'un résumé publié, sans génération ni résultat local.
    fn open_published(&mut self, target: SummaryTarget) -> bool {
        if !self.viewing || self.target.as_ref() != Some(&target) {
            self.target = Some(target);
        }
        self.viewing = true;
        true
    }

    fn can_retry(&self, account: &str, room: &str, session: Option<&str>) -> bool {
        !self.is_busy() && self.linked_error(account, room, session).is_some()
    }

    fn retry_target(&self) -> Option<&SummaryTarget> {
        self.target.as_ref()
    }

    fn set_viewing(
        &mut self,
        want: bool,
        account: &str,
        room: &str,
        session: Option<&str>,
    ) -> bool {
        if want {
            // Ouvrir une lecture n'est possible que pour la cible réellement
            // affichée, qu'elle vienne d'une requête en vol, d'une erreur ou
            // du cache. La cible de lecture suit alors cette session.
            let scope = SummaryTarget {
                account: account.to_owned(),
                room: room.to_owned(),
                session: session.map(str::to_owned),
            };
            let available = self.has_result(&scope)
                || self.error.as_ref().is_some_and(|(_, target)| *target == scope)
                || (self.request.is_some() && self.target.as_ref() == Some(&scope));
            if !available {
                return false;
            }
            self.target = Some(scope);
            self.viewing = true;
            return true;
        }
        if self
            .target
            .as_ref()
            .is_none_or(|target| !target.matches(account, room, session))
        {
            return false;
        }
        self.viewing = false;
        true
    }

    fn hide(&mut self) {
        self.viewing = false;
    }
}

impl SionApp {
    /// Salon vocal et identifiant du corpus réellement affiché. `Some("")`
    /// désigne le détail des anciennes lignes ; `None` le Direct sans session.
    /// La liste d'historique (aucun détail ouvert) n'a pas de corpus.
    /// Salon cible, id de session et caractère legacy du corpus réellement
    /// affiché. `Some("")` pour les anciennes lignes sans session ; le salon
    /// d'une réunion v2 est son salon de session (jamais le vocal).
    fn transcript_summary_scope(&self) -> Option<(String, Option<String>, bool)> {
        let voice = self.transcript_voice_room()?;
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        if self.transcript_tab_history && viewed.is_none() {
            return None;
        }
        if viewed == Some("") {
            return Some((voice, Some(String::new()), true));
        }
        let scope = self.transcript_scope(viewed);
        if scope.session.is_empty() {
            return None;
        }
        let room = if scope.room.is_empty() {
            voice
        } else {
            scope.room.clone()
        };
        Some((room, Some(scope.session), scope.legacy))
    }

    pub(super) fn transcript_summary_parts(&self) -> (String, String, Option<String>) {
        let account = self.user_id().to_owned();
        match self.transcript_summary_scope() {
            Some((room, session, _)) => (account, room, session),
            None => (account, String::new(), None),
        }
    }

    /// Bornes du corpus et début de session pour le payload publié. Une
    /// session v2 prend son début du marqueur lié ; le legacy de son `start`.
    fn transcript_publish_context(
        &self,
        room: &str,
        session: &str,
        legacy: bool,
    ) -> (i64, i64, i64) {
        let viewed = if legacy {
            if session.is_empty() {
                Some(String::new())
            } else {
                Some(crate::ui::transcripts::legacy_key(session))
            }
        } else {
            None
        };
        let voice = self.transcript_voice_room().unwrap_or_default();
        let voice_model = self.transcript_model(&voice);
        let scope = if legacy {
            self.transcript_scope(viewed.as_deref())
        } else {
            self.transcript_scope(Some(room))
        };
        let now = chrono::Utc::now().timestamp_millis();
        let from_ts = scope
            .segments
            .first()
            .map(|segment| segment.t0)
            .unwrap_or(now);
        let to_ts = scope.segments.last().map(|segment| segment.t0).unwrap_or(now);
        let started_at = if legacy {
            voice_model
                .sessions
                .iter()
                .find(|candidate| candidate.id == session)
                .map(|candidate| candidate.ts)
        } else {
            self.transcript_entry(&voice, room)
                .map(|entry| entry.started_at)
        }
        .unwrap_or(from_ts);
        (started_at, from_ts, to_ts)
    }

    /// Clic « Résumer » : corpus de la liste affichée, id réservé avant envoi,
    /// langue de l'interface lue au code courant. Jamais au rendu, et jamais
    /// sur une session qui possède déjà son compte-rendu : ce clic rouvre la
    /// lecture, sans requête.
    pub(super) fn summarize_transcript(&mut self, cx: &mut Context<Self>) {
        if self.transcript_summary.is_busy() {
            self.preview_transcript_summary_state("refused-busy");
            return;
        }
        let Some((room, session, legacy)) = self.transcript_summary_scope() else {
            return;
        };
        let account = self.user_id().to_owned();
        if account.is_empty() {
            return;
        }
        let target = SummaryTarget {
            account: account.clone(),
            room: room.clone(),
            session: session.clone(),
        };
        // Un résumé publié existe déjà : le clic l'ouvre, sans régénération.
        let published = self
            .transcript_published_summary(&room, session.as_deref().unwrap_or_default())
            .is_some();
        if published {
            self.transcript_summary.open_published(target);
            self.preview_transcript_summary_state("view");
            cx.notify();
            return;
        }
        // Garde de production, pas seulement de rendu : la cible a déjà un
        // résultat lié, donc aucune requête ne part et la lecture s'ouvre.
        if self
            .transcript_summary
            .linked_result(&account, &room, session.as_deref())
            .is_some()
        {
            if self
                .transcript_summary
                .set_viewing(true, &account, &room, session.as_deref())
            {
                self.preview_transcript_summary_state("view");
                cx.notify();
            }
            return;
        }
        let (_, lines) = self.transcript_corpus_lines();
        if lines.is_empty() {
            return;
        }
        let id = self.next_request();
        if !self.transcript_summary.begin(id, target.clone()) {
            return;
        }
        let session_id = session.unwrap_or_default();
        let (started_at, from_ts, to_ts) =
            self.transcript_publish_context(&room, &session_id, legacy);
        let context = SummaryContext {
            target: target.clone(),
            legacy,
            started_at,
            from_ts,
            to_ts,
            lang: crate::i18n::language().to_owned(),
        };
        self.transcript_summary.set_context(context);
        self.dispatch_transcript_summary(id, target, lines, cx);
    }

    /// Relance explicite après un échec, sur la cible conservée au clic. La
    /// vue doit toujours montrer cette session, sinon le clic ne fait rien.
    pub(super) fn transcript_summary_retry(&mut self, cx: &mut Context<Self>) {
        if self.transcript_summary.is_busy() {
            self.preview_transcript_summary_state("refused-busy");
            return;
        }
        let (account, room, session) = self.transcript_summary_parts();
        if !self
            .transcript_summary
            .can_retry(&account, &room, session.as_deref())
        {
            return;
        }
        let Some(target) = self.transcript_summary.retry_target().cloned() else {
            return;
        };
        let (_, lines) = self.transcript_corpus_lines();
        if lines.is_empty() {
            return;
        }
        let id = self.next_request();
        if !self.transcript_summary.begin(id, target.clone()) {
            return;
        }
        let legacy = self.transcript_voice_room().as_deref() == Some(target.room.as_str());
        let session_id = target.session.clone().unwrap_or_default();
        let (started_at, from_ts, to_ts) =
            self.transcript_publish_context(&target.room, &session_id, legacy);
        self.transcript_summary.set_context(SummaryContext {
            target: target.clone(),
            legacy,
            started_at,
            from_ts,
            to_ts,
            lang: crate::i18n::language().to_owned(),
        });
        self.dispatch_transcript_summary(id, target, lines, cx);
    }

    fn dispatch_transcript_summary(
        &mut self,
        id: u64,
        target: SummaryTarget,
        lines: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let lang = crate::i18n::language().to_owned();
        let transcript = lines.join("\n");
        #[cfg(not(debug_assertions))]
        let _ = target;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Même fichier qu'avant pour le harnais existant (session +
            // transcript), enrichi de l'id et de la cible corrélée.
            let _ = crate::config::private_write(
                &self
                    .backend
                    .directory
                    .join("preview-transcript-summary.json"),
                json!({
                    "action": "dispatch",
                    "request": id,
                    "room": target.room.clone(),
                    "session": target.session.clone(),
                    "account": target.account.clone(),
                    "lang": lang,
                    "lines": lines.len(),
                    "transcript": transcript,
                })
                .to_string()
                .as_bytes(),
            );
            self.preview_transcript_summary_state("dispatch");
            cx.notify();
            return;
        }
        self.backend.dispatch(Action::Native {
            id,
            command: "transcript-summarize".into(),
            fields: json!({ "transcript": transcript, "lang": lang }),
        });
        cx.notify();
    }

    /// Interception avant le routage générique : une réponse corrélée à l'id
    /// réservé ne doit jamais écrire dans `self.error` ni dans un overlay.
    /// Après une génération locale réussie d'une session v2, publie le résumé
    /// dans son salon de session. Le legacy reste local : aucun événement
    /// n'est jamais envoyé dans le salon vocal pour une ancienne session.
    fn publish_transcript_summary_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(context) = self.transcript_summary.context.clone() else {
            return;
        };
        if context.legacy {
            return;
        }
        let Some(session) = context
            .target
            .session
            .clone()
            .filter(|session| !session.is_empty())
        else {
            return;
        };
        let complete = crate::ui::transcripts::summary_complete(
            self.transcript_joined_at(),
            context.started_at,
        );
        let payload = crate::ui::transcripts::summary_payload(
            &session,
            text,
            &context.lang,
            complete,
            context.from_ts,
            context.to_ts,
            chrono::Utc::now().timestamp_millis(),
        );
        let id = self.next_request();
        if !self
            .transcript_summary
            .begin_publish(id, context.target.clone(), payload.clone())
        {
            return;
        }
        self.dispatch_summary_publish(id, context.target.room, session, payload, cx);
    }

    fn transcript_joined_at(&self) -> Option<i64> {
        #[cfg(feature = "native-voice")]
        {
            self.voice.transcript_joined_at
        }
        #[cfg(not(feature = "native-voice"))]
        {
            None
        }
    }

    fn dispatch_summary_publish(
        &mut self,
        id: u64,
        room: String,
        session: String,
        payload: Value,
        cx: &mut Context<Self>,
    ) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = crate::config::private_write(
                &self
                    .backend
                    .directory
                    .join("preview-transcript-summary-publish.json"),
                json!({
                    "action": "publish",
                    "request": id,
                    "room": room,
                    "session": session,
                    "type": "com.sion.transcript.summary",
                    "payload": payload,
                })
                .to_string()
                .as_bytes(),
            );
            self.preview_transcript_summary_state("publish");
            cx.notify();
            return;
        }
        self.backend.dispatch(Action::PublishTranscriptSummary {
            request: id,
            room,
            session,
            payload,
        });
        cx.notify();
    }

    /// Réponse corrélée de l'envoi : succès (le résumé publié devient
    /// immédiatement lisible, sans attendre l'écho) ou échec (le résultat
    /// local reste lisible, « Réessayer » republie le même payload).
    pub(super) fn transcript_summary_published(
        &mut self,
        request: u64,
        room: &str,
        session: &str,
        result: Result<(), String>,
    ) -> bool {
        match result {
            Ok(()) => {
                if let Some((_, payload)) = self.transcript_summary.publish_succeeded(request) {
                    let sender = self.user_id().to_owned();
                    let entries = self.transcripts.entry(room.to_owned()).or_default();
                    let event_id = format!("$local-transcript-summary-{request}");
                    if !entries.iter().any(|event| event.event_id == event_id) {
                        entries.push(sion_matrix::EvenementSion {
                            salon: room.to_owned(),
                            event_id,
                            type_: "com.sion.transcript.summary".to_owned(),
                            sender,
                            ts: chrono::Utc::now().timestamp_millis(),
                            content: payload,
                        });
                        if entries.len() > 2000 {
                            entries.drain(..entries.len() - 2000);
                        }
                    }
                }
                let _ = session;
                self.preview_transcript_summary_state("published");
                true
            }
            Err(message) => {
                self.transcript_summary.publish_failed(request, message);
                self.preview_transcript_summary_state("publish-failed");
                true
            }
        }
    }

    /// « Réessayer » sous le résumé : republie le payload conservé, sans
    /// relancer le modèle et sans perdre le résultat local.
    pub(super) fn transcript_summary_republish(&mut self, cx: &mut Context<Self>) {
        let (account, room, session) = self.transcript_summary_parts();
        if self
            .transcript_summary
            .publish_error_for(&account, &room, session.as_deref())
            .is_none()
        {
            return;
        }
        let id = self.next_request();
        let Some((target, payload)) = self.transcript_summary.retry_publish(id) else {
            return;
        };
        if !target.matches(&account, &room, session.as_deref()) {
            return;
        }
        let session = target.session.clone().unwrap_or_default();
        self.dispatch_summary_publish(id, target.room, session, payload, cx);
    }

    pub(super) fn transcript_summary_event(
        &mut self,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            Event::Progress {
                id,
                operation,
                percent,
            } => {
                if self.transcript_summary.is_retired(*id) {
                    self.preview_transcript_summary_state("late-progress");
                    return true;
                }
                if !self.transcript_summary.is_current(*id) {
                    return false;
                }
                self.transcript_summary.progress(*id, operation, *percent);
                self.preview_transcript_summary_state("progress");
                true
            }
            Event::Completed { id, data } => {
                if self.transcript_summary.is_retired(*id) {
                    self.preview_transcript_summary_state("late-completed");
                    return true;
                }
                if !self.transcript_summary.is_current(*id) {
                    return false;
                }
                let text = data["summary_text"].as_str().unwrap_or_default().to_owned();
                let (account, room, session) = self.transcript_summary_parts();
                let finished = self.transcript_summary.complete(
                    *id,
                    text.clone(),
                    &account,
                    &room,
                    session.as_deref(),
                );
                if finished {
                    // Publication dans le salon de session (jamais le vocal,
                    // jamais `m.room.message`) ; le legacy reste local.
                    self.publish_transcript_summary_text(&text, cx);
                }
                self.preview_transcript_summary_state("completed");
                true
            }
            Event::Failed {
                id: Some(id),
                message,
            } => {
                if self.transcript_summary.is_retired(*id) {
                    self.preview_transcript_summary_state("late-failed");
                    return true;
                }
                if !self.transcript_summary.is_current(*id) {
                    return false;
                }
                self.transcript_summary.fail(*id, message.clone());
                self.preview_transcript_summary_state("failed");
                true
            }
            _ => false,
        }
    }

    pub(super) fn transcript_summary_close(&mut self, cx: &mut Context<Self>) {
        let (account, room, session) = self.transcript_summary_parts();
        if self
            .transcript_summary
            .busy_for(&account, &room, session.as_deref())
        {
            if let Some(id) = self.transcript_summary.cancel() {
                self.dispatch_transcript_summary_cancel(id);
            }
        } else {
            self.transcript_summary.hide();
        }
        self.preview_transcript_summary_state("close");
        cx.notify();
    }

    pub(super) fn transcript_summary_view(&mut self, want: bool, cx: &mut Context<Self>) {
        let (account, room, session) = self.transcript_summary_parts();
        if want
            && !room.is_empty()
            && self
                .transcript_published_summary(&room, session.as_deref().unwrap_or_default())
                .is_some()
        {
            self.transcript_summary.open_published(SummaryTarget {
                account,
                room,
                session,
            });
            self.preview_transcript_summary_state("view");
            cx.notify();
            return;
        }
        if self
            .transcript_summary
            .set_viewing(want, &account, &room, session.as_deref())
        {
            self.preview_transcript_summary_state(if want { "view" } else { "hide" });
            cx.notify();
        }
    }

    /// La carte n'existe que dans le module Transcription visible.
    fn transcript_summary_panel_visible(&self) -> bool {
        self.preferences
            .panels
            .iter()
            .any(|panel| panel == "transcription")
    }

    /// La carte est-elle visible pour la session regardée ? Sert à Échap.
    pub(super) fn transcript_summary_open(&self) -> bool {
        if !self.transcript_summary.active() || !self.transcript_summary_panel_visible() {
            return false;
        }
        let (account, room, session) = self.transcript_summary_parts();
        self.transcript_summary
            .is_open_for(&account, &room, session.as_deref())
    }

    /// Ne copie que le résultat réel de la session affichée ; un statut, une
    /// erreur ou le placeholder de génération n'atteint jamais le presse-papier.
    pub(super) fn transcript_summary_copy(&mut self, cx: &mut Context<Self>) {
        let (account, room, session) = self.transcript_summary_parts();
        let text = self
            .transcript_published_summary(&room, session.as_deref().unwrap_or_default())
            .map(|summary| summary.text)
            .or_else(|| {
                self.transcript_summary
                    .linked_text(&account, &room, session.as_deref())
                    .map(str::to_owned)
            });
        let Some(text) = text else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
        self.notice = Some((t("auth.copied").into(), std::time::Instant::now()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = crate::config::private_write(
                &self
                    .backend
                    .directory
                    .join("preview-transcript-summary-copy.json"),
                json!({
                    "text": text,
                    "room": room,
                    "session": session,
                    "account": account,
                })
                .to_string()
                .as_bytes(),
            );
        }
        self.preview_transcript_summary_state("copy");
        cx.notify();
    }

    /// Déconnexion ou changement effectif de salon vocal.
    pub(super) fn transcript_summary_reset(&mut self) {
        if let Some(id) = self.transcript_summary.reset() {
            self.dispatch_transcript_summary_cancel(id);
        }
        self.preview_transcript_summary_state("reset");
    }

    /// Fermeture du volet Transcription : la génération en vol est annulée,
    /// les compte-rendus déjà obtenus restent en cache et reviennent à la
    /// réouverture du volet (une lecture ne régénère jamais).
    pub(super) fn transcript_summary_panel_closed(&mut self) {
        if let Some(id) = self.transcript_summary.panel_closed() {
            self.dispatch_transcript_summary_cancel(id);
        }
        self.preview_transcript_summary_state("panel-closed");
    }

    fn dispatch_transcript_summary_cancel(&self, id: u64) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            return;
        }
        self.backend.dispatch(Action::Native {
            id,
            command: "cancel".into(),
            fields: json!({ "request": format!("gpui-native-{id}") }),
        });
    }

    /// Sonde de harnais : état corrélé, sans exposer le transcript complet.
    #[cfg(debug_assertions)]
    fn preview_transcript_summary_state(&self, action: &str) {
        if !self.preview_mode {
            return;
        }
        // Le résultat lu est celui de la cible courante (celle de la dernière
        // requête ou de la lecture ouverte), jamais le plus récent du cache.
        let current = self.transcript_summary.target.as_ref().and_then(|target| {
            self.transcript_summary
                .results
                .iter()
                .rev()
                .find(|result| result.target == *target)
        });
        let viewing_scope = self.transcript_summary.target.as_ref().map(|target| json!({
            "account": target.account.clone(),
            "room": target.room.clone(),
            "session": target.session.clone(),
        }));
        let value = json!({
            "action": action,
            "request": self.transcript_summary.request,
            "target": viewing_scope,
            "phase": match self.transcript_summary.phase {
                SummaryPhase::Idle => "idle",
                SummaryPhase::Downloading => "downloading",
                SummaryPhase::Running => "running",
            },
            "percent": self.transcript_summary.percent,
            "viewing": self.transcript_summary.viewing,
            "error": self.transcript_summary.error.as_ref().map(|(message, _)| message.clone()),
            "result_chars": current.map(|result| result.text.chars().count()),
            "result_session": current.map(|result| result.target.session.clone()),
            "cached": self.transcript_summary.results.len(),
            "retired": self.transcript_summary.retired.iter().copied().collect::<Vec<_>>(),
        });
        let _ = crate::config::private_write(
            &self
                .backend
                .directory
                .join("preview-transcript-summary-state.json"),
            value.to_string().as_bytes(),
        );
    }

    #[cfg(not(debug_assertions))]
    fn preview_transcript_summary_state(&self, _action: &str) {}

    /// Carte ancrée au module, peinte à la racine (la bande de 100 px et le
    /// scroller de la colonne d'outils la rogneraient sinon). Elle ne remplace
    /// ni l'onglet Direct ni l'Historique.
    pub(super) fn render_transcript_summary(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.transcript_summary.active() {
            self.forget_preview_bounds("transcript-summary-");
            return div().into_any_element();
        }
        // Module replié (disposition ou panneau fermé) : la carte ne flotte
        // pas sur le chat.
        if !self.transcript_summary_panel_visible() {
            self.forget_preview_bounds("transcript-summary-");
            return div().into_any_element();
        }
        // Une modale ou les Paramètres ouverts passent devant : la carte ne
        // doit pas flotter au-dessus d'une autre surface.
        if self.overlay.is_some() || self.image_gallery.is_some() {
            self.forget_preview_bounds("transcript-summary-");
            return div().into_any_element();
        }
        let Some((room, session, _legacy)) = self.transcript_summary_scope() else {
            self.forget_preview_bounds("transcript-summary-");
            return div().into_any_element();
        };
        let published = self
            .transcript_published_summary(&room, session.as_deref().unwrap_or_default());
        let account = self.user_id().to_owned();
        if !self
            .transcript_summary
            .is_open_for(&account, &room, session.as_deref())
        {
            self.forget_preview_bounds("transcript-summary-");
            return div().into_any_element();
        }
        let p = self.palette;
        let viewport = window.viewport_size();
        let view_width = f32::from(viewport.width);
        let view_height = f32::from(viewport.height);
        // Surface de lecture réelle : largeur repère bornée par la fenêtre,
        // hauteur allouée (pas un maximum) sur ~70 % du viewport.
        // Vraie modale : centrée sur un voile assombri, comme les autres
        // dialogues de l'app (plus une carte collée au volet qui chevauchait
        // le chat et le module).
        let width = READER_WIDTH
            .min((view_width - 64.).max(240.))
            .max(READER_MIN_WIDTH.min((view_width - 32.).max(240.)));
        let max_height = (view_height - 32.).max(240.);
        let height = (view_height * READER_HEIGHT_RATIO).clamp(READER_MIN_HEIGHT.min(max_height), max_height);
        // Sous-titre : date et plage horaire de la session résumée.
        let range = self.transcript_voice_room().and_then(|voice_room| {
            // Historique : la clé est celle de la session ouverte ; Direct :
            // le salon de session, ou la clé legacy de la session v1.
            let key = if self.transcript_tab_history {
                self.transcript_viewed.clone()?
            } else if _legacy {
                legacy_key(session.as_deref().unwrap_or_default())
            } else {
                room.clone()
            };
            self.transcript_entry(&voice_room, &key).map(|entry| {
                let end = entry
                    .ended_at
                    .map(|end| format!("–{}", transcript_clock(end)))
                    .unwrap_or_default();
                format!(
                    "{} · {}{}",
                    transcript_date(entry.started_at),
                    transcript_clock(entry.started_at),
                    end
                )
            })
        });

        let busy = self
            .transcript_summary
            .busy_for(&account, &room, session.as_deref());
        let linked = self
            .transcript_summary
            .linked_result(&account, &room, session.as_deref())
            .is_some()
            || published.is_some();
        let error = self
            .transcript_summary
            .linked_error(&account, &room, session.as_deref())
            .map(str::to_owned);
        // Sondes conditionnelles : un rectangle ne doit pas survivre au
        // contrôle qu'il décrivait.
        if !linked {
            self.forget_preview_bounds("transcript-summary-copy");
            self.forget_preview_bounds("transcript-summary-markdown");
        }
        if !busy {
            self.forget_preview_bounds("transcript-summary-progress");
        }
        if error.is_none() {
            self.forget_preview_bounds("transcript-summary-error");
            self.forget_preview_bounds("transcript-summary-retry");
        }

        let mut title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t("gpui.ui.local_summary")),
            );
        if let Some(range) = range {
            title = title.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(range),
            );
        }
        let mut header = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(20.))
            .py(px(14.))
            .border_b_1()
            .border_color(p.outline_variant)
            .child(title);
        let close_tip = if busy {
            t("transcript.cancel")
        } else {
            t("chat.close")
        };
        header = header.child(
            self.bare_control(
                "transcript-summary-close",
                UiAction::TranscriptSummaryClose,
                cx,
            )
            .w(px(28.))
            .h(px(28.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.muted)
            .hover(|style| style.bg(p.highest))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(close_tip).build(window, cx)
            })
            .child(Icon::new(IconName::X).size(px(15.)))
            .child(self.record_bounds("transcript-summary-close")),
        );

        let body = if let Some(label) = self.transcript_summary.progress_text().filter(|_| busy) {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .p(px(22.))
                .text_size(px(13.))
                .line_height(relative(1.5))
                .text_color(p.muted)
                .child(label)
                .child(self.record_bounds("transcript-summary-progress"))
                .into_any_element()
        } else if let Some(error) = error {
            let retry = self
                .bare_control(
                    "transcript-summary-retry",
                    UiAction::TranscriptSummaryRetry,
                    cx,
                )
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(p.highest)
                .text_color(p.text)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|style| style.bg(p.high))
                .child(t("gpui.ui.voice_reference_retry"))
                .child(self.record_bounds("transcript-summary-retry"));
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .p(px(22.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .text_size(px(13.))
                .line_height(relative(1.5))
                .text_color(p.error)
                .child(error)
                .child(self.record_bounds("transcript-summary-error"))
                .child(retry)
                .into_any_element()
        } else if let Some((text, meta)) = published
            .as_ref()
            .map(|summary| (summary.text.clone(), Some(summary.clone())))
            .or_else(|| {
                self.transcript_summary
                    .linked_result(&account, &room, session.as_deref())
                    .map(|result| (result.text.clone(), None))
            })
        {
            // `flex_1` + `min_h_0` : la zone reçoit la hauteur réelle du
            // lecteur et défile ; un `max_h` ne l'allouait pas.
            let mut area = div()
                .id("transcript-summary-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(24.))
                        .py(px(18.))
                        .child(
                            TextView::markdown("transcript-summary-markdown", text)
                                .selectable(true),
                        )
                        .child(self.record_bounds("transcript-summary-markdown")),
                );
            if let Some(meta) = meta {
                let badge = (!meta.complete).then(|| {
                    div()
                        .flex_shrink_0()
                        .rounded(px(6.))
                        .px(px(6.))
                        .py(px(1.))
                        .bg(p.secondary_container)
                        .text_color(p.text)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("transcript.summaryPartial"))
                        .child(self.record_bounds("transcript-summary-partial"))
                });
                let mut line = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(24.))
                    .pt(px(12.))
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(format!(
                        "{} · {} {}",
                        localpart(&meta.sender),
                        transcript_date(meta.generated_at),
                        transcript_clock(meta.generated_at)
                    ))
                    .child(self.record_bounds("transcript-summary-author"));
                if let Some(badge) = badge {
                    line = line.child(badge);
                }
                area = area.child(line);
            }
            self.with_scrollbar("transcript-summary-scroll", ScrollbarAxis::Vertical, area)
                .into_any_element()
        } else {
            div().flex_1().min_h_0().into_any_element()
        };

        // Pied : actions de la lecture, à droite comme dans les autres modales.
        let footer_button = |id: &'static str, label: &'static str, action: UiAction, cx: &mut Context<Self>| {
            self.bare_control(id, action, cx)
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(p.highest)
                .text_color(p.text)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|style| style.bg(p.high))
                .child(label)
                .child(self.record_bounds(id))
        };
        let mut footer = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(20.))
            .py(px(12.))
            .border_t_1()
            .border_color(p.outline_variant);
        if linked {
            footer = footer
                .child(
                    footer_button(
                        "transcript-summary-copy",
                        t("gpui.ui.copy_summary"),
                        UiAction::TranscriptSummaryCopy,
                        cx,
                    )
                    .child(Icon::new(IconName::Copy).size(px(13.))),
                )
                .child(footer_button(
                    "transcript-summary-export",
                    t("transcript.export"),
                    UiAction::TranscriptExport,
                    cx,
                ));
        } else {
            self.forget_preview_bounds("transcript-summary-export");
        }
        footer = footer.child(footer_button(
            "transcript-summary-dismiss",
            if busy { t("transcript.cancel") } else { t("chat.close") },
            UiAction::TranscriptSummaryClose,
            cx,
        ));

        // Position absolue calculée plutôt qu'un centrage flex : un enfant
        // flex est d'abord mesuré à sa largeur minimale, et GPUI peut garder
        // cette mesure (les puces Markdown s'affichaient vides).
        let left = ((view_width - width) / 2.).max(8.);
        let top = ((view_height - height) / 2.).max(8.);
        self.modal_backdrop(
            "transcript-summary-backdrop",
            rgba(0x00000080),
            Some(|this, _, _| {
                this.transcript_summary.hide();
            }),
            cx,
        )
        .child(self.record_bounds("transcript-summary-backdrop"))
        .child(
            div()
                .id("transcript-summary-card")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .rounded(px(18.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .shadow_lg()
                .overflow_hidden()
                // Un clic dans la modale ne doit pas atteindre le voile qui ferme.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.record_bounds("transcript-summary-card"))
                .child(header)
                .child(body)
                .child(footer),
        )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{SummaryTarget, TranscriptSummary};

    fn target(account: &str, room: &str, session: Option<&str>) -> SummaryTarget {
        SummaryTarget {
            account: account.into(),
            room: room.into(),
            session: session.map(str::to_owned),
        }
    }

    #[test]
    fn double_click_is_refused_while_the_request_is_in_flight() {
        let mut state = TranscriptSummary::default();
        let scope = target("@a:sion.test", "!vocal:sion.test", Some("session-1"));
        assert!(state.begin(7, scope.clone()));
        assert!(!state.begin(8, scope), "un second clic ne réserve pas");
        assert!(state.is_current(7));
        assert!(state.is_busy());
        assert_eq!(state.request, Some(7));
    }

    #[test]
    fn stage_progress_moves_only_the_owned_request() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        // Une étape d'une autre demande (ancienne ou concurrente) n'est pas
        // consommée et ne change rien.
        assert!(!state.progress(8, "summary-stage:2/4", 0));
        assert_eq!(state.stage, None);
        assert!(state.progress(7, "summary-stage:2/4", 0));
        assert_eq!(state.stage, Some((2, 4)));
        assert_eq!(state.progress_label(), Some((false, 0)));
        // Une étape malformée ou hors bornes est avalée sans effet.
        assert!(state.progress(7, "summary-stage:5/4", 0));
        assert!(state.progress(7, "summary-stage:x/4", 0));
        assert_eq!(state.stage, Some((2, 4)));
        assert!(state.progress(7, "summary-stage:4/4", 0));
        assert_eq!(state.stage, Some((4, 4)));
        // Une nouvelle demande repart sans l'étape de la précédente.
        state.cancel();
        assert!(state.begin(9, target("@a", "!v", Some("s2"))));
        assert_eq!(state.stage, None);
    }

    #[test]
    fn progress_only_moves_the_owned_request() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(!state.progress(8, "summary-model-progress", 10));
        assert_eq!(state.progress_label(), Some((false, 0)));
        assert!(state.progress(7, "llama-install-progress", 0));
        assert_eq!(state.progress_label(), Some((true, 0)));
        assert!(state.progress(7, "llama-install-progress", 100));
        assert_eq!(state.progress_label(), Some((false, 100)));
        assert!(state.progress(7, "summary-model-progress", 0));
        assert_eq!(state.progress_label(), Some((true, 0)));
        assert!(state.progress(7, "summary-model-progress", 42));
        assert_eq!(state.progress_label(), Some((true, 42)));
        assert!(state.progress(7, "summary-model-progress", 100));
        assert_eq!(state.progress_label(), Some((false, 100)));
        assert!(state.progress(7, "autre-operation", 50));
        assert_eq!(state.progress_label(), Some((false, 100)));
    }

    #[test]
    fn late_progress_and_failure_after_cancel_do_not_touch_the_next_request() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert_eq!(state.cancel(), Some(7));
        assert!(state.is_retired(7));
        assert!(state.begin(8, target("@a", "!v", Some("s1"))));
        assert!(!state.progress(7, "summary-model-progress", 60));
        assert!(!state.fail(7, "tardif".into()));
        assert!(state.is_current(8));
        assert!(state.linked_error("@a", "!v", Some("s1")).is_none());
        assert_eq!(state.progress_label(), Some((false, 0)));
    }

    #[test]
    fn completed_is_bound_to_the_clicked_session() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.complete(7, "## Compte-rendu".into(), "@a", "!v", Some("s2")));
        assert!(state.linked_result("@a", "!v", Some("s1")).is_some());
        assert!(state.linked_result("@a", "!v", Some("s2")).is_none());
        assert!(!state.is_open_for("@a", "!v", Some("s2")));
        assert!(!state.set_viewing(true, "@a", "!v", Some("s2")));
        assert!(state.set_viewing(false, "@a", "!v", Some("s1")));
        assert!(!state.is_open_for("@a", "!v", Some("s1")));
        assert!(state.set_viewing(true, "@a", "!v", Some("s1")));
        assert!(state.is_open_for("@a", "!v", Some("s1")));
        assert_eq!(
            state.linked_text("@a", "!v", Some("s1")),
            Some("## Compte-rendu")
        );
    }

    #[test]
    fn failure_is_not_surfaced_in_another_session_or_account() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.fail(7, "modèle indisponible".into()));
        assert!(state.linked_error("@a", "!v", Some("s2")).is_none());
        assert_eq!(
            state.linked_error("@a", "!v", Some("s1")),
            Some("modèle indisponible")
        );
        assert!(state.linked_error("@b", "!v", Some("s1")).is_none());
        assert!(state.linked_error("@a", "!autre", Some("s1")).is_none());
    }

    #[test]
    fn reset_clears_the_previous_account_and_consumes_late_events() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.complete(7, "résultat".into(), "@a", "!v", Some("s1")));
        assert!(state.linked_result("@a", "!v", Some("s1")).is_some());
        assert_eq!(state.reset(), None);
        assert!(state.linked_result("@a", "!v", Some("s1")).is_none());
        assert!(state.is_retired(7));
        assert!(!state.complete(7, "tardif".into(), "@a", "!v", Some("s1")));
    }

    #[test]
    fn retry_requires_the_original_scope() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.fail(7, "échec".into()));
        assert!(state.can_retry("@a", "!v", Some("s1")));
        assert!(!state.can_retry("@a", "!v", Some("s2")));
        assert!(!state.can_retry("@b", "!v", Some("s1")));
        assert!(!state.can_retry("@a", "!autre", Some("s1")));
    }

    #[test]
    fn empty_result_is_an_error_and_never_copyable() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.complete(7, "  \n ".into(), "@a", "!v", Some("s1")));
        assert!(state.linked_result("@a", "!v", Some("s1")).is_none());
        assert!(state.linked_error("@a", "!v", Some("s1")).is_some());
        assert!(state.linked_text("@a", "!v", Some("s1")).is_none());
    }

    #[test]
    fn un_resultat_deja_obtenu_ne_se_regenere_jamais() {
        let mut state = TranscriptSummary::default();
        let scope = target("@a", "!v", Some("s1"));
        assert!(state.begin(7, scope.clone()));
        assert!(state.complete(7, "## Compte-rendu".into(), "@a", "!v", Some("s1")));
        // Même cible : aucune nouvelle réservation, même avec un nouvel id.
        assert!(!state.begin(8, scope.clone()));
        assert!(!state.is_busy());
        assert_eq!(state.linked_text("@a", "!v", Some("s1")), Some("## Compte-rendu"));
        // Une autre session reste générable.
        assert!(state.begin(9, target("@a", "!v", Some("s2"))));
    }

    #[test]
    fn le_cache_survit_a_la_fermeture_du_volet_et_rouvre_sans_requete() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.complete(7, "résultat".into(), "@a", "!v", Some("s1")));
        // Le volet se ferme : la requête en vol tombe, le résultat reste.
        assert_eq!(state.panel_closed(), None);
        assert!(!state.viewing);
        assert_eq!(state.linked_text("@a", "!v", Some("s1")), Some("résultat"));
        // Réouverture du même résultat, sans requête ni recalcul.
        assert!(state.set_viewing(true, "@a", "!v", Some("s1")));
        assert!(state.is_open_for("@a", "!v", Some("s1")));
        assert!(state.linked_result("@a", "!v", Some("s1")).is_some());
        assert!(!state.is_busy());
    }

    #[test]
    fn la_fermeture_du_volet_annule_une_requete_en_vol() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert_eq!(state.panel_closed(), Some(7));
        assert!(state.is_retired(7));
        assert!(!state.is_busy());
        // La réponse tardive de cet id est consommée sans peindre d'erreur.
        assert!(!state.complete(7, "tardif".into(), "@a", "!v", Some("s1")));
        assert!(state.linked_result("@a", "!v", Some("s1")).is_none());
    }

    #[test]
    fn le_cache_est_borne_et_ne_melange_ni_compte_ni_salon() {
        let mut state = TranscriptSummary::default();
        for index in 0..8 {
            let session = format!("s{index}");
            let scope = target("@a", "!v", Some(&session));
            assert!(state.begin(index as u64 + 1, scope));
            assert!(state.complete(
                index as u64 + 1,
                format!("résultat {index}"),
                "@a",
                "!v",
                Some(&session)
            ));
        }
        assert_eq!(state.results.len(), 6);
        assert!(state.linked_result("@a", "!v", Some("s0")).is_none());
        assert!(state.linked_result("@a", "!v", Some("s7")).is_some());
        // Une autre session du même salon n'hérite jamais du résultat voisin.
        assert!(state.linked_result("@a", "!v", Some("inconnue")).is_none());
        assert!(state.linked_result("@b", "!v", Some("s7")).is_none());
        assert!(state.linked_result("@a", "!autre", Some("s7")).is_none());
        // Déconnexion ou changement de compte : rien ne survit.
        assert_eq!(state.reset(), None);
        assert!(state.linked_result("@a", "!v", Some("s7")).is_none());
        assert_eq!(state.results.len(), 0);
    }

    #[test]
    fn un_resultat_de_session_historique_ne_fuit_pas_dans_le_direct() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("passée"))));
        assert!(state.complete(7, "résultat".into(), "@a", "!v", Some("passée")));
        // Direct = session courante (`None`) : ni ouverture ni résultat.
        assert!(!state.set_viewing(true, "@a", "!v", None));
        assert!(state.linked_result("@a", "!v", None).is_none());
        // Le détail historique de cette session le retrouve.
        assert!(state.set_viewing(true, "@a", "!v", Some("passée")));
    }

    #[test]
    fn la_cible_de_lecture_suit_la_session_ouverte() {
        let mut state = TranscriptSummary::default();
        assert!(state.begin(7, target("@a", "!v", Some("s1"))));
        assert!(state.complete(7, "un".into(), "@a", "!v", Some("s1")));
        assert!(state.begin(8, target("@a", "!v", Some("s2"))));
        assert!(state.complete(8, "deux".into(), "@a", "!v", Some("s2")));
        // Après avoir fermé s2, rouvrir s1 reste possible et ne mélange rien.
        assert!(state.set_viewing(false, "@a", "!v", Some("s2")));
        assert!(state.set_viewing(true, "@a", "!v", Some("s1")));
        assert!(state.is_open_for("@a", "!v", Some("s1")));
        assert!(!state.is_open_for("@a", "!v", Some("s2")));
        assert_eq!(state.linked_text("@a", "!v", Some("s1")), Some("un"));
        assert_eq!(state.linked_text("@a", "!v", Some("s2")), Some("deux"));
    }

    #[test]
    fn legacy_and_live_scopes_are_distinct() {
        let legacy = target("@a", "!v", Some(""));
        let live = target("@a", "!v", None);
        assert!(legacy.matches("@a", "!v", Some("")));
        assert!(!legacy.matches("@a", "!v", None));
        assert!(live.matches("@a", "!v", None));
        assert!(!live.matches("@a", "!v", Some("")));

        // Une relance depuis le détail « anciennes lignes » garde l'id vide :
        // elle ne doit pas se transformer en Direct sans session.
        let mut state = TranscriptSummary::default();
        assert!(state.begin(9, legacy));
        assert!(state.fail(9, "échec".into()));
        assert_eq!(
            state
                .retry_target()
                .and_then(|target| target.session.as_deref()),
            Some("")
        );
    }
}
