//! Fils de discussion (`m.thread`). Deux affichages, réglés par personne
//! (Paramètres › Disposition) :
//!
//! - « Conversation » (par défaut) : les réponses d'un fil restent dans le
//!   salon, à leur heure, avec le nom du fil au-dessus de la bulle ; le
//!   message de départ porte une ligne « N réponses dans ce fil » ;
//! - « Fils à part » : les réponses quittent le salon, le départ porte un
//!   résumé et le fil s'ouvre dans le module Fils.
//!
//! Le module Fils (bouton de l'en-tête) liste les fils du salon et montre un
//! fil avec sa propre saisie. Le moteur (`sion_matrix::DansFil`, `ResumeFil`)
//! fournit la place de chaque message ; « Répondre » garde la réponse dans
//! son fil, côté moteur.
use super::*;
use std::ops::Range;

/// Longueur maximale de l'extrait du message de départ, en caractères.
const EXTRAIT_MAX: usize = 40;

/// État du module Fils : la liste, ou un fil ouvert.
#[derive(Default)]
pub(super) struct ThreadPanel {
    /// Salon et départ du fil ouvert ; `None` (ou un autre salon) : la liste.
    pub open: Option<(String, String)>,
    pub scroll: ScrollHandle,
    pub list_scroll: ScrollHandle,
    /// Messages du fil au dernier rendu : un message de plus (reçu ou
    /// envoyé) ramène la vue en bas, comme le salon.
    pub seen: Option<usize>,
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
/// réponses de fil disparaît (elles vivent dans le module Fils).
pub(super) fn visible_groups(messages: &[Message], separate: bool) -> Vec<Range<usize>> {
    let mut rows = albums::groups(messages);
    if separate {
        rows.retain(|row| !row.clone().all(|index| messages[index].thread.is_some()));
    }
    rows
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

/// Indication sous la cible d'une réponse, dans la saisie.
pub(super) fn composer_hint(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.composerHint", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.composerHintUnknown").to_owned(),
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

    /// Ouvre le fil lancé par `root` dans le module Fils (ouvert au besoin).
    /// `focus` : la saisie du fil prend la main (Répondre).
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
        let same = self
            .thread_panel
            .open
            .as_ref()
            .is_some_and(|(open_room, open_root)| open_room == &room && open_root == &root);
        if !same {
            self.thread_composer
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.thread_panel.open = Some((room, root));
        self.thread_panel.seen = None;
        if !self.preferences.panels.iter().any(|panel| panel == "threads") {
            self.preferences.panels.push("threads".into());
            self.persist();
        }
        if focus {
            self.thread_composer
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// Envoie la saisie du module Fils dans le fil ouvert.
    pub(super) fn send_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((room, root)) = self.thread_panel.open.clone() else {
            return;
        };
        if self.preferences.active_room.as_deref() != Some(room.as_str()) {
            return;
        }
        let text = self.thread_composer.read(cx).value().to_string();
        if text.trim().is_empty() || !self.can_write() {
            return;
        }
        let transaction = uuid::Uuid::new_v4().to_string();
        self.pending.push(PendingMessage {
            room: room.clone(),
            transaction: transaction.clone(),
            text: text.clone(),
            reply: None,
            edit: None,
            thread: Some(root.clone()),
            error: None,
            server_event: None,
            created: chrono::Utc::now().timestamp_millis(),
        });
        self.backend.dispatch(Action::Send {
            room: room.clone(),
            text,
            reply: None,
            edit: None,
            thread: Some(root),
            transaction,
        });
        self.thread_composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.mark_room_read(&room);
        self.refresh_list();
        cx.notify();
    }

    /// Nom du fil au-dessus de la bulle (Conversation) ; un clic ouvre le
    /// fil dans le module Fils.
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

    /// Ligne sous le message de départ ; un clic ouvre le fil. En « Fils à
    /// part », les dernières personnes qui ont répondu la précèdent.
    pub(super) fn thread_summary_line(
        &mut self,
        message_id: &str,
        root_id: &str,
        summary: &sion_matrix::ResumeFil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let separate = self.threads_separate();
        let language = crate::i18n::language();
        let latest = latest_label(language, summary.latest_ts, chrono::Utc::now().timestamp_millis());
        let label = summary_label(language, summary.count, &latest, separate);
        let mut faces = Vec::new();
        if separate {
            for person in summary.participants.iter().take(3) {
                let known = self
                    .active_messages()
                    .iter()
                    .rev()
                    .find(|message| &message.sender_id == person)
                    .map(|message| (message.avatar_url.clone(), message.user.clone()));
                let (url, name) = known.unwrap_or((None, person.trim_start_matches('@').to_owned()));
                faces.push(self.avatar_tile(url.as_deref(), &name, 18., true));
            }
        }
        let action = UiAction::OpenThread(root_id.to_owned());
        div()
            .id(SharedString::from(format!("thread-summary-{message_id}")))
            .relative()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("thread-summary-{message_id}")))
            })
            .mt_1()
            .px_1()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.accent)
            .cursor_pointer()
            .hover(|d| d.underline())
            .when(!faces.is_empty(), |d| {
                d.child(div().flex().items_center().gap(px(2.)).children(faces))
            })
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }

    /// Corps du module Fils : le fil ouvert dans ce salon, sinon la liste.
    pub(super) fn render_threads_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = self.preferences.active_room.clone().unwrap_or_default();
        match self.thread_panel.open.clone() {
            Some((open_room, root)) if open_room == room => {
                self.render_thread_view(&room, &root, window, cx)
            }
            _ => self.render_thread_list(cx),
        }
    }

    fn render_thread_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let language = crate::i18n::language();
        let now = chrono::Utc::now().timestamp_millis();
        let entries = thread_entries(self.active_messages());
        let mut list = div()
            .id("threads-list")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(6.))
            .pb(px(6.))
            .overflow_y_scroll()
            .track_scroll(&self.thread_panel.list_scroll);
        if self.preview_mode {
            list = list.child(self.record_bounds("threads-list"));
        }
        if entries.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(12.))
                    .line_height(relative(1.4))
                    .text_color(p.muted)
                    .child(t("gpui.threads.empty")),
            );
        }
        for entry in entries {
            let key = format!("thread-row-{}", key_of(&entry.root_id));
            // Départ inconnu : pas d'initiale tirée du libellé, l'icône du fil.
            let avatar = match &entry.root_user {
                Some(name) => self.avatar_tile(entry.root_avatar.as_deref(), name, 28., true),
                None => div()
                    .flex_shrink_0()
                    .size(px(28.))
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
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(when(ts, now)),
                );
            }
            let row = self
                .bare_control(SharedString::from(key.clone()), UiAction::OpenThread(entry.root_id.clone()), cx)
                .relative()
                .w_full()
                .min_w_0()
                .justify_start()
                .items_start()
                .gap(px(8.))
                .px(px(8.))
                .py(px(8.))
                .hover(|d| d.bg(p.high))
                .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .text_size(px(12.))
                        .child(head)
                        .child(
                            div()
                                .line_clamp(2)
                                .text_color(p.text)
                                .child(entry.root_text.clone().unwrap_or_default()),
                        )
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
        list.into_any_element()
    }

    fn render_thread_view(
        &mut self,
        room: &str,
        root: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let language = crate::i18n::language();
        let root_message = self
            .active_messages()
            .iter()
            .find(|message| message.event_id == root)
            .cloned();
        let replies: Vec<Message> = thread_replies(self.active_messages(), root).cloned().collect();
        let pending: Vec<(Message, Option<String>, String)> = self
            .pending
            .iter()
            .filter(|pending| {
                pending.room == room && pending.edit.is_none() && pending.thread.as_deref() == Some(root)
            })
            .map(|pending| {
                (
                    self.pending_message(pending),
                    pending.error.clone(),
                    pending.transaction.clone(),
                )
            })
            .collect();
        let total = replies.len() + pending.len();
        if self.thread_panel.seen != Some(total) {
            self.thread_panel.seen = Some(total);
            self.thread_panel.scroll.scroll_to_bottom();
        }
        let info = thread_of_root(self.active_messages(), root);
        let room_name = self
            .active_room()
            .map(|room| room.name.clone())
            .unwrap_or_default();

        let header = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .pb(px(6.))
            .child(
                self.icon_control("thread-back", IconName::ChevronLeft, UiAction::CloseThread, cx)
                    .relative()
                    .when(self.preview_mode, |d| d.child(self.record_bounds("thread-back")))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.threads.back")).build(window, cx)
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(tag_label(language, &info)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(format!("# {room_name}")),
                    ),
            );

        let mut messages = div()
            .id("thread-messages")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .pb(px(6.))
            .overflow_y_scroll()
            .track_scroll(&self.thread_panel.scroll);
        if self.preview_mode {
            messages = messages
                .child(self.record_bounds(&format!("thread-view-{}", key_of(root))));
        }
        match &root_message {
            Some(message) => {
                let row = self.thread_message(message, "thread-root", None, cx);
                messages = messages.child(row);
            }
            None => {
                messages = messages.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(match info.root_text.as_deref() {
                            Some(text) => format!("« {} »", extrait(text)),
                            None => t("gpui.threads.rootMissing").to_owned(),
                        }),
                );
            }
        }
        messages = messages.child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px_3()
                .py(px(6.))
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.outline)
                .child(
                    crate::i18n::args_in(language, "gpui.threads.replies", &[("count", total.to_string())])
                        .to_uppercase(),
                )
                .child(div().flex_1().h(px(1.)).bg(p.highest)),
        );
        for message in &replies {
            let row = self.thread_message(message, "thread-message", None, cx);
            messages = messages.child(row);
        }
        for (message, error, transaction) in &pending {
            let state = Some((error.clone(), transaction.clone()));
            let row = self.thread_message(message, "thread-pending", state, cx);
            messages = messages.child(row);
        }

        let can_write = self.can_write();
        let composer = div()
            .flex_shrink_0()
            .mx(px(8.))
            .mb(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .py(px(2.))
            .flex()
            .items_end()
            .gap(px(4.))
            .rounded(px(12.))
            .bg(p.high)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .child(self.record_bounds("thread-composer"))
                    .child(
                        Textarea::new(&self.thread_composer)
                            .xsmall()
                            .appearance(false)
                            .bordered(false)
                            .disabled(!can_write)
                            .px(px(0.))
                            .py(px(6.))
                            .text_size(px(13.))
                            .line_height(relative(1.5)),
                    ),
            )
            .child(
                self.icon_control("thread-send", IconName::Send, UiAction::SendThread, cx)
                    .relative()
                    .text_color(p.accent)
                    .when(self.preview_mode, |d| d.child(self.record_bounds("thread-send"))),
            );

        div()
            .id("thread-view")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(header)
            .child(messages)
            .child(composer)
            .into_any_element()
    }

    /// Message compact du module Fils : avatar, nom, heure, texte, pièces
    /// jointes par leur nom. `pending` : (erreur, transaction) d'un envoi.
    fn thread_message(
        &mut self,
        message: &Message,
        prefix: &str,
        pending: Option<(Option<String>, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let key = format!("{prefix}-{}", message.id);
        let avatar = self.avatar_tile(message.avatar_url.as_deref(), &message.user, 28., true);
        let has_body = !message.text.trim().is_empty()
            || message
                .formatted_body
                .as_deref()
                .is_some_and(|html| !html.trim().is_empty());
        let body = has_body.then(|| {
            self.message_body(
                &format!("thread-content-{}", message.id),
                &message.text,
                message.formatted_body.as_deref(),
                cx,
            )
        });
        let mut time = when(message.ts, chrono::Utc::now().timestamp_millis());
        let mut status = None;
        if let Some((error, transaction)) = pending {
            match error {
                None => time = format!("{time} · {}", t("gpui.attachmentSending")),
                Some(_) => {
                    status = Some(
                        self.control(
                            SharedString::from(format!("thread-retry-{transaction}")),
                            UiAction::RetryPending(transaction),
                            cx,
                        )
                        .px(px(6.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(t("gpui.ui.retry_send")),
                    );
                }
            }
        }
        let attachments = message
            .attachments
            .iter()
            .flatten()
            .map(|attachment| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(Icon::new(IconName::Paperclip).size(px(12.)))
                    .child(div().min_w_0().truncate().child(attachment.name.clone()))
            })
            .collect::<Vec<_>>();
        div()
            .id(SharedString::from(key.clone()))
            .relative()
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(8.))
            .px_3()
            .py(px(6.))
            .when(self.preview_mode, |d| d.child(self.record_bounds(&key)))
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(px(13.))
                    .text_color(p.text)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(message.user.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .text_size(px(10.))
                                    .text_color(p.muted)
                                    .child(time),
                            ),
                    )
                    .children(body)
                    .children(attachments)
                    .children(status),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : la glob de `gpui` y ferait de `#[test]` la
    // macro de GPUI.
    use super::{
        composer_hint, extrait, latest_label, reply_thread, summary_label, tag_label, thread_entries,
        thread_of_root, visible_groups, EXTRAIT_MAX,
    };
    use sion_matrix::{DansFil, Message, ResumeFil};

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
