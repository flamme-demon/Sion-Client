use super::*;

use gpui_component::checkbox::Checkbox;
use sion_matrix::Sondage;

/// Résultat du dépouillement d'un sondage MSC3381.
///
/// `Sondage::votes` est indexé par l'identifiant Matrix de l'**émetteur**, pas
/// par l'identifiant de réponse : une lecture `votes.get(&answer.id)` compile
/// et renvoie toujours une liste vide. Tout le comptage passe donc par ici,
/// pour que l'affichage et les tests partagent la même règle.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Depouillement {
    /// Nombre de voix par identifiant de réponse.
    pub(super) counts: BTreeMap<String, usize>,
    /// Émetteurs ayant choisi chaque réponse, dans l'ordre stable des clés.
    pub(super) voters: BTreeMap<String, Vec<String>>,
    /// Nombre d'émetteurs ayant au moins une réponse.
    pub(super) total: usize,
    /// Réponses choisies par l'utilisateur courant (vide = aucun vote).
    pub(super) mine: Vec<String>,
    /// Clos par l'auteur/modération, ou échéance passée.
    pub(super) ended: bool,
}

impl Depouillement {
    pub(super) fn count(&self, answer: &str) -> usize {
        self.counts.get(answer).copied().unwrap_or_default()
    }

    pub(super) fn has_voted(&self, answer: &str) -> bool {
        self.mine.iter().any(|id| id == answer)
    }

    /// Pourcentage arrondi comme le client de référence : aucune division par
    /// zéro, et 0 % tant que personne n'a voté.
    pub(super) fn percent(&self, answer: &str) -> usize {
        if self.total == 0 {
            return 0;
        }
        ((self.count(answer) as f64 / self.total as f64) * 100.).round() as usize
    }

    /// Choix suivant pour un clic sur `answer` : retrait si déjà choisi, sinon
    /// remplacement (choix unique) ou ajout borné à `max_selections`.
    pub(super) fn next_vote(&self, answer: &str, max_selections: i64) -> Vec<String> {
        let max = max_selections.max(1) as usize;
        if max <= 1 {
            return if self.has_voted(answer) {
                Vec::new()
            } else {
                vec![answer.to_owned()]
            };
        }
        if self.has_voted(answer) {
            self.mine
                .iter()
                .filter(|id| id.as_str() != answer)
                .cloned()
                .collect()
        } else if self.mine.len() < max {
            let mut next = self.mine.clone();
            next.push(answer.to_owned());
            next
        } else {
            self.mine.clone()
        }
    }
}

/// Dépouille `poll` pour `me`. `now` est l'horloge courante en millisecondes,
/// utilisée pour la fermeture automatique quand aucune fin explicite n'est
/// arrivée du serveur.
pub(super) fn depouiller(poll: &Sondage, me: &str, now: i64) -> Depouillement {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut voters: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total = 0;
    for (sender, answers) in &poll.votes {
        // Un vote rétracté laisse une liste vide : l'émetteur ne compte plus.
        if answers.is_empty() {
            continue;
        }
        total += 1;
        for answer in answers.iter().filter_map(|value| value.as_str()) {
            *counts.entry(answer.to_owned()).or_insert(0) += 1;
            voters
                .entry(answer.to_owned())
                .or_default()
                .push(sender.clone());
        }
    }
    let mine = poll
        .votes
        .get(me)
        .map(|answers| {
            answers
                .iter()
                .filter_map(|value| value.as_str())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let ended = poll.ended || poll.ends_ts.is_some_and(|ends| now >= ends);
    Depouillement {
        counts,
        voters,
        total,
        mine,
        ended,
    }
}

/// Nombre d'avatars votants affichés avant la pastille « +N ».
const VOTER_STACK_MAX: usize = 5;

/// Clés stables des réponses d'un sondage. `Field::key` est un `&'static str`
/// et l'ordre du formulaire suit celui de ce tableau.
pub(super) const POLL_ANSWER_KEYS: [&str; 12] = [
    "answer-0",
    "answer-1",
    "answer-2",
    "answer-3",
    "answer-4",
    "answer-5",
    "answer-6",
    "answer-7",
    "answer-8",
    "answer-9",
    "answer-10",
    "answer-11",
];

/// Presets d'échéance, dans l'ordre du sélecteur Tauri.
const POLL_DEADLINES: [(&str, &str); 7] = [
    ("none", "poll.autoEndNone"),
    ("1h", "poll.duration1h"),
    ("6h", "poll.duration6h"),
    ("24h", "poll.duration24h"),
    ("3d", "poll.duration3d"),
    ("7d", "poll.duration7d"),
    ("custom", "poll.autoEndCustom"),
];

impl SionApp {
    /// Formulaire de création, sur le modèle de `PollCreateModal.tsx` :
    /// une ligne par réponse, emoji par champ, choix multiples et échéance.
    pub(super) fn render_poll_form(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let busy = overlay.request.is_some();
        let error = overlay.error.clone();
        let deadline = overlay.data["poll_deadline"]
            .as_str()
            .unwrap_or("none")
            .to_owned();
        let multiple = overlay.flags.get("multiple").copied().unwrap_or(false);
        let secret = overlay.flags.get("secret").copied().unwrap_or(false);
        let inputs: HashMap<&'static str, Entity<InputState>> = overlay
            .fields
            .iter()
            .map(|field| (field.key, field.input.line_state().clone()))
            .collect();
        let value = |key: &str| {
            inputs
                .get(key)
                .map(|input| input.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let question = value("question");
        let answers: Vec<(usize, String)> = POLL_ANSWER_KEYS
            .iter()
            .enumerate()
            .filter(|(_, key)| inputs.contains_key(*key))
            .map(|(index, key)| (index, value(key)))
            .collect();
        let filled = answers
            .iter()
            .filter(|(_, answer)| !answer.trim().is_empty())
            .count();
        let valid = !question.trim().is_empty() && filled >= 2 && !busy;
        // Un champ de saisie bordé, comme les éditeurs de boards. La hauteur
        // n'est pas imposée : `Input` occupe son parent et cale son texte en
        // haut, donc c'est lui qui doit donner la hauteur du cadre.
        let field = |input: &Entity<InputState>| {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(5.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy)
                        .text_size(px(13.)),
                )
        };
        let emoji_button = |this: &mut Self, index: usize, cx: &mut Context<Self>| {
            this.control(
                SharedString::from(format!("poll-emoji-{index}")),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::PollEmoji(index)
                },
                cx,
            )
            .relative()
            .w(px(38.))
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .text_size(px(16.))
            .child("🙂")
            .child(this.record_bounds(&format!("poll-emoji-{index}")))
        };
        let mut body = div().flex().flex_col().gap(px(12.));
        body = body.child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(t("poll.create")),
        );
        // Question + emoji.
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    field(&inputs["question"])
                        .relative()
                        .child(self.record_bounds("poll-question")),
                )
                .child(emoji_button(self, 0, cx)),
        );
        // Une ligne par réponse : saisie, emoji, retrait.
        for (index, _) in &answers {
            let key = POLL_ANSWER_KEYS[*index];
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    field(&inputs[key])
                        .relative()
                        .child(self.record_bounds(&format!("poll-answer-field-{index}"))),
                )
                .child(emoji_button(self, index + 1, cx));
            if answers.len() > 2 {
                row = row.child(
                    self.icon_control(
                        SharedString::from(format!("poll-remove-{index}")),
                        IconName::X,
                        if busy {
                            UiAction::Noop
                        } else {
                            UiAction::PollAnswerRemove(*index)
                        },
                        cx,
                    )
                    .relative()
                    .size(px(24.))
                    .p(px(2.))
                    .child(self.record_bounds(&format!("poll-remove-{index}"))),
                );
            }
            body = body.child(row);
        }
        if answers.len() < POLL_ANSWER_KEYS.len() {
            // Un parent flex en ligne garde le bouton à la largeur du texte :
            // `Stateful` n'a pas d'alignement propre (`self_start` n'existe pas).
            body = body.child(
                div().flex().child(
                    self.control(
                        "poll-add-answer",
                        if busy {
                            UiAction::Noop
                        } else {
                            UiAction::PollAnswerAdd
                        },
                        cx,
                    )
                    .relative()
                    .text_size(px(13.))
                    .text_color(p.accent)
                    .child(format!("+ {}", t("poll.addOption")))
                    .child(self.record_bounds("poll-add-answer")),
                ),
            );
        }
        // Cases à cocher natives du thème, comme la référence (pas de glyphe ☐).
        for (key, selected) in [("multiple", multiple), ("secret", secret)] {
            let label = if key == "multiple" {
                t("poll.multiple")
            } else {
                t("gpui.ui.hide_votes_until_the_poll_ends")
            };
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .child(
                        Checkbox::new(SharedString::from(format!("poll-flag-{key}")))
                            .checked(selected)
                            .label(label)
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(UiAction::Check(key), window, cx)
                            })),
                    )
                    .child(self.record_bounds(&format!("poll-flag-{key}"))),
            );
        }
        // Échéance : un sélecteur fermé, comme le `<select>` de la référence.
        let chosen = POLL_DEADLINES
            .iter()
            .find(|(key, _)| *key == deadline)
            .map(|(_, label)| t(label))
            .unwrap_or(t("poll.autoEndNone"));
        let open = self
            .overlay
            .as_ref()
            .is_some_and(|overlay| overlay.data["poll_deadline_open"].as_bool() == Some(true));
        let mut select =
            div()
                .id("poll-deadline")
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(36.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(10.))
                .border_1()
                .border_color(if open { p.accent } else { p.border })
                .bg(p.card)
                .when(!busy, |d| {
                    d.cursor_pointer().hover(|style| style.bg(p.high))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.act(UiAction::PollDeadlineToggle, window, cx)
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(p.text)
                        .child(chosen.to_owned()),
                )
                .child(div().text_size(px(11.)).text_color(p.muted).child("⌄"))
                .child(self.record_bounds("poll-deadline"));
        if open && !busy {
            // `deferred` garde la position mais peint après tout le reste,
            // sinon le pied de la fenêtre (Annuler/Créer) passe par-dessus.
            let mut options = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(40.))
                .p(px(4.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.high)
                .shadow_lg()
                .flex()
                .flex_col()
                .occlude();
            for (key, label) in POLL_DEADLINES {
                let current = key == deadline;
                options = options.child(
                    div()
                        .id(SharedString::from(format!("poll-deadline-option-{key}")))
                        .relative()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|style| style.bg(p.highest))
                        .when(current, |d| d.bg(p.accent_container))
                        .text_size(px(13.))
                        .text_color(if current { p.accent } else { p.text })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(UiAction::PollDeadline(key), window, cx)
                        }))
                        .child(t(label))
                        .child(self.record_bounds(&format!("poll-deadline-option-{key}"))),
                );
            }
            select = select.child(gpui::deferred(options));
        }
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.))
                        .text_color(p.text)
                        .child(t("poll.autoEnd")),
                )
                .child(select),
        );
        if deadline == "custom" {
            body = body.child(
                field(&inputs["ends"])
                    .relative()
                    .child(self.record_bounds("poll-ends")),
            );
        }
        if let Some(error) = error {
            body = body.child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(0x642a36))
                    .text_color(rgb(0xffffff))
                    .child(error),
            );
        }
        let button = |id: &'static str,
                      label: String,
                      action: UiAction,
                      primary: bool,
                      cx: &mut Context<Self>|
         -> Stateful<Div> {
            let hover = Hsla {
                l: (p.accent.l - 0.08).max(0.),
                ..p.accent
            };
            div()
                .id(id)
                .cursor_pointer()
                .px(px(14.))
                .py(px(8.))
                .rounded(px(10.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(if primary { p.accent } else { p.highest })
                .text_color(if primary { p.on_accent } else { p.text })
                .when(primary, |d| d.hover(move |style| style.bg(hover)))
                .when(!primary, |d| d.hover(|style| style.bg(p.high)))
                .child(label)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)),
                )
        };
        body = body.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(button(
                    "poll-cancel",
                    t("poll.cancel").to_owned(),
                    UiAction::Close,
                    false,
                    cx,
                ))
                .child(
                    button(
                        "poll-submit",
                        t("poll.send").to_owned(),
                        if valid {
                            UiAction::Submit
                        } else {
                            UiAction::Noop
                        },
                        true,
                        cx,
                    )
                    .opacity(if valid { 1. } else { 0.5 })
                    .child(self.record_bounds("poll-submit")),
                ),
        );
        self.modal_backdrop("poll-backdrop", rgba(0x00000080), None, cx)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("poll-dialog")
                    .relative()
                    .w(px(420.))
                    .max_w(relative(0.95))
                    .max_h(relative(0.95))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .text_color(p.text)
                    .shadow_lg()
                    .child(self.record_bounds("poll-dialog"))
                    .child(body),
            )
            .into_any_element()
    }
}

impl SionApp {
    /// Carte de sondage : mêmes états et mêmes actions que `PollMessage.tsx`.
    /// `width` vient de la largeur du chat afin de ne jamais déborder en
    /// fenêtre étroite, comme le `maxWidth: 100%` de la référence.
    pub(super) fn render_poll_card(
        &mut self,
        message_id: &str,
        event_id: &str,
        poll: &Sondage,
        author: bool,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let me = self.user_id().to_owned();
        let room = self.preferences.active_room.clone().unwrap_or_default();
        let now = chrono::Utc::now().timestamp_millis();
        let tally = depouiller(poll, &me, now);
        let ended = tally.ended;
        self.schedule_poll_close(event_id, poll.ends_ts, ended, window, cx);
        // Les sondages ouverts montrent leurs résultats en direct ; les autres
        // n'affichent que le libellé d'attente jusqu'à la clôture.
        let results = ended || poll.kind == "disclosed";
        let multiple = poll.max_selections > 1;
        let can_end = author
            || self
                .details
                .get(&room)
                .is_some_and(|details| details.moi >= 50);
        // Un écho local n'a pas encore d'identifiant d'événement : ni vote ni
        // clôture ne peuvent le viser.
        let pending = event_id.starts_with('~');
        let mut card = div()
            .relative()
            .w(px(width))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(16.))
            .bg(p.high)
            .border_1()
            .border_color(p.outline_variant)
            .flex()
            .flex_col()
            .gap(px(6.));
        let mut header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(poll.question.clone()),
            );
        if ended {
            header = header.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .child(t("poll.ended")),
            );
        }
        card = card.child(header);
        for answer in &poll.answers {
            let selected = tally.has_voted(&answer.id);
            let next = tally.next_vote(&answer.id, poll.max_selections);
            let mut row = div()
                .id(SharedString::from(format!(
                    "vote-{}-{}",
                    message_id, answer.id
                )))
                .relative()
                .overflow_hidden()
                .rounded(px(10.))
                .border_1()
                .border_color(if selected {
                    p.accent
                } else {
                    p.outline_variant
                })
                .bg(p.card)
                .px(px(12.))
                .py(px(8.))
                .when(!ended && !pending, |row| {
                    let event = event_id.to_owned();
                    row.cursor_pointer()
                        .hover(|style| style.bg(p.highest))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(
                                UiAction::Mutate(
                                    Mutation::Vote,
                                    event.clone(),
                                    json!({ "answers": next.clone() }),
                                ),
                                window,
                                cx,
                            )
                        }))
                });
            if results {
                // La barre est peinte sous le contenu, largeur = pourcentage.
                row = row.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(relative(tally.percent(&answer.id) as f32 / 100.))
                        .bg(if selected {
                            p.accent_container
                        } else {
                            p.highest
                        })
                        .opacity(0.6),
                );
            }
            let mut content = div()
                .relative()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .child(
                            div()
                                .size(px(14.))
                                .flex_shrink_0()
                                .border_2()
                                .border_color(if selected { p.accent } else { p.outline })
                                .when(multiple, |dot| dot.rounded(px(4.)))
                                .when(!multiple, |dot| dot.rounded_full())
                                .when(selected, |dot| dot.bg(p.accent)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(13.))
                                .text_color(p.text)
                                .child(answer.text.clone()),
                        ),
                );
            if results {
                let mut right = div().flex().items_center().gap(px(8.)).flex_shrink_0();
                if let Some(voters) = tally.voters.get(&answer.id) {
                    right = right.child(self.render_voter_stack(voters, cx));
                }
                right = right.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(format!("{}%", tally.percent(&answer.id))),
                );
                content = content.child(right);
            }
            row = row.child(content);
            if self.preview_mode {
                row = row.child(
                    self.record_bounds(&format!("poll-answer-{}-{}", message_id, answer.id)),
                );
            }
            card = card.child(row);
        }
        let mut info = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_size(px(11.))
            .text_color(p.outline)
            .child(if results {
                t_args("poll.totalVotes", &[("count", tally.total.to_string())])
            } else {
                t("poll.hiddenUntilEnd").to_owned()
            });
        if let Some(ends) = poll.ends_ts.filter(|_| !poll.ended) {
            let date = chrono::DateTime::from_timestamp_millis(ends)
                .map(|date| {
                    date.with_timezone(&chrono::Local)
                        .format(t("gpui.fullDateTimeFormat"))
                        .to_string()
                })
                .unwrap_or_default();
            info = info.child(t_args(
                if ended {
                    "poll.closedOn"
                } else {
                    "poll.endsAt"
                },
                &[("date", date)],
            ));
        }
        let mut footer = div()
            .mt(px(4.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(info);
        if can_end && !ended && !pending {
            footer = footer.child(
                self.button(
                    SharedString::from(format!("poll-end-{message_id}")),
                    t("poll.end"),
                    UiAction::Mutate(Mutation::EndPoll, event_id.to_owned(), Value::Null),
                    cx,
                )
                .ghost(),
            );
        }
        card = card.child(footer);
        if self.preview_mode {
            card = card.child(self.record_bounds(&format!("poll-card-{message_id}")));
        }
        card.into_any_element()
    }

    /// Pile d'avatars des votants : cinq au plus, puis une pastille « +N ».
    fn render_voter_stack(&mut self, voters: &[String], cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let room = self.preferences.active_room.clone().unwrap_or_default();
        let details = self.details.get(&room).cloned();
        let extra = voters.len().saturating_sub(VOTER_STACK_MAX);
        let mut stack = div().flex().items_center();
        for (index, user) in voters.iter().take(VOTER_STACK_MAX).enumerate() {
            let member = details
                .as_ref()
                .and_then(|details| details.membres.iter().find(|m| &m.user_id == user));
            let name = member
                .map(|member| member.display_name.clone())
                .unwrap_or_else(|| user.trim_start_matches('@').to_owned());
            let avatar = member.and_then(|member| member.avatar_url.clone());
            stack = stack.child(
                div()
                    .ml(px(if index == 0 { 0. } else { -6. }))
                    .size(px(18.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.high)
                    .overflow_hidden()
                    .child(self.avatar_tile(avatar.as_deref(), &name, 16., true)),
            );
        }
        if extra > 0 {
            stack = stack.child(
                div()
                    .ml(px(-6.))
                    .h(px(18.))
                    .px(px(4.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.high)
                    .bg(p.highest)
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .flex()
                    .items_center()
                    .child(format!("+{extra}")),
            );
        }
        let _ = cx;
        stack.into_any_element()
    }

    /// Une seule temporisation par identifiant d'événement : la liste est
    /// virtualisée et ses rangées sont reconstruites au défilement.
    pub(super) fn schedule_poll_close(
        &mut self,
        event_id: &str,
        ends: Option<i64>,
        ended: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ends) = ends.filter(|_| !ended) else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        if ends <= now || !self.poll_deadlines.insert(event_id.to_owned()) {
            return;
        }
        let id = event_id.to_owned();
        let wait = Duration::from_millis((ends - now) as u64 + 250);
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(wait).await;
            let _ = view.update(cx, |this, cx| {
                this.poll_deadlines.remove(&id);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : le prélude de GPUI exporte un attribut `test`,
    // qui masquerait l'attribut natif et ferait récurser son expansion.
    use super::depouiller;
    use serde_json::json;
    use sion_matrix::{ReponseSondage, Sondage};

    fn sondage(max_selections: i64, votes: &[(&str, &[&str])], ends_ts: Option<i64>) -> Sondage {
        Sondage {
            question: "On y va ?".into(),
            kind: "disclosed",
            max_selections,
            answers: vec![
                ReponseSondage {
                    id: "0".into(),
                    text: "Oui".into(),
                },
                ReponseSondage {
                    id: "1".into(),
                    text: "Non".into(),
                },
            ],
            votes: votes
                .iter()
                .map(|(sender, answers)| {
                    (
                        (*sender).to_owned(),
                        answers
                            .iter()
                            .map(|answer| json!(answer))
                            .collect::<Vec<_>>(),
                    )
                })
                .collect(),
            ended: false,
            ends_ts,
        }
    }

    #[test]
    fn les_votes_sont_indexes_par_emetteur_et_non_par_reponse() {
        let poll = sondage(
            1,
            &[
                ("@alice:hs", &["0"]),
                ("@bob:hs", &["1"]),
                ("@carol:hs", &["1"]),
            ],
            None,
        );
        let resultat = depouiller(&poll, "@alice:hs", 0);
        assert_eq!(resultat.count("0"), 1);
        assert_eq!(resultat.count("1"), 2);
        assert_eq!(resultat.total, 3);
        assert_eq!(resultat.percent("1"), 67);
        assert!(resultat.has_voted("0"));
        assert!(!resultat.has_voted("1"));
        // La régression d'origine lisait `votes.get(&answer.id)` : cette clé
        // n'existe jamais, et alimenter une réponse nommée comme un compte ne
        // doit pas être confondu avec un vote.
        assert!(poll.votes.get("0").is_none());
    }

    #[test]
    fn plusieurs_reponses_par_emetteur_comptent_une_seule_fois_chacune() {
        let poll = sondage(2, &[("@alice:hs", &["0", "1"]), ("@bob:hs", &["1"])], None);
        let resultat = depouiller(&poll, "@bob:hs", 0);
        assert_eq!(resultat.count("0"), 1);
        assert_eq!(resultat.count("1"), 2);
        assert_eq!(resultat.total, 2);
        assert_eq!(resultat.mine, vec!["1".to_owned()]);
    }

    #[test]
    fn un_vote_retire_ne_compte_plus() {
        let poll = sondage(1, &[("@alice:hs", &[]), ("@bob:hs", &["0"])], None);
        let resultat = depouiller(&poll, "@alice:hs", 0);
        assert_eq!(resultat.total, 1);
        assert_eq!(resultat.count("0"), 1);
        assert!(resultat.mine.is_empty());
        assert_eq!(resultat.percent("0"), 100);
    }

    #[test]
    fn une_reponse_inconnue_compte_quand_meme_le_votant() {
        let poll = sondage(1, &[("@alice:hs", &["7"])], None);
        let resultat = depouiller(&poll, "@alice:hs", 0);
        assert_eq!(resultat.total, 1);
        assert_eq!(resultat.count("7"), 1);
        // La réponse n'existe pas dans `answers` : elle n'est jamais affichée.
        assert_eq!(resultat.count("0"), 0);
    }

    #[test]
    fn l_echeance_passée_clot_le_sondage() {
        let poll = sondage(1, &[("@alice:hs", &["0"])], Some(1_000));
        assert!(depouiller(&poll, "@alice:hs", 1_000).ended);
        assert!(!depouiller(&poll, "@alice:hs", 999).ended);
    }

    #[test]
    fn le_clic_bascule_ou_remplace_selon_le_nombre_de_choix() {
        let unique = depouiller(&sondage(1, &[("@alice:hs", &["0"])], None), "@alice:hs", 0);
        assert_eq!(unique.next_vote("0", 1), Vec::<String>::new());
        assert_eq!(unique.next_vote("1", 1), vec!["1".to_owned()]);

        let multiple = depouiller(&sondage(2, &[("@alice:hs", &["0"])], None), "@alice:hs", 0);
        assert_eq!(
            multiple.next_vote("1", 2),
            vec!["0".to_owned(), "1".to_owned()]
        );
        // Choix unique : un nouveau clic remplace le précédent.
        assert_eq!(multiple.next_vote("1", 1), vec!["1".to_owned()]);
        // Plafond atteint : le troisième choix n'est pas ajouté.
        let plein = depouiller(
            &sondage(2, &[("@alice:hs", &["0", "1"])], None),
            "@alice:hs",
            0,
        );
        assert_eq!(
            plein.next_vote("2", 2),
            vec!["0".to_owned(), "1".to_owned()]
        );
        assert_eq!(multiple.next_vote("0", 2), Vec::<String>::new());
    }

    #[test]
    fn sans_votant_aucun_pourcentage_n_est_calcule() {
        let resultat = depouiller(&sondage(1, &[], None), "@alice:hs", 0);
        assert_eq!(resultat.total, 0);
        assert_eq!(resultat.percent("0"), 0);
    }
}
