use super::*;
use super::components::DialogButton;

/// Libellé et rôle du bouton principal d'un formulaire : il dit ce qu'il
/// fait, et une action destructive (suppression, expulsion, bannissement,
/// retrait d'un appareil, désactivation d'un compte) est en rouge.
fn submit_presentation(form: &FormKind) -> (&'static str, DialogButton) {
    match form {
        FormKind::DeleteBoardEntry => (t("boardDelete.confirm"), DialogButton::Danger),
        FormKind::Kick => (t("gpui.roomThresholdKick"), DialogButton::Danger),
        // Même mot que l'entrée du menu (Tauri) : ce n'est pas une expulsion
        // du salon.
        FormKind::VoiceKick => (t("contextMenu.kickVoice"), DialogButton::Danger),
        FormKind::Ban => (t("gpui.roomThresholdBan"), DialogButton::Danger),
        FormKind::RemoveDevice | FormKind::DeleteAccount => {
            (t("admin.actions.confirmYes"), DialogButton::Danger)
        }
        FormKind::AdminAccount(action)
            if matches!(*action, "deactivate" | "suspend" | "demote") =>
        {
            (t("admin.actions.confirmYes"), DialogButton::Danger)
        }
        FormKind::LogoutConfirm => (t("auth.logout"), DialogButton::Primary),
        FormKind::Conservation => (t("gpui.ui.see_preview"), DialogButton::Primary),
        FormKind::ImportSound | FormKind::ImportMeme => {
            (t("gpui.ui.prepare_the_clip"), DialogButton::Primary)
        }
        _ => (t("admin.actions.confirmYes"), DialogButton::Primary),
    }
}

impl SionApp {
    pub(super) fn open_form(
        &mut self,
        kind: FormKind,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_message_preview_if_open(window);
        self.close_image_gallery(window);
        self.emoji_picker = None;
        self.clear_import_bounds();
        if matches!(kind, FormKind::CueUrl)
            || self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(&o.kind,OverlayKind::Page(page) if page.account_panel()))
        {
            self.previous_overlay = self.overlay.take();
        }
        if let Some(image) = self.login_qr.take() {
            let _ = window.drop_image(image);
        }
        let title = match kind {
            FormKind::DeleteAccount => t("account.deleteSection"),
            FormKind::CueUrl => t("soundboard.importLinkTitle"),
            FormKind::LoginQr => t("gpui.loginQr.title"),
            FormKind::LogoutConfirm => t("auth.logoutConfirmTitle"),
            FormKind::ImportSound => t("soundboard.uploadTitle"),
            FormKind::ImportMeme => t("memeboard.importTitle"),
            FormKind::CreateRoom => t("gpui.ui.new_channel"),
            FormKind::CreateSpace => t("gpui.ui.new_space"),
            FormKind::JoinRoom => t("gpui.ui.join_a_channel"),
            FormKind::DirectMessage => t("gpui.ui.new_conversation"),
            FormKind::Password => t("gpui.ui.change_password"),
            FormKind::Recover => t("gpui.ui.recover_encrypted_messages"),
            FormKind::InitializeEncryption => t("gpui.ui.set_up_encrypted_backup"),
            FormKind::RemoveDevice => t("gpui.ui.sign_out_this_device"),
            FormKind::Poll => t("poll.create"),
            FormKind::AdminCommand => t("gpui.ui.administration_command"),
            FormKind::AdminAccount(action) => match action {
                "approve" => t("gpui.ui.admit_to_this_space"),
                "suspend" => t("contextMenu.suspend"),
                "resume" => t("contextMenu.unsuspend"),
                "deactivate" => t("gpui.ui.deactivate_account"),
                "promote" => t("gpui.ui.grant_server_administration"),
                _ => t("gpui.ui.remove_server_administration"),
            },
            FormKind::EditSound => t("gpui.ui.edit_sound"),
            FormKind::EditMeme => t("gpui.ui.edit_meme"),
            FormKind::DeleteBoardEntry => t("gpui.ui.delete_this_media"),
            FormKind::Kick => t("gpui.ui.kick_the_member"),
            FormKind::VoiceKick => t("contextMenu.kickTitle"),
            FormKind::Ban => t("gpui.ui.ban_the_member"),
            FormKind::GenerateVoice => t("gpui.ui.generate_a_local_voice"),
            FormKind::RecoveryKey => t("gpui.ui.new_recovery_key"),
            FormKind::Conservation => t("gpui.ui.message_and_file_retention"),
        };
        let room = if matches!(kind, FormKind::Conservation) && !target.is_empty() {
            target.clone()
        } else if matches!(kind, FormKind::AdminAccount(_)) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else if matches!(kind, FormKind::CreateRoom) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else if matches!(
            kind,
            FormKind::EditSound
                | FormKind::EditMeme
                | FormKind::ImportSound
                | FormKind::ImportMeme
                | FormKind::DeleteBoardEntry
        ) {
            self.board.clone().unwrap_or_default()
        } else {
            self.preferences.active_room.clone().unwrap_or_default()
        };
        let mut fields = vec![];
        let mut add = |key: &'static str,
                       label: &'static str,
                       value: String,
                       required: bool,
                       secret: bool,
                       multiline: bool| {
            let input = if multiline {
                components::FieldInput::Area(cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .default_value(value)
                        .auto_grow(3, 7)
                }))
            } else {
                components::FieldInput::Line(cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(value)
                        .masked(secret)
                }))
            };
            fields.push(Field {
                key,
                label,
                input,
                required,
                secret,
            });
        };
        let mut placeholders: Vec<(&'static str, String)> = Vec::new();
        match kind {
            FormKind::DeleteAccount => {
                add(
                    "password",
                    t("account.deletePassword"),
                    String::new(),
                    true,
                    true,
                    false,
                );
            }
            FormKind::CueUrl => {
                add("url", "URL", String::new(), true, false, false);
                add(
                    "gain",
                    t("soundboard.gain.label"),
                    "0.7".into(),
                    true,
                    false,
                    false,
                );
            }
            FormKind::AdminAccount(_) => add(
                "target",
                t("gpui.ui.account_person_server"),
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::ImportSound | FormKind::ImportMeme => {
                add(
                    "url",
                    t("gpui.ui.or_an_http_https_address"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                // Profil du navigateur, sous « Avancé » quand Instagram
                // demande une connexion.
                add(
                    "browser_profile",
                    t("extVideo.browserProfilePlaceholder"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                add(
                    "name",
                    t("gpui.ui.name_in_the_library"),
                    String::new(),
                    true,
                    false,
                    false,
                );
                add(
                    "category",
                    t("soundboard.category"),
                    {
                        let selected = self.board_category
                            [usize::from(matches!(kind, FormKind::ImportMeme))]
                        .clone();
                        if selected.is_empty() {
                            "Autre".into()
                        } else {
                            selected
                        }
                    },
                    false,
                    false,
                    false,
                );
                add(
                    "start",
                    t("gpui.ui.start_seconds_or_mm_ss"),
                    "0".into(),
                    true,
                    false,
                    false,
                );
                add(
                    "end",
                    t("gpui.ui.end_seconds_or_mm_ss"),
                    if matches!(kind, FormKind::ImportMeme) {
                        "10"
                    } else {
                        "20"
                    }
                    .into(),
                    true,
                    false,
                    false,
                );
                // Plage de téléchargement, distincte de la découpe locale :
                // visible seulement dans la carte lien, obligatoire au-delà de
                // cinq minutes.
                add(
                    "download_start",
                    t("extAudio.start"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                add(
                    "download_end",
                    t("extAudio.end"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                add("emoji", "Emoji", String::new(), false, false, false);
                if matches!(kind, FormKind::ImportSound) {
                    add(
                        "gain",
                        t("soundboard.gain.label"),
                        "1".into(),
                        true,
                        false,
                        false,
                    );
                }
            }
            FormKind::CreateRoom | FormKind::CreateSpace => {
                add(
                    "name",
                    t("channels.editName"),
                    String::new(),
                    true,
                    false,
                    false,
                );
                // Le sujet manquait à la création d'un salon : Tauri l'envoie
                // avec le salon (`topic` de `createRoom`).
                add(
                    "topic",
                    t(if matches!(kind, FormKind::CreateSpace) {
                        "spaces.description"
                    } else {
                        "channels.editTopic"
                    }),
                    String::new(),
                    false,
                    false,
                    true,
                );
            }
            FormKind::JoinRoom => add(
                "target",
                t("gpui.access.addressField"),
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::DirectMessage => add(
                "target",
                t("gpui.ui.matrix_id_person_server"),
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::Password => {
                add(
                    "old",
                    t("settings.currentPassword"),
                    String::new(),
                    true,
                    true,
                    false,
                );
                add(
                    "new",
                    t("settings.newPassword"),
                    String::new(),
                    true,
                    true,
                    false,
                );
                add(
                    "confirm",
                    t("gpui.ui.confirm_the_new_password"),
                    String::new(),
                    true,
                    true,
                    false,
                );
            }
            FormKind::Recover => add(
                "key",
                t("auth.recoveryKey"),
                String::new(),
                true,
                true,
                true,
            ),
            FormKind::InitializeEncryption | FormKind::RemoveDevice | FormKind::LoginQr => add(
                "password",
                t("gpui.ui.account_password"),
                String::new(),
                true,
                true,
                false,
            ),
            FormKind::Poll => {
                add(
                    "question",
                    t("poll.questionPlaceholder"),
                    String::new(),
                    true,
                    false,
                    false,
                );
                placeholders.push(("question", t("poll.questionPlaceholder").to_owned()));
                // Deux réponses au départ, comme `PollCreateModal` ; les lignes
                // suivantes sont créées par `UiAction::PollAnswerAdd`.
                for (rank, key) in poll::POLL_ANSWER_KEYS.iter().take(2).enumerate() {
                    add(*key, t("poll.option"), String::new(), false, false, false);
                    placeholders.push((key, format!("{} {}", t("poll.option"), rank + 1)));
                }
                add(
                    "ends",
                    t("poll.autoEndCustom"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                placeholders.push(("ends", t("gpui.ui.customPollDateFormat").to_owned()));
            }
            FormKind::AdminCommand => add(
                "command",
                t("gpui.ui.command"),
                target.clone(),
                true,
                false,
                true,
            ),
            FormKind::Conservation => add(
                "days",
                t("gpui.ui.keep_messages_for_days"),
                "30".into(),
                true,
                false,
                false,
            ),
            FormKind::EditSound | FormKind::EditMeme => {
                let sound = self.sounds.iter().find(|sound| sound.event_id == target);
                let meme = self.memes.iter().find(|meme| meme.event_id == target);
                add(
                    "name",
                    t("channels.editName"),
                    sound
                        .map(|sound| sound.label.clone())
                        .or_else(|| meme.map(|meme| meme.label.clone()))
                        .unwrap_or_default(),
                    true,
                    false,
                    false,
                );
                add(
                    "category",
                    t("gpui.ui.category_e_g_movies_kaamelott"),
                    sound
                        .map(|sound| sound.category.clone())
                        .or_else(|| meme.map(|meme| meme.category.clone()))
                        .unwrap_or_else(|| "Autre".into()),
                    false,
                    false,
                    false,
                );
                if matches!(kind, FormKind::EditSound) {
                    add(
                        "gain",
                        "Volume",
                        sound.map(|s| s.gain).unwrap_or(1.).to_string(),
                        false,
                        false,
                        false,
                    );
                }
                if matches!(kind, FormKind::EditSound | FormKind::EditMeme) {
                    add(
                        "emoji",
                        "Emoji",
                        sound
                            .and_then(|sound| sound.emoji.clone())
                            .or_else(|| meme.and_then(|meme| meme.emoji.clone()))
                            .unwrap_or_default(),
                        false,
                        false,
                        false,
                    );
                }
            }
            FormKind::Kick | FormKind::VoiceKick | FormKind::Ban => {
                // Une ligne, sans libellé : la raison est facultative et la
                // phrase de confirmation dit déjà à qui elle s'applique
                // (fenêtre Tauri du kick).
                add("reason", "", String::new(), false, false, false);
                placeholders.push((
                    "reason",
                    if matches!(kind, FormKind::VoiceKick) {
                        t("contextMenu.kickReason")
                    } else {
                        t("gpui.moderationReason")
                    }
                    .to_owned(),
                ));
            }
            FormKind::GenerateVoice => {
                let voice = self
                    .sounds
                    .iter()
                    .find(|voice| voice.event_id == target && voice.kind == "voice");
                add(
                    "name",
                    t("gpui.ui.generated_sound_name"),
                    String::new(),
                    true,
                    false,
                    false,
                );
                add(
                    "model",
                    t("gpui.ui.installed_model_chatterbox_higgs_v3_or_qwen3_tts"),
                    voice
                        .and_then(|voice| voice.tts_model.clone())
                        .unwrap_or_else(|| "chatterbox".into()),
                    true,
                    false,
                    false,
                );
                add("text", t("tts.text"), String::new(), true, false, true);
                add(
                    "reference",
                    t("gpui.ui.exact_transcript_of_the_reference_clip_higgs_and_qwen3"),
                    voice
                        .and_then(|voice| voice.ref_text.clone())
                        .unwrap_or_default(),
                    false,
                    false,
                    true,
                );
                add(
                    "language",
                    t("settings.language"),
                    "fr".into(),
                    true,
                    false,
                    false,
                );
            }
            _ => {}
        }
        self.form_subscriptions.clear();
        let import_meme = matches!(kind, FormKind::ImportMeme);
        let import_form = matches!(kind, FormKind::ImportSound | FormKind::ImportMeme);
        for field in &fields {
            if matches!(
                kind,
                FormKind::ImportSound
                    | FormKind::ImportMeme
                    | FormKind::LoginQr
                    | FormKind::RemoveDevice
                    | FormKind::Kick
                    | FormKind::VoiceKick
                    | FormKind::Ban
            ) {
                let is_url = field.key == "url";
                let is_range = matches!(field.key, "start" | "end");
                self.form_subscriptions.push(field.input.subscribe_in(
                    window,
                    cx,
                    move |this, event, window, cx| {
                        if import_form {
                            // Limite de nom Tauri : la saisie s'arrête à 60
                            // (son) / 40 (mème), sans troncature silencieuse à
                            // l'envoi.
                            if matches!(event, InputEvent::Change) {
                                if is_url
                                    && this.import_draft().mode == crate::imports::SourceMode::Url
                                {
                                    // Changer l'URL invalide l'analyse et
                                    // annule la sonde/téléchargement en cours.
                                    this.import_url_changed(window, cx);
                                }
                                if is_range {
                                    this.import_range_edited(window, cx);
                                }
                                let limit = crate::imports::name_limit(import_meme);
                                let name = this.overlay.as_ref().and_then(|overlay| {
                                    overlay
                                        .fields
                                        .iter()
                                        .find(|field| field.key == "name")
                                });
                                if let Some(name) = name {
                                    let value = name.input.value(cx).to_string();
                                    if value.chars().count() > limit {
                                        let truncated: String =
                                            value.chars().take(limit).collect();
                                        name.input.set_value(truncated, window, cx);
                                    }
                                }
                            }
                        }
                        if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                            if import_form {
                                // Entrée dans le champ URL déclenche le même
                                // geste que le bouton Télécharger (sonde et
                                // gardes internes) ; ailleurs elle prépare.
                                if is_url
                                    && this.import_draft().mode == crate::imports::SourceMode::Url
                                {
                                    this.act(UiAction::ImportUrlDownload, window, cx);
                                }
                            } else {
                                this.act(UiAction::Submit, window, cx);
                            }
                        }
                        cx.notify();
                    },
                ));
            } else {
                self.form_subscriptions
                    .push(field.input.subscribe(cx, |_, _, cx| cx.notify()));
            }
        }
        let mut flags = BTreeMap::new();
        if matches!(kind, FormKind::DeleteAccount) {
            flags.insert("erase", false);
        }
        if matches!(kind, FormKind::CreateRoom) {
            flags.insert("voice", false);
            flags.insert("public", false);
            flags.insert("encrypted", true);
            flags.insert("library", false);
        }
        if matches!(kind, FormKind::CreateSpace) {
            flags.insert("public", false);
        }
        if matches!(kind, FormKind::Poll) {
            flags.insert("multiple", false);
            flags.insert("secret", false);
        }
        if matches!(kind, FormKind::Conservation) {
            flags.insert("unlimited", false);
        }
        // Textes d'invite : la référence les porte dans le champ quand il n'y a
        // pas de libellé au-dessus (sondage), et le minimum de deux réponses
        // n'a pas de libellé du tout.
        for (key, text) in placeholders {
            if let Some(field) = fields.iter().find(|field| field.key == key) {
                field
                    .input.set_placeholder(text, window, cx);
            }
        }
        let initial = if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            // Aucun champ n'est peint tant qu'aucune source n'est choisie :
            // focaliser le nom invisible avalerait la frappe. La modale garde
            // donc le focus racine jusqu'à la sélection.
            None
        } else {
            fields.first()
        };
        if let Some(field) = initial {
            field.input.focus(window, cx);
        } else if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            self.focus.focus(window, cx);
        }
        let board_edit = matches!(kind, FormKind::EditSound | FormKind::EditMeme);
        if matches!(kind, FormKind::EditSound | FormKind::ImportSound) {
            let gain = fields
                .iter()
                .find(|f| f.key == "gain")
                .and_then(|f| f.input.value(cx).parse::<f32>().ok())
                .unwrap_or(1.);
            self.edit_gain
                .update(cx, |slider, cx| slider.set_value(gain, window, cx));
        }
        let original: serde_json::Map<String, Value> = fields
            .iter()
            .map(|f| {
                (
                    f.key.to_owned(),
                    json!(f.input.value(cx).to_string()),
                )
            })
            .collect();
        let retention = matches!(kind, FormKind::Conservation);
        let poll_form = matches!(kind, FormKind::Poll);
        self.cancel_chat_video();
        self.overlay = Some(Overlay {
            kind: OverlayKind::Form(kind.clone()),
            title: title.into(),
            room: room.clone(),
            target,
            fields,
            flags,
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            // Le formulaire ne porte que les métadonnées ; la source, les
            // plages et le job vivent dans le brouillon, lié à ce compte et à
            // ce salon.
            let draft = crate::imports::ImportDraft::new(self.user_id().to_owned(), room);
            self.store_import_draft(&draft);
            // Comme la détection Tauri au montage : le mode lien sait s'il
            // doit proposer « Installer yt-dlp » avant toute analyse.
            self.start_import_url_detect();
        }
        if board_edit {
            self.overlay.as_mut().unwrap().data = json!({"original_fields":original});
        }
        if poll_form {
            self.overlay.as_mut().unwrap().data = json!({"poll_deadline": "none"});
        }
        if retention {
            self.overlay_query(Query::Conservation, String::new());
        }
    }

    pub(super) fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        // Une page de réglages ouverte de l'extérieur (roue dentée, menu du
        // micro…) montre sa rubrique ; une rubrique déjà choisie qui affiche
        // cette page reste en place.
        if page.settings_panel() && !self.settings_section.shows(&page) {
            self.settings_section = settings_window::SettingsSection::from_page(&page);
        }
        // La page « Gérer l'Espace » est remplacée par la fenêtre à onglets ;
        // tous ses points d'entrée passent par ici.
        if page == Page::Space {
            let space = self
                .preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default();
            if !space.is_empty() {
                self.open_space_dialog(space, spaces::SpaceTab::General, window, cx);
            }
            return;
        }
        self.close_message_preview_if_open(window);
        self.close_image_gallery(window);
        if page == Page::Admin {
            self.open_admin(window, cx);
            return;
        }
        self.close_admin();
        self.opening_media = None;
        self.stop_player(window);
        self.emoji_picker = None;
        let title = page_title(&page);
        let room = if matches!(page, Page::Space | Page::Admin) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else {
            self.preferences.active_room.clone().unwrap_or_default()
        };
        self.account_subscription = None;
        let fields = if page == Page::Profile {
            let value = self
                .profile_name
                .clone()
                .unwrap_or_else(|| self.user_id().into());
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            self.account_subscription =
                Some(cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()));
            vec![Field {
                key: "name",
                label: t("settings.displayName"),
                input: components::FieldInput::Line(input),
                required: true,
                secret: false,
            }]
        } else if page == Page::About {
            [("yt-dlp", self.preferences.ytdlp_path.clone())]
                .into_iter()
                .map(|(key, value)| Field {
                    key,
                    label: "",
                    input: components::FieldInput::Line(cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(value)
                            .placeholder(t("gpui.advanced.automaticPath"))
                    })),
                    required: false,
                    secret: false,
                })
                .collect()
        } else if page == Page::People {
            vec![Field {
                key: "term",
                label: t("gpui.ui.name_or_matrix_id"),
                input: components::FieldInput::Line(
                    cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.search_people"))),
                ),
                required: false,
                secret: false,
            }]
        } else {
            vec![]
        };
        self.form_subscriptions.clear();
        if page == Page::About {
            for field in &fields {
                let tool = field.key;
                self.form_subscriptions.push(cx.subscribe_in(
                    field.input.line_state(),
                    window,
                    move |this, input, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                            let path = input.read(cx).value().to_string();
                            this.act(
                                UiAction::Native(
                                    "settings-tool-set",
                                    json!({"tool":tool,"path":path}),
                                ),
                                window,
                                cx,
                            );
                        }
                        cx.notify();
                    },
                ));
            }
        }
        self.cancel_chat_video();
        self.overlay = Some(Overlay {
            kind: OverlayKind::Page(page.clone()),
            title: title.into(),
            room,
            target: String::new(),
            fields,
            flags: BTreeMap::new(),
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        if page.account_panel() {
            self.account_notice = None;
        }
        if page == Page::Discover {
            // Liste relue à chaque ouverture ; saisies et demandes en cours
            // sont conservées.
            if self.directory.is_some() {
                self.directory_browse(cx);
            } else {
                self.directory_ensure(window, cx);
            }
        }
        let query = match page {
            Page::Profile => Some(Query::Account),
            Page::Devices => Some(Query::Devices),
            Page::Security => Some(Query::Security),
            Page::Models | Page::About | Page::ChatSettings => Some(Query::Models),
            Page::Space => Some(Query::SpaceHierarchy),
            Page::Admin => Some(Query::Admin),
            Page::Ignored => Some(Query::Ignored),
            _ => None,
        };
        if let Some(query) = query {
            if self.preview_mode && matches!(page, Page::About | Page::Models | Page::ChatSettings)
            {
                if let Some(o) = &mut self.overlay {
                    o.data = std::fs::read(self.backend.directory.join("preview-model-inventory.json")).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_else(||json!({"tools":{"yt-dlp":{"available":true,"version":"2026.01.01","path":"/usr/bin/yt-dlp","source":"system"}},"video_module":{"ok":true,"path":"sion-gpui-libs/libsion_video.so","libraries":{"avcodec":"63.1.102","avformat":"63.1.100","avdevice":"63.0.100"},"video":[{"name":"libsvtav1","codec":"av1","usable":true,"error":null},{"name":"mpeg4","codec":"mpeg4","usable":true,"error":null}],"audio":[{"name":"aac","codec":"aac","usable":true,"error":null},{"name":"libopus","codec":"opus","usable":true,"error":null}],"hardware":{"supported":false}},"diagnostic":{"actif":false,"expire_a":0,"plateforme":"linux","capture_disponible":true,"rapports":1,"taille_rapports":1048576},"tts":[],"asr":[],"summary":{}}));
                }
            } else if self.preview_mode && page == Page::Admin {
                let admins: Vec<_> = self
                    .server_navigation
                    .as_ref()
                    .filter(|n| n.administrateur)
                    .map(|n| vec![n.utilisateur.clone()])
                    .unwrap_or_default();
                if let Some(o) = &mut self.overlay {
                    o.data = json!({"admins":admins,"admin_room":self.server_navigation.as_ref().and_then(|n|n.salon.clone())});
                }
            } else if self.preview_mode && page.account_panel() {
                if let Some(o) = &mut self.overlay {
                    // Fixtures réalistes : l'appareil courant « APERCU » est
                    // celui de`EtatConnexion` en aperçu, les autres permettent
                    // de voir le badge et le bouton de suppression.
                    let now = chrono::Utc::now().timestamp_millis();
                    o.data = match page {
                        Page::Profile => json!({"ignored_count":2,"server_admin":false}),
                        Page::Security => json!({"verified":false,"needs_setup":false}),
                        Page::Devices => json!([
                            {
                                "device_id":"APERCU",
                                "display_name":"Sion de bureau",
                                "last_seen_ts": now - 120_000,
                                "last_seen_ip":"192.0.2.10"
                            },
                            {
                                "device_id":"PHONE",
                                "display_name":"Sion sur Pixel 8",
                                "last_seen_ts": now - 3_600_000,
                                "last_seen_ip":"198.51.100.4"
                            },
                            {
                                "device_id":"PORTABLE",
                                "display_name":"Portable de Camille",
                                "last_seen_ts": now - 86_400_000,
                                "last_seen_ip":"203.0.113.7"
                            }
                        ]),
                        Page::Ignored => json!(["@camille:sion.test", "@alex:sion.test"]),
                        _ => json!([]),
                    };
                }
            } else {
                self.overlay_query(query, String::new());
            }
        }
        #[cfg(feature = "native-voice")]
        if !self.preview_mode && matches!(page, Page::Audio | Page::Camera) {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::Enumerate);
        }
    }

    pub(super) fn overlay_query(&mut self, kind: Query, term: String) {
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
            let term = if term.is_empty() {
                overlay
                    .fields
                    .iter()
                    .find(|field| field.key == "term")
                    .map(|_| term.clone())
                    .unwrap_or(term)
            } else {
                term
            };
            self.backend.dispatch(Action::Query {
                id,
                kind,
                room: overlay.room.clone(),
                term,
            });
        }
    }

    pub(super) fn submit_form(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        let preview_directory = if self.preview_mode {
            Some(self.backend.directory.clone())
        } else {
            None
        };
        // Cloné avant l'emprunt mutable de l'overlay : l'icône du salon en
        // création part dans les champs du formulaire.
        let new_room_avatar = self.admin.form_avatar.clone();
        let Some(overlay) = &mut self.overlay else {
            return;
        };
        let OverlayKind::Form(kind) = &overlay.kind else {
            return;
        };
        if overlay.request.is_some() {
            return;
        }
        let kind = kind.clone();
        if matches!(kind, FormKind::LogoutConfirm) {
            // Tauri : la confirmation ferme la session, sans autre mutation.
            if self.preview_mode {
                self.preview_settings_action("account-logout", "");
                self.overlay = self.previous_overlay.take();
            } else {
                self.cancel_chat_video();
                self.reset_admin();
                self.stop_inline(_window);
                self.stop_player(_window);
                self.backend.dispatch(Action::Logout);
                self.overlay = None;
            }
            return;
        }
        if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            // Clavier = souris : Entrée sur la carte fichier déclenche le même
            // envoi en un clic ; sur la carte lien, le même geste que
            // Télécharger (sonde et gardes internes, jamais une publication).
            let url_mode = crate::imports::ImportDraft::from_value(&overlay.data["draft"]).mode
                == crate::imports::SourceMode::Url;
            let action = if url_mode {
                UiAction::ImportUrlDownload
            } else {
                UiAction::ImportPublish
            };
            self.act(action, _window, cx);
            return;
        }
        let mut fields = serde_json::Map::new();
        if let FormKind::AdminAccount(action) = &kind {
            fields.insert("action".into(), json!(action));
        }
        for field in &overlay.fields {
            let value = field.input.value(cx).to_string();
            if field.required && value.trim().is_empty() {
                overlay.error = Some(t_args(
                    "gpui.requiredField",
                    &[("field", field.label.to_owned())],
                ));
                cx.notify();
                return;
            }
            fields.insert(field.key.into(), Value::String(value));
        }
        for (key, value) in &overlay.flags {
            fields.insert((*key).into(), Value::Bool(*value));
        }
        // Icône choisie dans « Créer un canal » : elle part avec la création
        // et le backend l'applique après coup (`changer_avatar_salon`), comme
        // Tauri où le fichier est téléversé hors du formulaire.
        if matches!(kind, FormKind::CreateRoom) {
            if let Some(avatar) = &new_room_avatar {
                use base64::Engine;
                fields.insert(
                    "avatar".into(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&avatar.bytes)),
                );
                fields.insert("avatar_mime".into(), json!(avatar.mime));
            }
        }
        if matches!(kind, FormKind::Poll) {
            let answers: Vec<String> = poll::POLL_ANSWER_KEYS
                .iter()
                .filter_map(|key| overlay.fields.iter().find(|field| field.key == *key))
                .map(|field| field.input.value(cx).trim().to_owned())
                .filter(|answer| !answer.is_empty())
                .collect();
            if !(2..=12).contains(&answers.len()) {
                overlay.error =
                    Some(t("gpui.ui.the_poll_must_have_between_2_and_12_answers").to_owned());
                cx.notify();
                return;
            }
            let now = chrono::Utc::now().timestamp_millis();
            let ends = match overlay.data["poll_deadline"].as_str().unwrap_or("none") {
                "none" => None,
                "custom" => {
                    let raw = overlay
                        .fields
                        .iter()
                        .find(|field| field.key == "ends")
                        .map(|field| field.input.value(cx).trim().to_owned())
                        .unwrap_or_default();
                    let parsed = chrono::NaiveDateTime::parse_from_str(&raw, "%d/%m/%Y %H:%M")
                        .ok()
                        .and_then(|naive| naive.and_local_timezone(chrono::Local).single())
                        .map(|date| date.timestamp_millis())
                        .filter(|ends| *ends > now);
                    let Some(parsed) = parsed else {
                        overlay.error =
                            Some(t("gpui.ui.use_the_format_day_month_year_hour_minute").to_owned());
                        cx.notify();
                        return;
                    };
                    Some(parsed)
                }
                preset => {
                    let hours = match preset {
                        "1h" => 1,
                        "6h" => 6,
                        "24h" => 24,
                        "3d" => 72,
                        _ => 168,
                    };
                    Some(now + hours * 3_600_000)
                }
            };
            fields.insert("answers".into(), json!(answers));
            fields.insert("ends_ts".into(), json!(ends));
            // Contrôle privé : la soumission est journalisée sans session.
            #[cfg(debug_assertions)]
            if let Some(directory) = &preview_directory {
                let _ = std::fs::write(
                    directory.join("preview-poll-action.json"),
                    json!({"kind": "poll", "event": overlay.target, "payload": Value::Object(fields.clone())}).to_string(),
                );
                return;
            }
        }
        if matches!(kind, FormKind::CueUrl) {
            let id = self.next_request();
            let key = self
                .overlay
                .as_ref()
                .map(|o| o.target.clone())
                .unwrap_or_default();
            if let Some(o) = &mut self.overlay {
                o.request = Some(id);
                o.error = None;
            }
            let gain = fields["gain"]
                .as_str()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.7);
            self.backend.dispatch(Action::CueUrl {
                id,
                key,
                url: fields["url"].as_str().unwrap_or_default().into(),
                gain,
            });
            return;
        }
        if matches!(kind, FormKind::LoginQr) {
            let password = fields["password"].as_str().unwrap_or_default().to_owned();
            // Gardé hors affichage : « Créer un nouveau code » ne le redemande
            // pas (ConnexionTelephoneModal.tsx, `motDePasseRef`).
            self.login_qr_password = Some(password.clone());
            self.login_qr_connected = None;
            if self.preview_mode {
                self.preview_login_qr(_window, cx);
                return;
            }
            let id = self.next_request();
            if let Some(overlay) = &mut self.overlay {
                overlay.request = Some(id);
                overlay.error = None;
            }
            self.backend.dispatch(Action::LoginQr { id, password });
            return;
        }
        if matches!(kind, FormKind::RemoveDevice) && self.preview_mode {
            // Aperçu : l'intention (identifiant visé) est consignée, la ligne
            // disparaît comme après un rechargement, aucun serveur n'est joint.
            let target = self
                .overlay
                .as_ref()
                .map(|overlay| overlay.target.clone())
                .unwrap_or_default();
            self.preview_settings_action("account-device-remove", &target);
            let mut previous = self.previous_overlay.take();
            if let Some(overlay) = &mut previous {
                if let Some(devices) = overlay.data.as_array_mut() {
                    devices.retain(|device| device["device_id"].as_str() != Some(target.as_str()));
                }
                overlay.request = None;
            }
            self.overlay = previous;
            self.account_notice = Some((true, t("settings.sessionDeleted").to_owned()));
            return;
        }
        if matches!(kind, FormKind::Password) && fields.get("new") != fields.get("confirm") {
            overlay.error = Some(t("gpui.ui.the_new_passwords_do_not_match").into());
            return;
        }
        if matches!(kind, FormKind::Conservation) {
            let policy = if fields["unlimited"].as_bool() == Some(true) {
                json!({ "mode": "unlimited" })
            } else {
                let Some(days) = fields["days"]
                    .as_str()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|days| (1..=36500).contains(days))
                else {
                    overlay.error =
                        Some(t("gpui.ui.choose_a_duration_between_1_and_36_500_days").into());
                    return;
                };
                json!({ "mode": "days", "days": days })
            };
            fields.insert(
                "changes".into(),
                json!([{ "roomId": overlay.room, "policy": policy }]),
            );
        }
        let room = overlay.room.clone();
        if matches!(kind, FormKind::CreateRoom)
            && self.admin.open
            && room.is_empty()
            && self.rooms.iter().any(|room| room.is_space)
        {
            // Comme Tauri (`matrixService.createChannel`) : des Espaces
            // existent mais aucun n'est actif, on refuse plutôt que de créer
            // un salon détaché.
            if let Some(overlay) = &mut self.overlay {
                overlay.error = Some(t("gpui.adminCreateNeedsSpace").into());
            }
            cx.notify();
            return;
        }
        let target = fields
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or(&overlay.target)
            .to_owned();
        if matches!(kind, FormKind::GenerateVoice) {
            fields.insert("engine".into(), json!(self.preferences.tts_engine));
            if let Some(voice) = self
                .sounds
                .iter()
                .find(|voice| voice.event_id == target && voice.kind == "voice")
            {
                fields.insert("reference_mxc".into(), json!(voice.mxc_url));
            }
            self.act(
                UiAction::Native("tts-generate", Value::Object(fields)),
                _window,
                cx,
            );
            return;
        }
        let mutation = match kind {
            FormKind::DeleteAccount => Mutation::DeleteAccount,
            FormKind::CreateRoom => {
                if self.admin.open && !room.is_empty() {
                    // Création dans l'Espace actif : le salon y est lié et ses
                    // membres invités (`SpaceCreateRoom`), comme Tauri.
                    Mutation::SpaceCreateRoom
                } else {
                    Mutation::CreateRoom
                }
            }
            FormKind::CreateSpace => Mutation::CreateSpace,
            // Lien, alias ou ID ; salon ou Espace ; entre ou demande l'accès.
            FormKind::JoinRoom => Mutation::JoinAny,
            FormKind::DirectMessage => Mutation::DirectMessage,
            FormKind::Password => Mutation::Password,
            FormKind::Recover => Mutation::Recover,
            FormKind::InitializeEncryption => Mutation::InitializeEncryption,
            FormKind::RemoveDevice => Mutation::RemoveDevice,
            FormKind::Poll => Mutation::Poll,
            FormKind::AdminCommand => Mutation::AdminCommand,
            FormKind::AdminAccount(_) => Mutation::AdminAccount,
            FormKind::EditSound => Mutation::EditSound,
            FormKind::EditMeme => Mutation::EditMeme,
            FormKind::DeleteBoardEntry => Mutation::DeleteBoardEntry,
            FormKind::Kick => Mutation::Kick,
            FormKind::VoiceKick => Mutation::VoiceKick,
            FormKind::Ban => Mutation::Ban,
            FormKind::RecoveryKey => Mutation::RecoveryKey,
            FormKind::Conservation => Mutation::ConservationPreview,
            _ => return,
        };
        if matches!(kind, FormKind::DeleteBoardEntry) {
            // Son raccourci part quand la board relue ne contient plus
            // l'entrée (board_shortcuts.rs, `refresh_board_shortcuts`).
            self.board_delete_pending = Some((self.board.clone(), target.clone()));
        }
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode
            && self.admin.open
            && matches!(
                kind,
                FormKind::CreateRoom | FormKind::AdminAccount(_) | FormKind::AdminCommand
            )
        {
            self.preview_admin_action(
                match kind {
                    FormKind::CreateRoom => "create-room",
                    FormKind::AdminAccount(action) => action,
                    _ => "command",
                },
                &target,
                &room,
                Value::Object(fields),
            );
            let data = if matches!(kind, FormKind::CreateRoom) {
                json!({"room":"!created:sion.test"})
            } else {
                json!({"reply":"OK","partial_failures":[]})
            };
            self.receive(Event::Completed { id, data }, _window, cx);
            return;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: mutation,
            room,
            target,
            fields: Value::Object(fields),
        });
    }

    pub(super) fn render_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // La visionneuse d'images est une lightbox plein espace, peinte en
        // dernier : elle ne passe pas par la carte modale générique. Elle
        // reste affichée pendant le décodage intra-galerie (`image_gallery`
        // survit à la requête), pour que le fil derrière reste inerte.
        if self.image_gallery.is_some()
            || self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(o.kind, OverlayKind::Image { .. }))
        {
            return self.render_image_lightbox(window, cx);
        }
        if self.overlay.as_ref().is_some_and(|o| matches!(o.kind, OverlayKind::ChatVideo)) { return self.render_chat_video(window, cx); }
        if let Some(page) = self.overlay.as_ref().and_then(|o| match &o.kind {
            OverlayKind::Page(page) if page.settings_panel() => Some(page.clone()),
            _ => None,
        }) {
            return self.render_settings_window(page, window, cx);
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::MessagePreview(_)))
        {
            return self.render_message_preview(window, cx);
        }
        if self.admin.open
            && self.overlay.as_ref().is_some_and(|o| {
                matches!(
                    o.kind,
                    OverlayKind::Form(
                        FormKind::CreateRoom | FormKind::AdminAccount(_) | FormKind::AdminCommand
                    )
                )
            })
        {
            return self.render_admin_form(window, cx);
        }
        if self.overlay.as_ref().is_some_and(|o| {
            matches!(
                o.kind,
                OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
            )
        }) {
            return self.render_board_import(window, cx);
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::Form(FormKind::Poll)))
        {
            return self.render_poll_form(window, cx);
        }
        if self.overlay.as_ref().is_some_and(|o| {
            matches!(
                o.kind,
                OverlayKind::Form(FormKind::EditSound | FormKind::EditMeme)
            )
        }) {
            return self.render_board_editor(window, cx);
        }
        let p = self.palette;
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let title = overlay.title.clone();
        // Confirmation sans champ : la fenêtre prend la hauteur de son texte
        // et de ses boutons, sans zone défilante ni hauteur minimale.
        let confirm_only = matches!(
            overlay.kind,
            OverlayKind::Form(FormKind::DeleteBoardEntry | FormKind::LogoutConfirm)
        ) && overlay.fields.is_empty()
            && overlay.flags.is_empty();
        // Kick, expulsion, bannissement : une phrase et une ligne de raison.
        // Étroite et à la hauteur de son contenu, comme la fenêtre Tauri.
        let moderation = matches!(
            overlay.kind,
            OverlayKind::Form(FormKind::Kick | FormKind::VoiceKick | FormKind::Ban)
        );
        // Mot de passe avant le QR : une explication de deux lignes au-dessus
        // du champ, que l'estimation par champ ne compte pas (les boutons
        // sortaient de la fenêtre). À la hauteur de son contenu, erreur de
        // mot de passe comprise.
        // Le QR téléphone aussi : code et étapes côte à côte, sans le vide
        // d'une hauteur fixe.
        let fit_content =
            moderation || matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr));
        let login_qr_shown = matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
            && overlay.data["qr"] == true;
        let compact = matches!(
            overlay.kind,
            OverlayKind::Form(_)
                | OverlayKind::Page(Page::Profile | Page::People | Page::Discover | Page::Space)
        );
        let compact_height = if matches!(overlay.kind, OverlayKind::Form(_)) {
            if matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
                && overlay.data["qr"] == true
            {
                // Étapes + QR 240 + décompte + avertissement : la fenêtre du
                // téléphone est plus haute qu'un formulaire d'une ligne.
                640.
            } else {
                (overlay.fields.len() as f32 * 70. + overlay.flags.len() as f32 * 42. + 170.)
                    .clamp(230., 700.)
            }
        } else {
            600.
        };
        let content = match &overlay.kind {
            OverlayKind::ChatVideo | OverlayKind::MessagePreview(_) => div().into_any_element(),
            OverlayKind::Form(_) => self.render_form(cx),
            OverlayKind::Page(page) => self.render_page(page.clone(), window, cx),
            // Rendue par l'early return ci-dessus : la branche ne peut être
            // atteinte que si la lightbox a cédé la place entre-temps.
            OverlayKind::Image { .. } => div().into_any_element(),
            OverlayKind::Player(player) => {
                let time = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w_full()
                            .h(px(
                                (f32::from(window.viewport_size().height) - 320.).clamp(160., 400.)
                            ))
                            .rounded_lg()
                            .bg(rgb(0x08090d))
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(self.player_image.as_ref().map(|image| {
                                img(image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(self.button(
                                "player-back",
                                "−10 s",
                                UiAction::PlayerSeek(-10000),
                                cx,
                            ))
                            .child(
                                self.button(
                                    "player-pause",
                                    if player.paused() {
                                        t("chat.play")
                                    } else {
                                        "Pause"
                                    },
                                    UiAction::PlayerPause,
                                    cx,
                                )
                                .primary(),
                            )
                            .child(self.button(
                                "player-forward",
                                "+10 s",
                                UiAction::PlayerSeek(10000),
                                cx,
                            ))
                            .child(self.caption(format!(
                                "{} / {}",
                                time(player.position_ms()),
                                time(player.info.duration_ms)
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(self.caption("Volume"))
                            .child(self.button(
                                "player-volume-minus",
                                "−",
                                UiAction::PlayerVolume(-0.1),
                                cx,
                            ))
                            .child(self.caption(format!("{} %", (self.player_gain * 100.).round())))
                            .child(self.button(
                                "player-volume-plus",
                                "+",
                                UiAction::PlayerVolume(0.1),
                                cx,
                            )),
                    )
                    .into_any_element()
            }
        };
        let body = if confirm_only || fit_content {
            div().flex().flex_col().child(content)
        } else {
            div().flex_1().min_h_0().flex().gap_6().child(
                self.with_scrollbar(
                    "overlay-content",
                    ScrollbarAxis::Vertical,
                    div()
                        .id("overlay-content")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pr_2()
                        .child(content),
                ),
            )
        };
        let mut dialog = div()
            .id("dialog")
            .relative()
            .w(px(if moderation {
                420.
            } else if login_qr_shown {
                560.
            } else if confirm_only {
                460.
            } else if compact {
                500.
            } else {
                920.
            }))
            .max_w(relative(0.94))
            .when(!confirm_only && !fit_content, |d| {
                d.h(px(if compact { compact_height } else { 650. }))
            })
            .max_h(relative(0.90))
            .when(compact, |d| d.p(px(20.)))
            .when(!compact, |d| d.p_6())
            .rounded(px(if compact { 16. } else { 22. }))
            .bg(if compact { p.high } else { p.surface })
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_5()
            // Le voile ferme sur `on_mouse_down` : un clic dans le panneau
            // (dont la visionneuse d'images) ne doit pas le refermer.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .h(px(32.))
                    .flex_shrink_0()
                    .min_w_0()
                    .child(
                        self.heading(title)
                            .when(compact, |d| d.text_size(px(16.)))
                            .min_w_0()
                            .flex_1()
                            .text_ellipsis(),
                    )
                    .child(self.icon_button("close-dialog", IconName::X, UiAction::Close, cx)),
            )
            .child(body);
        if self.preview_mode {
            dialog = dialog.child(self.record_bounds("dialog"));
        }
        if let Some(overlay) = &self.overlay {
            if let Some(error) = &overlay.error {
                dialog = dialog.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(rgb(0x642a36))
                        .text_color(rgb(0xffffff))
                        .child(error.clone()),
                );
            }
            if overlay.request.is_some() {
                dialog = dialog.child(self.caption(t("gpui.ui.loading")));
            }
            if let Some(progress) = &overlay.success {
                dialog = dialog.child(self.caption(progress.clone()));
            }
        }
        self.modal_backdrop(
            "dialog-backdrop",
            rgba(0x000000aa),
            Some(|this, window, cx| this.act(UiAction::Close, window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(dialog)
        .into_any_element()
    }

    fn render_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let moderation = matches!(
            overlay.kind,
            OverlayKind::Form(FormKind::Kick | FormKind::VoiceKick | FormKind::Ban)
        );
        // Kick, expulsion, bannissement : espacement serré de la fenêtre Tauri.
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(if moderation { 14. } else { 20. }));
        let preview = overlay.data.get("conservation_preview").is_some()
            || overlay.data.get("import_preview").is_some();
        if let Some(retention) = overlay.data.get("conservation") {
            body = body.child(
                self.caption(t_args(
                    "gpui.retentionCurrent",
                    &[(
                        "duration",
                        retention["scope"]["effectiveDays"]
                            .as_u64()
                            .map(|days| t_args("gpui.days", &[("count", days.to_string())]))
                            .unwrap_or_else(|| t("conservation.unlimited").into()),
                    )],
                )),
            );
            if retention["scope"]["editable"] != true {
                body = body
                    .child(self.caption(t("gpui.ui.you_cannot_change_retention_for_this_channel")));
            }
        }
        if matches!(overlay.kind, OverlayKind::Form(FormKind::LoginQr))
            && overlay.data["qr"] != true
        {
            body = body
                .child(self.caption(t("gpui.loginQr.passwordHint")))
                .child(self.record_bounds("login-qr-hint"));
        }
        if let OverlayKind::Form(kind @ (FormKind::Kick | FormKind::VoiceKick | FormKind::Ban)) =
            &overlay.kind
        {
            let name = overlay.data["name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .unwrap_or(&overlay.target)
                .to_owned();
            let key = match kind {
                FormKind::VoiceKick => "contextMenu.kickConfirm",
                FormKind::Kick => "gpui.kickConfirm",
                _ => "gpui.banConfirm",
            };
            body = body.child(
                div()
                    .text_size(px(13.))
                    .line_height(relative(1.5))
                    .text_color(self.palette.muted)
                    .child(t_args(key, &[("name", name)])),
            );
        }
        for field in &overlay.fields {
            let disabled = preview || field.key == "source";
            let input = match &field.input {
                components::FieldInput::Line(state) => {
                    let input = Input::new(state).disabled(disabled);
                    if field.secret {
                        input.mask_toggle().into_any_element()
                    } else {
                        input.into_any_element()
                    }
                }
                components::FieldInput::Area(state) => {
                    Textarea::new(state).disabled(disabled).into_any_element()
                }
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(!field.label.is_empty(), |d| d.child(self.caption(field.label)))
                    .child(input),
            );
        }
        for (key, value) in &overlay.flags {
            let label = match *key {
                "erase" => t("account.deleteErase"),
                "voice" => t("spaces.voice"),
                "public" => t("gpui.ui.publicly_accessible"),
                "encrypted" => t("gpui.ui.end_to_end_encryption"),
                "library" => t("gpui.ui.space_library"),
                "secret" => t("gpui.ui.hide_votes_until_the_poll_ends"),
                "unlimited" => t("conservation.unlimited"),
                _ => key,
            };
            body = body.child(
                self.button(
                    SharedString::from(format!("flag-{key}")),
                    format!("{} {label}", if *value { "☑" } else { "☐" }),
                    UiAction::Check(key),
                    cx,
                )
                .ghost()
                .selected(*value)
                .disabled(preview),
            );
        }
        if let OverlayKind::Form(kind) = &overlay.kind {
            let description = match kind {
                FormKind::DeleteAccount => Some(t("account.deleteWarning")),
                FormKind::AdminAccount(action) => Some(match *action {
                    "approve" => t(
                        "gpui.ui.the_account_will_be_reactivated_and_admitted_to_the_selected_space_and",
                    ),
                    "deactivate" => t(
                        "gpui.ui.the_account_will_no_longer_be_able_to_sign_in_confirm_only_if_you_want",
                    ),
                    "suspend" => t(
                        "gpui.ui.the_account_will_be_suspended_on_the_server_until_it_is_reactivated",
                    ),
                    "promote" => {
                        t("gpui.ui.the_account_will_receive_server_administration_permissions")
                    }
                    "demote" => t(
                        "gpui.ui.the_account_will_lose_its_permissions_in_the_server_administration_roo",
                    ),
                    _ => t("gpui.ui.the_account_will_be_able_to_access_the_server_again"),
                }),
                FormKind::DeleteBoardEntry => Some(t(
                    "gpui.ui.this_deletion_will_be_published_in_the_channel_and_cannot_be_undone",
                )),
                FormKind::RemoveDevice => Some(t(
                    "gpui.ui.future_connections_from_this_device_will_require_a_new_sign_in",
                )),
                FormKind::LogoutConfirm => Some(t("auth.logoutConfirmMessage")),
                FormKind::RecoveryKey => Some(t(
                    "gpui.ui.the_current_key_will_be_replaced_save_the_new_key_after_creating_it",
                )),
                FormKind::Recover => Some(t(
                    "gpui.ui.the_key_stays_in_the_local_encryption_engine_it_is_not_published_in_ch",
                )),
                _ => None,
            };
            if let Some(description) = description {
                body = body.child(
                    div()
                        .text_size(px(13.))
                        .line_height(relative(1.5))
                        .text_color(self.palette.muted)
                        .child(description),
                );
            }
        }
        if overlay.data["qr"] == true {
            let p = self.palette;
            let connected = self.login_qr_connected.clone();
            if let Some(name) = connected {
                // Le QR a servi : pastille verte, nom du téléphone, et la
                // vérification à accepter ici.
                body = body
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(
                                div()
                                    .size(px(48.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(Hsla { a: 0.18, ..p.green })
                                    .text_color(p.green)
                                    .child(Icon::new(IconName::Check).size(px(22.))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(t_args("qr.phoneConnected", &[("name", name)])),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .line_height(relative(1.5))
                                            .text_color(p.muted)
                                            .child(t("gpui.loginQr.connectedHint")),
                                    ),
                            )
                            .child(self.record_bounds("login-qr-connected")),
                    )
                    .child(div().flex().justify_end().child(self.dialog_button(
                        "cancel-form",
                        t("qr.close"),
                        UiAction::Close,
                        DialogButton::Primary,
                        true,
                        cx,
                    )));
            } else {
                let expires_at = overlay.data["expires_at"].as_i64();
                let issued_at = overlay.data["issued_at"].as_i64();
                let now = chrono::Utc::now().timestamp_millis();
                let expired = expires_at.is_none_or(|expires| now >= expires);
                let remaining = account_devices::qr_remaining_seconds(expires_at, now);
                let progress = account_devices::qr_progress(issued_at, expires_at, now);
                const CODE: f32 = 196.;

                // Le code sur sa carte blanche (l'image porte sa marge
                // claire), une barre de validité et le temps restant.
                let mut code = div()
                    .relative()
                    .size(px(CODE))
                    .flex_shrink_0()
                    .rounded(px(16.))
                    .overflow_hidden()
                    .bg(gpui::white());
                if let Some(image) = &self.login_qr {
                    code = code.child(
                        div().size_full().when(expired, |code| code.opacity(0.2)).child(
                            img(image.clone())
                                .size_full()
                                .rounded(px(16.))
                                .object_fit(ObjectFit::Contain),
                        ),
                    );
                }
                code = code.child(self.record_bounds("login-qr-code"));
                if expired {
                    code = code.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.dialog_button(
                                "renew-login-qr",
                                t("qr.newCode"),
                                UiAction::RegenerateLoginQr,
                                DialogButton::Primary,
                                true,
                                cx,
                            )),
                    );
                }
                let left = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .flex_shrink_0()
                    .child(code)
                    .child(
                        div()
                            .w(px(CODE))
                            .h(px(4.))
                            .rounded(px(2.))
                            .overflow_hidden()
                            .bg(p.highest)
                            .child(div().h_full().w(px(CODE * progress)).bg(p.accent)),
                    )
                    .child(
                        div()
                            .relative()
                            .text_size(px(12.))
                            .text_color(if expired { p.error } else { p.muted })
                            .child(if expired {
                                t("qr.expired").to_owned()
                            } else {
                                t_args(
                                    "qr.validFor",
                                    &[("time", account_devices::qr_time_label(remaining))],
                                )
                            })
                            .child(self.record_bounds("login-qr-countdown")),
                    );

                // Les trois étapes, numérotées sur des pastilles.
                let mut steps = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(self.record_bounds("login-qr-steps"));
                for (index, key) in account_devices::QR_STEPS.iter().enumerate() {
                    steps = steps.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(p.accent_container)
                                    .text_color(p.on_accent_container)
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child((index + 1).to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .pt(px(2.))
                                    .text_size(px(13.))
                                    .line_height(relative(1.5))
                                    .child(t(key)),
                            ),
                    );
                }
                let right = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(16.))
                    .pt(px(6.))
                    .child(steps)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .line_height(relative(1.45))
                            .text_color(p.muted)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .pt(px(1.))
                                    .text_color(p.orange)
                                    .child(Icon::new(IconName::Shield).size(px(15.))),
                            )
                            .child(div().flex_1().min_w_0().child(t("gpui.loginQr.keepPrivate")))
                            .child(self.record_bounds("login-qr-warning")),
                    );
                body = body
                    .child(div().flex().gap(px(28.)).child(left).child(right))
                    .child(div().flex().justify_end().child(self.dialog_button(
                        "cancel-form",
                        t("auth.cancel"),
                        UiAction::Close,
                        DialogButton::Secondary,
                        true,
                        cx,
                    )));
            }
        } else if let Some(preview) = overlay.data.get("conservation_preview") {
            body = body.child(self.heading(t("gpui.ui.preview_before_applying")))
                .child(self.caption(t_args("gpui.retentionPreview", &[("messages", preview["messages"].to_string()), ("files", preview["files"].to_string()), ("protected", preview["protectedFiles"].to_string())])))
                .child(self.caption(t("gpui.ui.expired_items_will_be_deleted_by_the_server_this_operation_is_permanen")))
                .child(self.button("apply-conservation", t("gpui.ui.confirm_and_apply_this_retention"), UiAction::Mutate(Mutation::ConservationSave, String::new(), json!({ "changes": overlay.data["changes"], "revision": preview["revision"] })), cx).primary().disabled(overlay.request.is_some()))
                .child(self.button("edit-conservation", t("gpui.ui.change_my_choices"), UiAction::Form(FormKind::Conservation, overlay.room.clone()), cx));
        } else if let Some(key) = overlay.data["key"].as_str() {
            body = body.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .bg(self.palette.card)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.heading(t("gpui.ui.keep_this_key_in_a_safe_place")))
                    .child(div().font_family("monospace").child(key.to_owned()))
                    .child(self.button(
                        "copy-recovery-key",
                        t("auth.copyKey"),
                        UiAction::Copy(key.into()),
                        cx,
                    )),
            );
        } else if let Some(path) = overlay.data["local_audio"].as_str() {
            body = div().flex().flex_col().gap_4().child(self.heading(t("gpui.ui.generated_voice")))
                .child(self.button("listen-generated", t("settings.cuePreview"), UiAction::LocalPreview(path.into()), cx))
                .child(self.button("publish-generated", t("gpui.ui.add_to_the_soundboard"), UiAction::Native("tts-publish", json!({ "local_audio": path, "label": overlay.data["label"], "model": overlay.data["model"], "board": self.board })), cx).primary());
        } else if let Some(reply) = overlay.data["reply"].as_str() {
            body = body.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .bg(self.palette.card)
                    .child(reply.to_owned()),
            );
            if let Some(failures) = overlay.data["partial_failures"]
                .as_array()
                .filter(|failures| !failures.is_empty())
            {
                body = body.child(self.heading(t("gpui.ui.some_channels_could_not_be_joined")));
                for failure in failures {
                    body =
                        body.child(self.caption(failure.as_str().unwrap_or_default().to_owned()));
                }
            }
            if matches!(overlay.kind, OverlayKind::Form(FormKind::AdminAccount(_))) {
                body = body.child(self.button(
                    "back-to-admin",
                    t("gpui.ui.back_to_accounts"),
                    UiAction::Page(Page::Admin),
                    cx,
                ));
            }
        } else {
            let OverlayKind::Form(form) = &overlay.kind else {
                unreachable!("render_form ne peint que des formulaires")
            };
            let (submit_label, submit_style) = submit_presentation(form);
            body = body.child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.dialog_button(
                        "cancel-form",
                        t("camera.cancel"),
                        UiAction::Close,
                        DialogButton::Secondary,
                        true,
                        cx,
                    ))
                    .child(
                        self.dialog_button(
                            "submit-form",
                            submit_label,
                            UiAction::Submit,
                            submit_style,
                            !(overlay.request.is_some()
                                || overlay.data.get("conservation").is_some_and(|retention| {
                                    retention["scope"]["editable"] != true
                                })),
                            cx,
                        ),
                    ),
            );
        }
        body.into_any_element()
    }

    fn render_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match page {
            Page::Profile
            | Page::ChatSettings
            | Page::Appearance
            | Page::Audio
            | Page::Camera
            | Page::Models
            | Page::Security
            | Page::Devices
            | Page::Ignored
            | Page::Shortcuts
            | Page::About => self.render_settings(page, window, cx),
            #[cfg(debug_assertions)]
            Page::Notifications => self.render_settings(page, window, cx),
            // La page d'espace n'existe plus : `open_page` ouvre la fenêtre.
            Page::Space => div().into_any_element(),
            Page::Discover | Page::People => self.render_directory(page == Page::People, window, cx),
            // L'administration est une fenêtre à part (`render_admin_window`).
            Page::Admin => div().into_any_element(),
        }
    }

    fn render_directory(
        &mut self,
        people: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|overlay| overlay.data.clone())
            .unwrap_or_default();
        let mut body = div().flex().flex_col().gap_3();
        if people {
            if let Some(input) = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.fields.first())
                .map(|field| field.input.line_state().clone())
            {
                let term = input.read(cx).value().to_string();
                body = body.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().flex_1().child(Input::new(&input)))
                        .child(
                            self.button(
                                "search-people",
                                t("gpui.ui.search"),
                                UiAction::Query(Query::Directory, term),
                                cx,
                            )
                            .primary(),
                        ),
                );
            }
            body = body.child(self.button(
                "dm-by-id",
                t("gpui.ui.message_a_matrix_id"),
                UiAction::Form(FormKind::DirectMessage, String::new()),
                cx,
            ));
        } else {
            // Découvrir : champ unique, annuaire (le sien ou un autre
            // serveur) et demandes d'accès, partagés avec l'assistant.
            return body
                .child(self.render_directory_block(window, cx))
                .child(
                    div().flex().gap_3().pt(px(4.)).child(self.button(
                        "directory-create-room",
                        t("admin.actions.createRoom"),
                        UiAction::Form(FormKind::CreateRoom, String::new()),
                        cx,
                    )),
                )
                .into_any_element();
        }
        let entries = if people {
            data["utilisateurs"].as_array()
        } else {
            data.as_array()
        };
        if let Some(entries) = entries {
            if entries.is_empty() {
                body = body.child(self.caption(t("gpui.ui.no_results")));
            }
            for (index, entry) in entries.iter().enumerate() {
                let id = entry[if people { "userId" } else { "room_id" }]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let name = entry[if people { "displayName" } else { "name" }]
                    .as_str()
                    .unwrap_or(&id)
                    .to_owned();
                let topic = entry["topic"].as_str().unwrap_or_default();
                body = body.child(
                    div()
                        .p_4()
                        .rounded(px(14.))
                        .bg(self.palette.card)
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(name)
                                .child(self.caption(if topic.is_empty() {
                                    id.clone()
                                } else {
                                    topic.into()
                                })),
                        )
                        .child(self.button(
                            SharedString::from(format!("directory-action-{index}")),
                            if people {
                                t("gpui.ui.message")
                            } else {
                                t("transcript.joinShort")
                            },
                            UiAction::Mutate(
                                if people {
                                    Mutation::DirectMessage
                                } else {
                                    Mutation::Join
                                },
                                id,
                                Value::Null,
                            ),
                            cx,
                        )),
                );
            }
        }
        body.into_any_element()
    }
}

/// Titre de la surface ouverte par `UiAction::Page`.
pub(super) fn page_title(page: &Page) -> &'static str {
    match page {
        Page::Discover => t("gpui.ui.discover_channels"),
        Page::People => t("gpui.ui.find_a_person"),
        Page::Space => t("gpui.ui.manage_the_space"),
        Page::Admin => t("gpui.ui.administration"),
        _ => t("camera.effects.adjustments"),
    }
}
