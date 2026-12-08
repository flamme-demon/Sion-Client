//! Fils de discussion (`m.thread`). Deux affichages, réglés par personne
//! (Paramètres › Disposition) :
//!
//! - « Conversation » (par défaut) : les réponses d'un fil restent dans le
//!   salon, à leur heure, avec le nom du fil au-dessus de la bulle ; le
//!   message de départ porte une ligne « N réponses dans ce fil » ;
//! - « Fils à part » : les réponses quittent le salon, le départ porte une
//!   carte de résumé.
//!
//! Ouvrir un fil le montre à la place du salon, dans la même carte : le fil
//! arrive en fondu par la droite, l'en-tête devient « ‹ # salon › Fil de
//! Camille » et la saisie du salon écrit dans le fil. Le bouton Fils de
//! l'en-tête ouvre la liste des fils du salon dans un menu. Le moteur
//! (`sion_matrix::DansFil`, `ResumeFil`) fournit la place de chaque message ;
//! « Répondre » garde la réponse dans son fil, côté moteur.
use super::*;
use std::ops::Range;

/// Longueur maximale de l'extrait du message de départ, en caractères.
const EXTRAIT_MAX: usize = 40;

/// Fil ouvert à la place du salon, et menu des fils.
#[derive(Default)]
pub(super) struct ThreadPanel {
    /// Salon et départ du fil ouvert ; montré tant que ce salon est affiché.
    pub open: Option<(String, String)>,
    pub scroll: ScrollHandle,
    pub list_scroll: ScrollHandle,
    /// Messages du fil au dernier rendu : un message de plus (reçu ou
    /// envoyé) ramène la vue en bas, comme le salon.
    pub seen: Option<usize>,
    /// Onglet de la liste des fils.
    pub filter: ThreadFilter,
    /// Liste des fils ouverte sous le bouton Fils.
    pub menu: bool,
    /// Ouvertures du menu : relance son fondu.
    pub menu_opened: u64,
    /// Repère du fil avant son ouverture : « Nouveau » se pose avant la
    /// première réponse plus récente d'une autre personne.
    pub new_since: i64,
    /// Dernier message du salon à l'ouverture du fil : ceux qui suivent sont
    /// arrivés pendant la lecture.
    pub room_seen: Option<String>,
    /// Entrées et sorties de fil : relance le fondu.
    pub transition: u64,
    /// Sens de la dernière transition : vers le fil, ou retour au salon.
    pub entering: bool,
    /// Brouillons des fils, par départ (le salon garde le sien).
    pub drafts: HashMap<String, String>,
    /// Rang de chaque message (départ, réponses, albums) parmi les enfants
    /// de la zone qui défile : une citation cliquée y défile.
    pub anchors: Vec<(usize, String)>,
}

/// Onglets de la liste : tous les fils, ceux qu'on suit, ceux qui ont du
/// nouveau.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ThreadFilter {
    #[default]
    All,
    Followed,
    Unread,
}

impl ThreadFilter {
    pub(super) fn from_key(key: &str) -> Self {
        match key {
            "followed" => Self::Followed,
            "unread" => Self::Unread,
            _ => Self::All,
        }
    }
}

/// Activité d'un fil pour soi : suivi, réponses non lues, mention non lue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ThreadActivity {
    pub followed: bool,
    pub unread: usize,
    pub mention: bool,
}

/// Ce qu'il faut pour lire l'activité des fils d'un salon.
pub(super) struct ThreadReads<'a> {
    pub me: &'a str,
    /// Repère de lecture de chaque fil, par départ.
    pub markers: &'a BTreeMap<String, i64>,
    /// Suivi choisi à la main.
    pub follow: &'a BTreeMap<String, bool>,
    /// Repère de lecture du salon : celui d'un fil jamais vu.
    pub room_marker: i64,
    /// « Fils à part » : les réponses ne se lisent pas dans le salon, seul le
    /// repère du fil compte. En Conversation, lire le salon lit le fil.
    pub separate: bool,
}

/// Le message mentionne-t-il `me` ? Même règle que les notifications.
pub(super) fn mentions(message: &Message, me: &str) -> bool {
    let local = me.split(':').next().unwrap_or_default();
    (!local.is_empty() && message.text.contains(local))
        || (!me.is_empty() && message.formatted_body.as_ref().is_some_and(|html| html.contains(me)))
}

/// Activité du fil lancé par `root`. On le suit si on l'a lancé, si on y a
/// répondu ou si on y est mentionné, sauf choix contraire (« Suivre »,
/// « Ne plus suivre »).
pub(super) fn thread_activity(messages: &[Message], root: &str, reads: &ThreadReads<'_>) -> ThreadActivity {
    let me = reads.me;
    let mut participated = messages
        .iter()
        .find(|message| message.event_id == root)
        .is_some_and(|message| message.sender_id == me || mentions(message, me));
    let marker = reads.markers.get(root).copied().unwrap_or(reads.room_marker);
    let marker = if reads.separate {
        marker
    } else {
        marker.max(reads.room_marker)
    };
    let (mut unread, mut mention) = (0, false);
    for reply in thread_replies(messages, root) {
        let thread = reply.thread.as_ref();
        if thread.is_some_and(|t| t.root_sender_id.as_deref() == Some(me)) {
            participated = true;
        }
        if reply.sender_id == me {
            participated = true;
            continue;
        }
        let mentioned = mentions(reply, me);
        participated |= mentioned;
        if reply.ts > marker {
            unread += 1;
            mention |= mentioned;
        }
    }
    ThreadActivity {
        followed: reads.follow.get(root).copied().unwrap_or(participated),
        unread,
        mention,
    }
}

/// Un fil du salon, pour la liste du module Fils.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ThreadEntry {
    pub root_id: String,
    pub root_user: Option<String>,
    pub root_avatar: Option<String>,
    pub root_text: Option<String>,
    /// Heure du départ, `None` quand il n'est pas chargé.
    pub root_ts: Option<i64>,
    pub count: usize,
    pub latest_ts: i64,
}

/// Fils des messages chargés, le plus récemment actif d'abord : les départs
/// résumés par le moteur, puis ceux dont seules des réponses sont chargées.
pub(super) fn thread_entries(messages: &[Message]) -> Vec<ThreadEntry> {
    let mut entries: Vec<ThreadEntry> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    for message in messages {
        if let Some(summary) = &message.thread_summary {
            known.insert(message.event_id.as_str(), entries.len());
            entries.push(ThreadEntry {
                root_id: message.event_id.clone(),
                root_user: Some(message.user.clone()),
                root_avatar: message.avatar_url.clone(),
                root_text: Some(pins::plain_preview(&message.text)).filter(|text| !text.is_empty()),
                root_ts: Some(message.ts),
                count: summary.count,
                latest_ts: summary.latest_ts,
            });
        }
    }
    for message in messages {
        let Some(thread) = &message.thread else {
            continue;
        };
        match known.get(thread.root_id.as_str()) {
            // Départ chargé : son résumé compte déjà cette réponse.
            Some(&index) if entries[index].root_ts.is_some() => {}
            Some(&index) => {
                entries[index].count += 1;
                entries[index].latest_ts = entries[index].latest_ts.max(message.ts);
            }
            None => {
                known.insert(thread.root_id.as_str(), entries.len());
                entries.push(ThreadEntry {
                    root_id: thread.root_id.clone(),
                    root_user: thread.root_user.clone(),
                    root_avatar: None,
                    root_text: thread.root_text.clone(),
                    root_ts: None,
                    count: 1,
                    latest_ts: message.ts,
                });
            }
        }
    }
    entries.sort_by(|a, b| b.latest_ts.cmp(&a.latest_ts));
    entries
}

/// Réponses chargées du fil `root`, dans l'ordre du salon.
pub(super) fn thread_replies<'a>(
    messages: &'a [Message],
    root: &'a str,
) -> impl Iterator<Item = &'a Message> + 'a {
    messages
        .iter()
        .filter(move |message| message.thread.as_ref().is_some_and(|t| t.root_id == root))
}

/// Ce qu'on sait du fil lancé par `root` : son départ s'il est chargé,
/// sinon ce qu'en disent ses réponses. Sert à l'écho local d'un message
/// envoyé au fil (`falling_back` : il ne vise aucune réponse).
pub(super) fn thread_of_root(messages: &[Message], root: &str) -> sion_matrix::DansFil {
    if let Some(message) = messages.iter().find(|message| message.event_id == root) {
        return sion_matrix::DansFil {
            root_id: root.to_owned(),
            root_sender_id: Some(message.sender_id.clone()),
            root_user: Some(message.user.clone()),
            root_text: Some(pins::plain_preview(&message.text)).filter(|text| !text.is_empty()),
            falling_back: true,
        };
    }
    thread_replies(messages, root)
        .filter_map(|message| message.thread.clone())
        .next()
        .map(|thread| sion_matrix::DansFil {
            falling_back: true,
            ..thread
        })
        .unwrap_or_else(|| sion_matrix::DansFil {
            root_id: root.to_owned(),
            root_sender_id: None,
            root_user: None,
            root_text: None,
            falling_back: true,
        })
}

/// Lignes du salon : en mode « Fils à part », une ligne faite seulement de
/// réponses de fil disparaît (elles vivent dans leur fil).
pub(super) fn visible_groups(messages: &[Message], separate: bool) -> Vec<Range<usize>> {
    let mut rows = albums::groups(messages);
    if separate {
        rows.retain(|row| !row.clone().all(|index| messages[index].thread.is_some()));
    }
    rows
}

/// Messages du salon arrivés après `seen` (son dernier message à
/// l'ouverture du fil), hors les miens et hors ce fil. En « Fils à part »,
/// les réponses des autres fils ne sont pas dans le salon.
pub(super) fn room_news(messages: &[Message], seen: Option<&str>, root: &str, me: &str, separate: bool) -> usize {
    let Some(start) = seen.and_then(|seen| messages.iter().position(|message| message.event_id == seen)) else {
        return 0;
    };
    messages[start + 1..]
        .iter()
        .filter(|message| {
            message.sender_id != me
                && match &message.thread {
                    None => true,
                    Some(thread) => !separate && thread.root_id != root,
                }
        })
        .count()
}

/// Fil où part une réponse à `target`, d'après les messages chargés : celui
/// de la cible, ou celui qu'elle a lancé. Même règle que le moteur
/// (`racine_de_reponse`), pour l'indication de la saisie et l'écho local.
pub(super) fn reply_thread(target: &Message) -> Option<sion_matrix::DansFil> {
    if let Some(thread) = &target.thread {
        return Some(sion_matrix::DansFil {
            falling_back: false,
            ..thread.clone()
        });
    }
    target
        .thread_summary
        .as_ref()
        .map(|_| sion_matrix::DansFil {
            root_id: target.event_id.clone(),
            root_sender_id: Some(target.sender_id.clone()),
            root_user: Some(target.user.clone()),
            root_text: Some(pins::plain_preview(&target.text)).filter(|text| !text.is_empty()),
            falling_back: false,
        })
}

/// Extrait d'une ligne, coupé au mot quand c'est possible.
fn extrait(text: &str) -> String {
    let plat = pins::plain_preview(text);
    let plat = plat.split_whitespace().collect::<Vec<_>>().join(" ");
    if plat.chars().count() <= EXTRAIT_MAX {
        return plat;
    }
    let coupe: String = plat.chars().take(EXTRAIT_MAX).collect();
    let coupe = match coupe.rfind(' ') {
        Some(espace) if espace > EXTRAIT_MAX / 2 => coupe[..espace].to_owned(),
        _ => coupe,
    };
    format!("{}…", coupe.trim_end())
}

/// Nom de l'auteur du départ du fil, s'il est connu.
fn root_name(thread: &sion_matrix::DansFil) -> Option<String> {
    thread
        .root_user
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
}

/// Libellé du fil au-dessus d'une réponse.
fn tag_label(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.tag", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.tagUnknown").to_owned(),
    }
}

fn local(ts: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_millis(ts).map(|date| date.with_timezone(&chrono::Local))
}

/// « dernière à 09:41 » le jour même, « dernière le 06/11 » avant.
fn latest_label(language: &str, ts: i64, now: i64) -> String {
    let (Some(date), Some(today)) = (local(ts), local(now)) else {
        return String::new();
    };
    if date.date_naive() == today.date_naive() {
        crate::i18n::args_in(
            language,
            "gpui.threads.latest",
            &[("time", date.format("%H:%M").to_string())],
        )
    } else {
        crate::i18n::args_in(
            language,
            "gpui.threads.latestOn",
            &[("date", date.format("%d/%m").to_string())],
        )
    }
}

/// Heure d'un message du fil ou d'une ligne de la liste : « 09:41 » le jour
/// même, « 06/11 09:41 » avant.
fn when(ts: i64, now: i64) -> String {
    let (Some(date), Some(today)) = (local(ts), local(now)) else {
        return String::new();
    };
    if date.date_naive() == today.date_naive() {
        date.format("%H:%M").to_string()
    } else {
        date.format("%d/%m %H:%M").to_string()
    }
}

/// « 4 réponses dans ce fil · dernière à 09:41 » (Conversation), ou
/// « 4 réponses · dernière à 09:41 » (`short` : Fils à part, liste).
fn summary_label(language: &str, count: usize, latest: &str, short: bool) -> String {
    let count = crate::i18n::args_in(
        language,
        if short {
            "gpui.threads.replies"
        } else {
            "gpui.threads.summary"
        },
        &[("count", count.to_string())],
    );
    if latest.is_empty() {
        return count;
    }
    format!("{count} · {latest}")
}

/// Forme de la carte du fil sous la bulle de son départ (« Fils à part »).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SummaryCard {
    /// Visages, « 3 réponses · dernière à 16:56 », dernière réponse.
    Full,
    /// Sous une bulle étroite : visages et « 3 réponses ».
    Compact,
    /// Sous une bulle très étroite (capture de téléphone) : icône et « 3 ».
    Mini,
}

/// Choisit la carte d'après la largeur prévue de la bulle : ≈ 6,4 px par
/// caractère de la plus longue ligne, largeur de vignette des images, 32 px
/// de marges. Fichiers, vidéos, sondages et aperçus de lien font toujours
/// une bulle large.
pub(super) fn summary_card(message: &Message, media_width: f32) -> SummaryCard {
    if message.poll.is_some() || crate::links::first_url(&message.text).is_some() {
        return SummaryCard::Full;
    }
    let longest = message.text.lines().map(|line| line.chars().count()).max().unwrap_or(0);
    let mut width = if longest == 0 { 0. } else { longest as f32 * 6.4 + 32. };
    for attachment in message.attachments.iter().flatten() {
        if !attachment.mime_type.starts_with("image/") {
            return SummaryCard::Full;
        }
        width = width.max(super::chat::thumbnail_size(attachment, media_width).0 + 32.);
    }
    if width < 150. {
        SummaryCard::Mini
    } else if width < 250. {
        SummaryCard::Compact
    } else {
        SummaryCard::Full
    }
}

/// Indication sous la cible d'une réponse, dans la saisie.
pub(super) fn composer_hint(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.composerHint", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.composerHintUnknown").to_owned(),
    }
}

/// Invite de la saisie quand un fil est ouvert.
pub(super) fn composer_placeholder(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.composerPlaceholder", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.composerPlaceholderUnknown").to_owned(),
    }
}

/// Partie d'une clé de sonde tirée d'un identifiant d'événement.
fn key_of(event: &str) -> &str {
    event.trim_start_matches('$')
}

impl SionApp {
    pub(super) fn threads_separate(&self) -> bool {
        self.preferences.threads_view == "separate"
    }

    /// Lignes du salon ouvert selon l'affichage des fils.
    pub(super) fn chat_groups(&self, messages: &[Message]) -> Vec<Range<usize>> {
        visible_groups(messages, self.threads_separate())
    }

    pub(super) fn thread_reads(&self, room: &str) -> ThreadReads<'_> {
        ThreadReads {
            me: self.user_id(),
            markers: &self.preferences.thread_read_markers,
            follow: &self.preferences.thread_follow,
            room_marker: self.room_marker(room),
            separate: self.threads_separate(),
        }
    }

    /// Activité d'un fil du salon ouvert.
    pub(super) fn active_thread_activity(&self, root: &str) -> ThreadActivity {
        let room = self.preferences.active_room.as_deref().unwrap_or_default();
        thread_activity(self.active_messages(), root, &self.thread_reads(room))
    }

    /// Fils du salon ouvert selon l'onglet de la liste, avec leur activité.
    pub(super) fn listed_threads(&self) -> Vec<(ThreadEntry, ThreadActivity)> {
        let room = self.preferences.active_room.as_deref().unwrap_or_default();
        let reads = self.thread_reads(room);
        let filter = self.thread_panel.filter;
        thread_entries(self.active_messages())
            .into_iter()
            .map(|entry| {
                let activity = thread_activity(self.active_messages(), &entry.root_id, &reads);
                (entry, activity)
            })
            .filter(|(_, activity)| match filter {
                ThreadFilter::All => true,
                ThreadFilter::Followed => activity.followed,
                ThreadFilter::Unread => activity.unread > 0,
            })
            .collect()
    }

    /// Un fil suivi du salon ouvert a-t-il du nouveau ? (point du bouton Fils)
    pub(super) fn followed_threads_unread(&self) -> bool {
        let room = self.preferences.active_room.as_deref().unwrap_or_default();
        let reads = self.thread_reads(room);
        thread_entries(self.active_messages()).iter().any(|entry| {
            let activity = thread_activity(self.active_messages(), &entry.root_id, &reads);
            activity.followed && activity.unread > 0
        })
    }

    /// Retient que tout est lu dans ce fil (affiché à la place du salon).
    pub(super) fn mark_thread_read(&mut self, room: &str, root: &str) {
        let Some(newest) = self
            .timelines
            .get(room)
            .and_then(|timeline| thread_replies(&timeline.messages, root).map(|m| m.ts).max())
        else {
            return;
        };
        let marker = self
            .preferences
            .thread_read_markers
            .entry(root.to_owned())
            .or_insert(i64::MIN);
        if *marker >= newest {
            return;
        }
        *marker = newest;
        self.persist();
    }

    /// Fils vus pour la première fois dans ce salon : leur repère part de
    /// celui du salon, avant qu'il n'avance. Ce qui est arrivé depuis la
    /// dernière visite reste nouveau, l'historique ne l'est pas.
    pub(super) fn init_thread_markers(&mut self, room: &str) {
        let marker = self.room_marker(room);
        let Some(timeline) = self.timelines.get(room) else {
            return;
        };
        let new: Vec<String> = thread_entries(&timeline.messages)
            .into_iter()
            .map(|entry| entry.root_id)
            .filter(|root| !self.preferences.thread_read_markers.contains_key(root))
            .collect();
        if new.is_empty() {
            return;
        }
        for root in new {
            self.preferences.thread_read_markers.insert(root, marker);
        }
        self.persist();
    }

    /// En Conversation, les réponses de fil se lisent dans le salon : avant
    /// de passer à « Fils à part », chaque fil connu rattrape le repère de
    /// son salon, sans quoi tout l'historique lu deviendrait nouveau.
    pub(super) fn catch_up_thread_markers(&mut self) {
        let mut changed = false;
        let rooms: Vec<String> = self.timelines.keys().cloned().collect();
        for room in rooms {
            let marker = self.room_marker(&room);
            let roots: Vec<String> = thread_entries(&self.timelines[&room].messages)
                .into_iter()
                .map(|entry| entry.root_id)
                .collect();
            for root in roots {
                let entry = self
                    .preferences
                    .thread_read_markers
                    .entry(root)
                    .or_insert(i64::MIN);
                if *entry < marker {
                    *entry = marker;
                    changed = true;
                }
            }
        }
        if changed {
            self.persist();
        }
    }

    pub(super) fn follow_thread(&mut self, root: String, follow: bool, cx: &mut Context<Self>) {
        self.preferences.thread_follow.insert(root, follow);
        self.persist();
        cx.notify();
    }

    /// Départ du fil ouvert à la place du salon affiché.
    /// Fil ouvert : le départ seul, ou l'album de réponses qui contient
    /// `event`, comme la vue du fil les groupe.
    pub(super) fn thread_album_of(&self, event: &str) -> Option<Vec<Message>> {
        let root = self.open_thread_root()?;
        let messages = self.active_messages();
        if event == root {
            return messages.iter().find(|m| m.event_id == root).map(|m| vec![m.clone()]);
        }
        let replies: Vec<Message> = thread_replies(messages, root).cloned().collect();
        let index = replies.iter().position(|m| m.event_id == event)?;
        let groups = albums::groups(&replies);
        let row = albums::row_for_message(&groups, index)?;
        Some(replies[groups[row].clone()].to_vec())
    }

    pub(super) fn open_thread_root(&self) -> Option<&str> {
        let room = self.preferences.active_room.as_deref()?;
        self.thread_panel
            .open
            .as_ref()
            .filter(|(open, _)| open == room)
            .map(|(_, root)| root.as_str())
    }

    /// Invite de la saisie : « Répondre dans le fil de Camille… » dans un
    /// fil, « Message #salon » sinon.
    pub(super) fn composer_placeholder(&self) -> String {
        if let Some(root) = self.open_thread_root() {
            let info = thread_of_root(self.active_messages(), root);
            return composer_placeholder(crate::i18n::language(), &info);
        }
        self.active_room()
            .map(|room| t_args("chat.placeholder", &[("channel", room.name.clone())]))
            .unwrap_or_else(|| "Message".into())
    }

    /// Garde le texte de la saisie là où il a été écrit : le brouillon du
    /// fil ouvert, sinon celui du salon.
    pub(super) fn stash_composer(&mut self, cx: &mut Context<Self>) {
        let value = self.composer.read(cx).value().to_string();
        match self.open_thread_root().map(str::to_owned) {
            Some(root) => {
                if value.trim().is_empty() {
                    self.thread_panel.drafts.remove(&root);
                } else {
                    self.thread_panel.drafts.insert(root, value);
                }
            }
            None => {
                if let Some(room) = self.preferences.active_room.clone() {
                    self.preferences.drafts.insert(room, value);
                }
            }
        }
    }

    /// Remet dans la saisie le brouillon et l'invite de la vue affichée.
    fn restore_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = match self.open_thread_root() {
            Some(root) => self.thread_panel.drafts.get(root).cloned(),
            None => self
                .preferences
                .active_room
                .as_ref()
                .and_then(|room| self.preferences.drafts.get(room))
                .cloned(),
        }
        .unwrap_or_default();
        let placeholder = self.composer_placeholder();
        self.composer.update(cx, |input, cx| {
            input.set_value(draft, window, cx);
            input.set_placeholder(placeholder, window, cx);
        });
    }

    /// Ouvre le fil lancé par `root` à la place du salon : le salon s'efface,
    /// le fil arrive en fondu et la saisie du salon écrit dans le fil.
    /// `focus` : la saisie prend la main (Répondre).
    pub(super) fn open_thread(
        &mut self,
        root: String,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        self.thread_panel.menu = false;
        if self.open_thread_root() != Some(root.as_str()) {
            self.stash_composer(cx);
            let marker = self
                .preferences
                .thread_read_markers
                .get(&root)
                .copied()
                .unwrap_or_else(|| self.room_marker(&room));
            // En Conversation, ce qui a été lu dans le salon l'est aussi ici.
            let new_since = if self.threads_separate() {
                marker
            } else {
                marker.max(self.room_marker(&room))
            };
            self.thread_panel.room_seen = self
                .active_messages()
                .iter()
                .rev()
                .find(|message| !message.event_id.is_empty())
                .map(|message| message.event_id.clone());
            self.thread_panel.open = Some((room, root));
            self.thread_panel.seen = None;
            self.thread_panel.new_since = new_since;
            self.thread_panel.transition += 1;
            self.thread_panel.entering = true;
            self.reply = None;
            self.edit = None;
            self.pin_ui.composer_target = None;
            if self.message_menu.take().is_some() {
                self.after_message_menu_closed();
            }
            self.restore_composer(window, cx);
        }
        if focus {
            self.composer
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// Revient au salon : le fil s'efface, la saisie retrouve le brouillon
    /// du salon.
    pub(super) fn close_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.thread_panel.open.is_none() {
            return;
        }
        let here = self.open_thread_root().is_some();
        if here {
            self.stash_composer(cx);
        }
        self.thread_panel.open = None;
        self.thread_panel.room_seen = None;
        self.thread_panel.transition += 1;
        self.thread_panel.entering = false;
        if here {
            self.reply = None;
            self.edit = None;
            self.pin_ui.composer_target = None;
            if self.message_menu.take().is_some() {
                self.after_message_menu_closed();
            }
            self.restore_composer(window, cx);
        }
        cx.notify();
    }

    /// Messages du salon arrivés depuis l'ouverture du fil (pastille « N
    /// nouveaux messages dans # salon »).
    pub(super) fn room_news(&self, root: &str) -> usize {
        room_news(
            self.active_messages(),
            self.thread_panel.room_seen.as_deref(),
            root,
            self.user_id(),
            self.threads_separate(),
        )
    }

    /// Pastille d'un fil : « @ toi », « N nouvelles » ou « Suivi ».
    fn activity_badge(&self, key: &str, activity: ThreadActivity) -> Option<AnyElement> {
        let p = self.palette;
        let (label, strong) = if activity.mention && activity.unread > 0 {
            (t("gpui.threads.mention").to_owned(), true)
        } else if activity.unread > 0 {
            (
                t_args("gpui.threads.new", &[("count", activity.unread.to_string())]),
                true,
            )
        } else if activity.followed {
            (t("gpui.threads.followed").to_owned(), false)
        } else {
            return None;
        };
        Some(
            div()
                .relative()
                .flex_shrink_0()
                .whitespace_nowrap()
                .px(px(7.))
                .py(px(1.))
                .rounded_full()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .when(strong, |d| d.bg(p.accent).text_color(p.on_accent))
                .when(!strong, |d| d.border_1().border_color(p.border).text_color(p.muted))
                .when(self.preview_mode, |d| d.child(self.record_bounds(key)))
                .child(label)
                .into_any_element(),
        )
    }

    /// « Suivre » / « Suivi » de l'en-tête du fil.
    fn follow_button(&self, root: &str, followed: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let key = format!("thread-follow-{}", key_of(root));
        self.control(
            SharedString::from(key.clone()),
            UiAction::FollowThread(root.to_owned(), !followed),
            cx,
        )
        .relative()
        .flex_shrink_0()
        .whitespace_nowrap()
        .h(px(30.))
        .px(px(14.))
        .rounded_full()
        .border_1()
        .border_color(if followed { p.accent } else { p.outline_variant })
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if followed { p.accent } else { p.muted })
        .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
        .tooltip(move |window, cx| {
            gpui_component::tooltip::Tooltip::new(t(if followed {
                "gpui.threads.unfollow"
            } else {
                "gpui.threads.followHelp"
            }))
            .build(window, cx)
        })
        .child(t(if followed {
            "gpui.threads.followed"
        } else {
            "gpui.threads.follow"
        }))
        .into_any_element()
    }

    /// Nom du fil au-dessus de la bulle (Conversation) ; un clic ouvre le
    /// fil.
    pub(super) fn thread_tag(
        &self,
        message_id: &str,
        thread: &sion_matrix::DansFil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let action = UiAction::OpenThread(thread.root_id.clone());
        div()
            .id(SharedString::from(format!("thread-tag-{message_id}")))
            .relative()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("thread-tag-{message_id}")))
            })
            .flex()
            .items_center()
            .gap(px(5.))
            .px_1()
            .mb_1()
            .max_w_full()
            .min_w_0()
            .text_size(px(11.))
            .text_color(p.accent)
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(Icon::new(IconName::MessageCircle).size(px(12.)))
            .child(div().flex_shrink_0().child(tag_label(crate::i18n::language(), thread)))
            .children(thread.root_text.as_deref().map(|text| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.muted)
                    .child(format!("« {} »", extrait(text)))
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }

    /// Sous le message de départ ; un clic ouvre le fil. En « Fils à
    /// part », une carte : les dernières personnes qui ont répondu, le
    /// compte, la pastille d'activité et la dernière réponse.
    pub(super) fn thread_summary_line(
        &mut self,
        message_id: &str,
        root_id: &str,
        summary: &sion_matrix::ResumeFil,
        card: SummaryCard,
        mine: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let separate = self.threads_separate();
        let language = crate::i18n::language();
        let latest = latest_label(language, summary.latest_ts, chrono::Utc::now().timestamp_millis());
        let label = summary_label(language, summary.count, &latest, separate);
        let action = UiAction::OpenThread(root_id.to_owned());
        let key = format!("thread-summary-{message_id}");
        let line = div()
            .id(SharedString::from(key.clone()))
            .relative()
            .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(action.clone(), window, cx)
            }));
        if !separate {
            return line
                .mt_1()
                .px_1()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.accent)
                .hover(|d| d.underline())
                .child(label);
        }
        // Tiroir sous la bulle : sa teinte, un cran plus sombre (plus clair
        // au survol), ses couleurs de texte.
        let bubble = if mine { p.accent_container } else { p.high };
        let drawer = Hsla { l: (bubble.l - 0.035).max(0.), ..bubble };
        let hover = Hsla { l: (bubble.l - 0.01).max(0.), ..bubble };
        let (strong, soft, name_color) = if mine {
            (p.on_accent_container, p.on_accent_container.opacity(0.72), p.on_accent_container)
        } else {
            (p.accent, p.muted, p.text)
        };
        // Coins du bas : arrondis du côté opposé à l'auteur, la pointe de la
        // bulle (4 px) du sien.
        let line = line.rounded_bl(px(if mine { 20. } else { 4. })).rounded_br(px(if mine { 4. } else { 20. }));
        let mut faces = div().flex().items_center();
        let faces_shown = match card {
            SummaryCard::Full => 3,
            SummaryCard::Compact => 2,
            SummaryCard::Mini => 1,
        };
        for (index, person) in summary.participants.iter().take(faces_shown).enumerate() {
            let known = self
                .active_messages()
                .iter()
                .rev()
                .find(|message| &message.sender_id == person)
                .map(|message| (message.avatar_url.clone(), message.user.clone()));
            let (url, name) = known.unwrap_or((None, person.trim_start_matches('@').to_owned()));
            faces = faces.child(
                div()
                    .when(index > 0, |d| d.ml(px(-5.)))
                    .rounded_full()
                    .border_2()
                    .border_color(drawer)
                    .child(self.avatar_tile(url.as_deref(), &name, 20., true)),
            );
        }
        // Sur la carte, seulement ce qui demande d'y aller (nouveau, @ toi) :
        // « Suivi » est dans l'en-tête du fil et dans le menu.
        let activity = self.active_thread_activity(root_id);
        let badge = (activity.unread > 0)
            .then(|| self.activity_badge(&format!("thread-badge-summary-{}", key_of(root_id)), activity))
            .flatten();
        // « 2 réponses » toujours entier ; « · dernière à 16:56 » se coupe
        // si la carte est étroite (sous une image en portrait).
        let count_label = crate::i18n::args_in(language, "gpui.threads.replies", &[("count", summary.count.to_string())]);
        let latest_label = (!latest.is_empty()).then(|| format!(" · {latest}"));
        // Dernière réponse chargée : « Alex : Top, merci… ».
        let last = thread_replies(self.active_messages(), root_id).last().map(|reply| {
            let text = Some(pins::plain_preview(&reply.text))
                .filter(|text| !text.is_empty())
                .or_else(|| reply.attachments.as_ref()?.first().map(|a| a.name.clone()))
                .unwrap_or_default();
            (reply.user.clone(), text)
        });
        if card != SummaryCard::Full {
            // Sous une bulle étroite : visages, « 3 réponses » (ou l'icône
            // des fils et « 3 »), un point s'il y a du nouveau, la flèche.
            // Le reste en infobulle.
            let tip = match &last {
                Some((name, text)) => format!("{label}\n{name} : {}", extrait(text)),
                None => label.clone(),
            };
            let dot = (activity.unread > 0).then(|| {
                div()
                    .relative()
                    .flex_shrink_0()
                    .size(px(7.))
                    .rounded_full()
                    .bg(strong)
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("thread-badge-summary-{}", key_of(root_id))))
                    })
            });
            return line
                .flex()
                .items_center()
                .when(card == SummaryCard::Mini, |d| d.justify_center())
                .gap(px(6.))
                .px(px(if card == SummaryCard::Mini { 8. } else { 12. }))
                .py(px(6.))
                .bg(drawer)
                .hover(move |d| d.bg(hover))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(faces)
                .child(
                    div()
                        .when(card == SummaryCard::Compact, |d| d.flex_1())
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(strong)
                        .when(card == SummaryCard::Mini, |d| {
                            d.child(Icon::new(IconName::MessageCircle).size(px(13.)))
                                .child(summary.count.to_string())
                        })
                        .when(card == SummaryCard::Compact, |d| d.child(count_label.clone())),
                )
                .children(dot)
                .child(
                    Icon::new(IconName::ChevronRight)
                        .size(px(13.))
                        .text_color(soft),
                );
        }
        line.flex()
            .flex_col()
            .gap(px(4.))
            .px(px(16.))
            .pt(px(8.))
            .pb(px(10.))
            .bg(drawer)
            .hover(move |d| d.bg(hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(faces)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(strong)
                            .child(div().flex_shrink_0().whitespace_nowrap().child(count_label))
                            .children(latest_label.map(|latest| div().min_w_0().truncate().child(latest))),
                    )
                    .children(badge)
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(14.))
                            .text_color(soft),
                    ),
            )
            .children(last.map(|(name, text)| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(soft)
                    .child(
                        StyledText::new(format!("{name} : {text}")).with_highlights([(
                            0..name.len(),
                            HighlightStyle {
                                color: Some(name_color),
                                font_weight: Some(FontWeight::SEMIBOLD),
                                ..Default::default()
                            },
                        )]),
                    )
            }))
    }

    /// En-tête de la carte quand un fil est ouvert : retour, « # salon ›
    /// Fil de Camille · 4 réponses », Suivre.
    pub(super) fn render_thread_header(
        &mut self,
        room: &Salon,
        root: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let language = crate::i18n::language();
        let info = thread_of_root(self.active_messages(), root);
        let followed = self.active_thread_activity(root).followed;
        let loaded = thread_replies(self.active_messages(), root).count();
        let summarized = self
            .active_messages()
            .iter()
            .find(|message| message.event_id == root)
            .and_then(|message| message.thread_summary.as_ref())
            .map_or(0, |summary| summary.count);
        let pending = self
            .pending
            .iter()
            .filter(|pending| pending.edit.is_none() && pending.thread.as_deref() == Some(root))
            .count();
        let count = loaded.max(summarized) + pending;
        let back_hover = self.hover_fill(p.high);
        let room_icon = self.channel_icon(room, false, false);
        div()
            .relative()
            .pl(px(12.))
            .pr(px(16.))
            .py(px(9.))
            .min_h(px(58.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(p.border)
            // Même ancre que l'en-tête du salon (bandeau d'erreur, etc.).
            .child(self.record_bounds("header"))
            .child(self.record_bounds("thread-header"))
            .child(
                self.bare_control("thread-back", UiAction::CloseThread, cx)
                    .relative()
                    .flex_shrink_0()
                    .size(px(40.))
                    .rounded(px(12.))
                    .bg(p.high)
                    .hover(move |d| d.bg(back_hover))
                    .child(Icon::new(IconName::ChevronLeft).size(px(18.)))
                    .child(self.record_bounds("thread-back"))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.threads.back")).build(window, cx)
                    }),
            )
            .child(
                div()
                    .id("thread-room-link")
                    .relative()
                    .flex_shrink_0()
                    .max_w(px(180.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(|d| d.underline())
                    .when(self.preview_mode, |d| d.child(self.record_bounds("thread-room-link")))
                    .child(room_icon)
                    .child(div().min_w_0().truncate().child(room.name.clone()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.act(UiAction::CloseThread, window, cx)
                    })),
            )
            .child(div().flex_shrink_0().text_color(p.outline).child("›"))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(15.))
                    .text_color(p.text)
                    .child(tag_label(language, &info)),
            )
            .when(count > 0, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(format!(
                            "· {}",
                            crate::i18n::args_in(language, "gpui.threads.replies", &[("count", count.to_string())])
                        )),
                )
            })
            .child(div().flex_1())
            .child(self.follow_button(root, followed, cx))
            .into_any_element()
    }

    /// Le fil ouvert à la place des messages du salon : le départ mis en
    /// valeur, puis les réponses avec les bulles du salon, « Nouveau »
    /// avant la première non lue, et la pastille des messages arrivés dans
    /// le salon pendant la lecture.
    pub(super) fn render_thread_dive(
        &mut self,
        room: &Salon,
        root: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let language = crate::i18n::language();
        // Affiché : lu (écrit seulement quand le repère avance).
        self.mark_thread_read(&room.id, root);
        let me = self.user_id().to_owned();
        let root_message = self
            .active_messages()
            .iter()
            .find(|message| message.event_id == root)
            .cloned();
        let replies: Vec<Message> = thread_replies(self.active_messages(), root).cloned().collect();
        let pending: Vec<(Message, super::chat::SendState)> = self
            .pending
            .iter()
            .filter(|pending| {
                pending.room == room.id && pending.edit.is_none() && pending.thread.as_deref() == Some(root)
            })
            .map(|pending| {
                (
                    self.pending_message(pending),
                    super::chat::SendState {
                        transaction: pending.transaction.clone(),
                        text: pending.text.clone(),
                        error: pending.error.clone(),
                    },
                )
            })
            .collect();
        let total = replies.len() + pending.len();
        if self.thread_panel.seen != Some(total) {
            self.thread_panel.seen = Some(total);
            self.thread_panel.scroll.scroll_to_bottom();
        }
        let info = thread_of_root(self.active_messages(), root);
        let first_new = replies
            .iter()
            .position(|reply| reply.ts > self.thread_panel.new_since && reply.sender_id != me);

        // Chaque message est un enfant direct de la zone qui défile (pour
        // `scroll_to_item`) ; l'espace du haut garde les messages en bas
        // quand le fil est court.
        let wrap = |element: AnyElement| div().flex_shrink_0().flex().flex_col().child(element).into_any_element();
        let mut items: Vec<AnyElement> = vec![div().flex_grow(1.).min_h(px(14.)).into_any_element()];
        let mut anchors: Vec<(usize, String)> = vec![];
        let root_ts = match &root_message {
            Some(message) => {
                anchors.push((items.len(), message.event_id.clone()));
                items.push(wrap(self.thread_root_card(message, window, cx)));
                message.ts
            }
            None => {
                items.push(wrap(
                    div()
                        .mx(px(20.))
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(16.))
                        .bg(p.card)
                        .border_1()
                        .border_color(p.border)
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child(match info.root_text.as_deref() {
                            Some(text) => format!("« {} »", extrait(text)),
                            None => t("gpui.threads.rootMissing").to_owned(),
                        })
                        .into_any_element(),
                ));
                replies.first().map_or(0, |reply| reply.ts)
            }
        };
        items.push(wrap(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(25.))
                .pt(px(14.))
                .pb(px(10.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(if total == 0 {
                    // Nouveau fil : rien à compter encore.
                    t("gpui.threads.noReplies").to_owned()
                } else {
                    crate::i18n::args_in(language, "gpui.threads.replies", &[("count", total.to_string())])
                        .to_uppercase()
                })
                .child(div().flex_1().h(px(1.)).bg(p.border))
                .into_any_element(),
        ));
        // Les images qui se suivent forment un album, comme dans le salon.
        // La première réponse ne répète pas la date du départ.
        let groups = albums::groups(&replies);
        let mut previous = Some((String::new(), root_ts));
        for (row, range) in groups.iter().enumerate() {
            if first_new.is_some_and(|new| range.contains(&new)) {
                items.push(wrap(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(25.))
                        .pt(px(14.))
                        .pb(px(2.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.accent)
                        .when(self.preview_mode, |d| d.child(self.record_bounds("thread-new-divider")))
                        .child(div().flex_1().h(px(1.)).bg(p.accent.opacity(0.45)))
                        .child(t("gpui.threads.newDivider"))
                        .into_any_element(),
                ));
                previous = Some((String::new(), replies[range.start].ts));
            }
            for message in &replies[range.clone()] {
                anchors.push((items.len(), message.event_id.clone()));
            }
            let element = if range.len() > 1 {
                self.render_album(replies[range.clone()].to_vec(), previous.clone(), row == 0, window, cx)
            } else {
                self.render_chat_message(replies[range.start].clone(), previous.clone(), row == 0, None, None, window, cx)
            };
            items.push(wrap(element));
            let last = &replies[range.end - 1];
            previous = Some((last.sender_id.clone(), last.ts));
        }
        for (message, state) in pending {
            let ts = message.ts;
            let row = self.render_chat_message(message, previous.clone(), false, None, Some(state), window, cx);
            items.push(wrap(row));
            previous = Some((me.clone(), ts));
        }
        items.push(div().flex_shrink_0().h(px(18.)).into_any_element());
        self.thread_panel.anchors = anchors;

        let news = self.room_news(root);
        let pill = (news > 0).then(|| {
            let label = t_args(
                "gpui.threads.roomNews",
                &[("count", news.to_string()), ("room", room.name.clone())],
            );
            div()
                .absolute()
                .top(px(10.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    self.bare_control("thread-room-news", UiAction::CloseThread, cx)
                        .relative()
                        .gap(px(6.))
                        .px(px(14.))
                        .py(px(6.))
                        .rounded(px(16.))
                        .bg(p.accent_container)
                        .text_color(p.on_accent_container)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow_lg()
                        .child(self.record_bounds("thread-room-news"))
                        .child(Icon::new(IconName::ChevronLeft).size(px(13.)))
                        .child(label),
                )
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .child(self.record_bounds("thread-dive"))
            // Même ancre que la liste du salon (lecteur intégré, etc.).
            .child(self.record_bounds("chat-message-list"))
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("thread-view-{}", key_of(root))))
            })
            .child(self.chat_width_probe(cx))
            .child(
                div()
                    .id("thread-dive-scroll")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.thread_panel.scroll)
                    .children(items),
            )
            .children(pill)
            .child(self.scrollbar_over("thread", ScrollbarAxis::Vertical, &self.thread_panel.scroll))
            .into_any_element()
    }

    /// Départ du fil, en tête de la vue : le même rendu qu'un message du
    /// salon (médias, vidéo, sondage, aperçu de lien, actions, menu), dans
    /// une carte avec « Départ du fil » et sa date.
    fn thread_root_card(
        &mut self,
        message: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let now = chrono::Utc::now().timestamp_millis();
        let key = format!("thread-root-{}", message.id);
        let label = t("gpui.threads.rootLabel");
        let mut chars = label.chars();
        let label: String = chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect())
            .unwrap_or_default();
        // Même jour, auteur vide : ni séparateur de date ni suite.
        let row = self.render_chat_message(message.clone(), Some((String::new(), message.ts)), true, None, None, window, cx);
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .mx(px(12.))
            .pt(px(10.))
            .pb(px(8.))
            .rounded(px(16.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
            .child(
                div()
                    .px(px(25.))
                    .pb(px(6.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(format!("{label} · {}", when(message.ts, now))),
            )
            .child(row)
            .into_any_element()
    }

    /// Liste des fils du salon, en menu sous le bouton Fils : onglets Tous /
    /// Suivis / Non lus, un fil par ligne, la règle du suivi en pied.
    pub(super) fn render_threads_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.thread_panel.menu || self.open_thread_root().is_some() {
            return div().into_any_element();
        }
        let Some(anchor) = self.module_bounds.borrow().get("header-threads").copied() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let language = crate::i18n::language();
        let now = chrono::Utc::now().timestamp_millis();
        let viewport = window.viewport_size();
        let width = px(380.).min(viewport.width - px(16.));
        let left = (anchor.right() - width).max(px(8.));
        let top = anchor.bottom() + px(6.);
        let max_height = (viewport.height - top - px(16.)).max(px(160.)).min(px(480.));
        let filter = self.thread_panel.filter;
        let entries = self.listed_threads();
        let mut tabs = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(14.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                div()
                    .mr(px(6.))
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(14.))
                    .text_color(p.text)
                    .child(t("gpui.threads.title")),
            );
        for (key, label, value) in [
            ("all", "gpui.threads.tabAll", ThreadFilter::All),
            ("followed", "gpui.threads.tabFollowed", ThreadFilter::Followed),
            ("unread", "gpui.threads.tabUnread", ThreadFilter::Unread),
        ] {
            let selected = filter == value;
            let probe = format!("threads-tab-{key}");
            tabs = tabs.child(
                self.control(SharedString::from(probe.clone()), UiAction::ThreadFilter(key), cx)
                    .relative()
                    .px(px(11.))
                    .py(px(4.))
                    .rounded_full()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(selected, |d| d.bg(p.accent_container).text_color(p.accent))
                    // `control` porte déjà son survol.
                    .when(!selected, |d| d.text_color(p.muted))
                    .when(self.preview_mode, |d| d.child(self.record_bounds(&probe)))
                    .child(t(label)),
            );
        }
        let mut list = div()
            .id("threads-list")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.thread_panel.list_scroll);
        if self.preview_mode {
            list = list.child(self.record_bounds("threads-list"));
        }
        if entries.is_empty() {
            list = list.child(
                div()
                    .px(px(14.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(12.))
                    .line_height(relative(1.4))
                    .text_color(p.muted)
                    .child(t(match filter {
                        ThreadFilter::All => "gpui.threads.empty",
                        ThreadFilter::Followed => "gpui.threads.emptyFollowed",
                        ThreadFilter::Unread => "gpui.threads.emptyUnread",
                    })),
            );
        }
        for (entry, activity) in entries {
            let key = format!("thread-row-{}", key_of(&entry.root_id));
            let badge = self.activity_badge(&format!("thread-badge-row-{}", key_of(&entry.root_id)), activity);
            // Départ inconnu : pas d'initiale tirée du libellé, l'icône du fil.
            let avatar = match &entry.root_user {
                Some(name) => self.avatar_tile(entry.root_avatar.as_deref(), name, 30., true),
                None => div()
                    .flex_shrink_0()
                    .size(px(30.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.high)
                    .text_color(p.muted)
                    .child(Icon::new(IconName::MessageCircle).size(px(14.)))
                    .into_any_element(),
            };
            let name = entry
                .root_user
                .clone()
                .unwrap_or_else(|| t("gpui.threads.rootMissing").to_owned());
            let latest = latest_label(language, entry.latest_ts, now);
            let mut head = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(name),
                );
            if let Some(ts) = entry.root_ts {
                head = head.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(when(ts, now)),
                );
            }
            head = head.child(div().flex_1()).children(badge);
            let hover = p.high;
            let row = self
                .bare_control(SharedString::from(key.clone()), UiAction::OpenThread(entry.root_id.clone()), cx)
                .relative()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .justify_start()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .border_t_1()
                .border_color(p.border)
                .hover(move |d| d.bg(hover))
                .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .text_size(px(12.))
                        .child(head)
                        .children(entry.root_text.clone().filter(|text| !text.is_empty()).map(|text| {
                            div().min_w_0().truncate().text_color(p.text).child(text)
                        }))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .child(summary_label(language, entry.count, &latest, true)),
                        ),
                );
            list = list.child(row);
        }
        div()
            .id("threads-menu")
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .max_h(max_height)
            .flex()
            .flex_col()
            .rounded(px(18.))
            .bg(p.card)
            .border_1()
            .border_color(p.outline_variant)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                // Le bouton Fils referme lui-même son menu.
                if !anchor.contains(&event.position) {
                    this.thread_panel.menu = false;
                    cx.notify();
                }
            }))
            .child(self.record_bounds("threads-menu"))
            .child(tabs)
            .child(list)
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(14.))
                    .pt(px(10.))
                    .pb(px(12.))
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(11.))
                    .line_height(relative(1.45))
                    .text_color(p.muted)
                    .child(t("gpui.threads.followHint")),
            )
            .with_animation(
                ElementId::NamedInteger("threads-menu".into(), self.thread_panel.menu_opened),
                Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint()),
                |menu, delta| menu.opacity(delta).mt(px(-8. * (1. - delta))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : la glob de `gpui` y ferait de `#[test]` la
    // macro de GPUI.
    use super::{
        composer_hint, composer_placeholder, extrait, latest_label, reply_thread, room_news, summary_label,
        tag_label, thread_activity, thread_entries, thread_of_root, visible_groups, ThreadActivity,
        ThreadReads, EXTRAIT_MAX,
    };
    use sion_matrix::{DansFil, Message, ResumeFil};
    use std::collections::BTreeMap;

    fn message(id: &str, user: &str, text: &str) -> Message {
        Message {
            id: id.into(),
            event_id: id.into(),
            transaction_id: None,
            sender_id: format!("@{}:hs", user.to_lowercase()),
            user: user.into(),
            role: "user",
            avatar_url: None,
            ts: 0,
            text: text.into(),
            formatted_body: None,
            msgtype: Some("m.text".into()),
            attachments: None,
            edited: None,
            reply_to: None,
            reactions: None,
            poll: None,
            thread: None,
            thread_summary: None,
        }
    }

    fn fil(racine: &str, user: Option<&str>) -> DansFil {
        DansFil {
            root_id: racine.into(),
            root_sender_id: None,
            root_user: user.map(Into::into),
            root_text: Some("Salut !".into()),
            falling_back: true,
        }
    }

    fn reponse(id: &str, user: &str, racine: &str, ts: i64) -> Message {
        let mut m = message(id, user, "réponse");
        m.ts = ts;
        m.thread = Some(fil(racine, Some("Camille")));
        m
    }

    fn lecture<'a>(
        markers: &'a BTreeMap<String, i64>,
        follow: &'a BTreeMap<String, bool>,
        room_marker: i64,
        separate: bool,
    ) -> ThreadReads<'a> {
        ThreadReads { me: "@moi:hs", markers, follow, room_marker, separate }
    }

    #[test]
    fn on_suit_les_fils_lances_repondus_ou_mentionnes() {
        let none = BTreeMap::new();
        let nobody = BTreeMap::new();
        let reads = lecture(&nobody, &none, 0, true);
        let mut depart = message("$a", "Moi", "Salut");
        depart.ts = 1;
        let autres = vec![message("$b", "Camille", "Salut"), reponse("$b1", "Lou", "$b", 5)];
        let lance = vec![depart, reponse("$a1", "Lou", "$a", 5)];
        assert!(thread_activity(&lance, "$a", &reads).followed);
        assert!(!thread_activity(&autres, "$b", &reads).followed);
        let mut repondu = autres.clone();
        repondu.push(reponse("$b2", "Moi", "$b", 6));
        assert!(thread_activity(&repondu, "$b", &reads).followed);
        let mut mentionne = autres.clone();
        mentionne[1].formatted_body = Some("<a href=\"https://matrix.to/#/@moi:hs\">Moi</a> tu vois ?".into());
        let activite = thread_activity(&mentionne, "$b", &reads);
        assert_eq!(activite, ThreadActivity { followed: true, unread: 1, mention: true });
        // Le choix à la main l'emporte.
        let non = BTreeMap::from([("$a".to_string(), false)]);
        assert!(!thread_activity(&lance, "$a", &lecture(&nobody, &non, 0, true)).followed);
        let oui = BTreeMap::from([("$b".to_string(), true)]);
        assert!(thread_activity(&autres, "$b", &lecture(&nobody, &oui, 0, true)).followed);
    }

    #[test]
    fn non_lues_apres_le_repere_du_fil_sauf_les_miennes() {
        let messages = vec![
            message("$a", "Camille", "Salut"),
            reponse("$a1", "Lou", "$a", 10),
            reponse("$a2", "Moi", "$a", 20),
            reponse("$a3", "Alex", "$a", 30),
            reponse("$a4", "Lou", "$a", 40),
        ];
        let none = BTreeMap::new();
        let nobody = BTreeMap::new();
        let markers = BTreeMap::from([("$a".to_string(), 25)]);
        // Fils à part : seul le repère du fil compte.
        assert_eq!(thread_activity(&messages, "$a", &lecture(&markers, &none, 100, true)).unread, 2);
        // Sans repère : celui du salon.
        assert_eq!(thread_activity(&messages, "$a", &lecture(&nobody, &none, 15, true)).unread, 2);
        // Conversation : lire le salon lit le fil.
        assert_eq!(thread_activity(&messages, "$a", &lecture(&markers, &none, 35, false)).unread, 1);
        assert_eq!(thread_activity(&messages, "$a", &lecture(&markers, &none, 100, false)).unread, 0);
    }

    #[test]
    fn reponse_a_un_message_ordinaire_reste_hors_fil() {
        assert_eq!(reply_thread(&message("$a", "Sam", "ce soir ?")), None);
    }

    #[test]
    fn reponse_a_une_reponse_de_fil_va_dans_son_fil() {
        let mut lou = message("$lou", "Lou", "chez moi aussi");
        lou.thread = Some(fil("$racine", Some("Camille")));
        let fil = reply_thread(&lou).unwrap();
        assert_eq!((fil.root_id.as_str(), fil.root_user.as_deref()), ("$racine", Some("Camille")));
        // Une réponse choisie est une vraie réponse, jamais un repli.
        assert!(!fil.falling_back);
    }

    #[test]
    fn reponse_au_depart_d_un_fil_va_dans_ce_fil() {
        let mut racine = message("$racine", "Camille", "Salut **tout le monde**");
        racine.thread_summary = Some(ResumeFil {
            count: 4,
            participants: vec!["@alex:hs".into()],
            latest_event_id: "$z".into(),
            latest_ts: 0,
        });
        let fil = reply_thread(&racine).unwrap();
        assert_eq!(fil.root_id, "$racine");
        assert_eq!(fil.root_user.as_deref(), Some("Camille"));
    }

    #[test]
    fn la_carte_du_fil_se_reduit_sous_une_bulle_etroite() {
        use super::{summary_card, SummaryCard};
        let image = |width: i64, height: i64| {
            let mut message = message("$m", "@moi:test", "");
            message.attachments = Some(vec![sion_matrix::PieceJointe {
                id: "a".into(),
                name: "image.png".into(),
                size: 1,
                mime_type: "image/png".into(),
                url: "mxc://test/a".into(),
                thumbnail_url: None,
                width: Some(width),
                height: Some(height),
            }]);
            message
        };
        // Capture de téléphone : vignette de 67 px.
        assert_eq!(summary_card(&image(300, 900), 400.), SummaryCard::Mini);
        // Portrait moins haut : 133 px.
        assert_eq!(summary_card(&image(600, 900), 400.), SummaryCard::Compact);
        // Paysage : 300 px.
        assert_eq!(summary_card(&image(640, 360), 400.), SummaryCard::Full);
        assert_eq!(summary_card(&message("$m", "@a:test", "Ok"), 400.), SummaryCard::Mini);
        assert_eq!(summary_card(&message("$m", "@a:test", "Partant pour ce soir ?"), 400.), SummaryCard::Compact);
        assert_eq!(
            summary_card(&message("$m", "@a:test", "Salut ! Quelqu’un a testé la nouvelle version ce matin ?"), 400.),
            SummaryCard::Full
        );
        // Un lien (aperçu) ou un fichier : bulle large.
        assert_eq!(summary_card(&message("$m", "@a:test", "https://sion.test"), 400.), SummaryCard::Full);
        let mut fichier = image(10, 10);
        fichier.attachments.as_mut().unwrap()[0].mime_type = "application/pdf".into();
        assert_eq!(summary_card(&fichier, 400.), SummaryCard::Full);
    }

    #[test]
    fn extrait_coupe_au_mot() {
        assert_eq!(extrait("Salut !"), "Salut !");
        let long = "Quelqu’un a testé la nouvelle version de Sion ce matin avant le café ?";
        let coupe = extrait(long);
        assert!(coupe.ends_with('…') && coupe.chars().count() <= EXTRAIT_MAX + 1, "{coupe}");
        assert!(long.starts_with(coupe.trim_end_matches('…')), "{coupe}");
    }

    #[test]
    fn libelles_en_francais_et_en_anglais() {
        assert_eq!(
            summary_label("fr", 1, "dernière à 09:41", false),
            "1 réponse dans ce fil · dernière à 09:41"
        );
        assert_eq!(summary_label("fr", 4, "", false), "4 réponses dans ce fil");
        assert_eq!(summary_label("fr", 4, "", true), "4 réponses");
        assert_eq!(summary_label("en", 1, "", false), "1 reply in this thread");
        assert_eq!(
            summary_label("en", 4, "last at 09:41", true),
            "4 replies · last at 09:41"
        );
        let mut fil = fil("$r", Some("Camille"));
        assert_eq!(tag_label("fr", &fil), "Fil de Camille");
        assert_eq!(tag_label("en", &fil), "Camille’s thread");
        assert_eq!(composer_hint("fr", &fil), "Reste dans le fil de Camille");
        assert_eq!(composer_hint("en", &fil), "Stays in Camille’s thread");
        fil.root_user = None;
        assert_eq!(tag_label("fr", &fil), "Dans un fil");
        assert_eq!(composer_hint("en", &fil), "Stays in this thread");
    }

    #[test]
    fn derniere_reponse_a_l_heure_le_jour_meme_sinon_a_la_date() {
        let now = 1_765_000_000_000;
        assert!(latest_label("fr", now, now).starts_with("dernière à "));
        assert!(latest_label("fr", now - 3 * 86_400_000, now).starts_with("dernière le "));
        assert!(latest_label("en", now - 3 * 86_400_000, now).starts_with("last on "));
    }

    #[test]
    fn liste_des_fils_du_plus_recent_au_plus_ancien() {
        let mut camille = message("$camille", "Camille", "Salut !");
        camille.thread_summary = Some(ResumeFil {
            count: 2,
            participants: vec!["@alex:hs".into()],
            latest_event_id: "$b".into(),
            latest_ts: 20,
        });
        let messages = vec![
            camille,
            reponse("$a", "Alex", "$camille", 10),
            reponse("$b", "Lou", "$camille", 20),
            // Départ hors des messages chargés : ses réponses font le compte.
            reponse("$c", "Sam", "$ancien", 30),
            reponse("$d", "Alex", "$ancien", 40),
            message("$e", "Sam", "hors fil"),
        ];
        let entries = thread_entries(&messages);
        assert_eq!(entries.len(), 2);
        assert_eq!(
            (entries[0].root_id.as_str(), entries[0].count, entries[0].latest_ts, entries[0].root_ts),
            ("$ancien", 2, 40, None)
        );
        assert_eq!(
            (entries[1].root_id.as_str(), entries[1].count, entries[1].latest_ts, entries[1].root_ts),
            ("$camille", 2, 20, Some(0))
        );
        assert_eq!(entries[1].root_text.as_deref(), Some("Salut !"));
    }

    #[test]
    fn fils_a_part_retire_les_reponses_du_salon() {
        let messages = vec![
            message("$camille", "Camille", "Salut !"),
            reponse("$a", "Alex", "$camille", 10),
            message("$sam", "Sam", "ce soir ?"),
            reponse("$b", "Lou", "$camille", 20),
        ];
        assert_eq!(visible_groups(&messages, false).len(), 4);
        let rows = visible_groups(&messages, true);
        assert_eq!(rows, vec![0..1, 2..3]);
    }

    #[test]
    fn nouveaux_messages_du_salon_pendant_la_lecture_d_un_fil() {
        let moi = "@moi:sion.test";
        let mut messages = vec![
            message("$camille", "Camille", "Salut !"),
            message("$sam", "Sam", "ce soir ?"),
            reponse("$a", "Alex", "$camille", 10),
            reponse("$b", "Lou", "$autre", 20),
            message("$lou", "Lou", "à 21 h"),
        ];
        let mut mien = message("$moi", "Moi", "j'arrive");
        mien.sender_id = moi.into();
        messages.push(mien);
        // Ouvert après Sam : Lou (salon) compte, ma réponse et ce fil non ;
        // la réponse à un autre fil compte en Conversation seulement.
        assert_eq!(room_news(&messages, Some("$sam"), "$camille", moi, true), 1);
        assert_eq!(room_news(&messages, Some("$sam"), "$camille", moi, false), 2);
        assert_eq!(room_news(&messages, Some("$moi"), "$camille", moi, true), 0);
        // Repère inconnu (historique rechargé) : rien plutôt qu'un faux compte.
        assert_eq!(room_news(&messages, Some("$perdu"), "$camille", moi, true), 0);
        assert_eq!(room_news(&messages, None, "$camille", moi, true), 0);
    }

    #[test]
    fn invite_de_la_saisie_dans_un_fil() {
        let fil = fil("$racine", Some("Camille"));
        assert_eq!(composer_placeholder("fr", &fil), "Répondre dans le fil de Camille…");
        assert_eq!(composer_placeholder("en", &fil), "Reply in Camille’s thread…");
        let inconnu = DansFil { root_user: None, ..fil };
        assert_eq!(composer_placeholder("fr", &inconnu), "Répondre dans ce fil…");
    }

    #[test]
    fn echo_local_d_un_message_envoye_au_fil() {
        let messages = vec![message("$camille", "Camille", "Salut !"), reponse("$a", "Alex", "$ancien", 1)];
        let charge = thread_of_root(&messages, "$camille");
        assert_eq!(charge.root_user.as_deref(), Some("Camille"));
        assert!(charge.falling_back);
        // Départ non chargé : ce qu'en disent ses réponses.
        let ancien = thread_of_root(&messages, "$ancien");
        assert_eq!(ancien.root_user.as_deref(), Some("Camille"));
        assert_eq!(thread_of_root(&messages, "$inconnu").root_user, None);
    }
}
