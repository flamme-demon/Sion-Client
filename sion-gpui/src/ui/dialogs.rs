use super::*;

impl SionApp {
    pub(super) fn open_form(
        &mut self,
        kind: FormKind,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.emoji_picker = None;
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
            FormKind::LoginQr => t("gpui.ui.connect_a_phone_with_a_qr_code"),
            FormKind::ImportSound => t("gpui.ui.import_and_trim_a_sound"),
            FormKind::ImportMeme => t("gpui.ui.import_and_trim_a_video"),
            FormKind::CreateRoom => t("gpui.ui.new_channel"),
            FormKind::CreateSpace => t("gpui.ui.new_space"),
            FormKind::JoinRoom => t("gpui.ui.join_a_channel"),
            FormKind::DirectMessage => t("gpui.ui.new_conversation"),
            FormKind::Invite => t("gpui.ui.invite_a_member"),
            FormKind::Rename => t("gpui.ui.rename_the_channel"),
            FormKind::Topic => t("gpui.ui.channel_topic"),
            FormKind::ProfileName => t("soundboard.label"),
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
            FormKind::DeleteMessage => t("chat.deleteMessage"),
            FormKind::LeaveRoom => t("channels.leave"),
            FormKind::DeleteBoardEntry => t("gpui.ui.delete_this_media"),
            FormKind::Kick => t("gpui.ui.kick_the_member"),
            FormKind::VoiceKick => t("contextMenu.kickTitle"),
            FormKind::Ban => t("gpui.ui.ban_the_member"),
            FormKind::Power => t("gpui.ui.member_permissions"),
            FormKind::GenerateVoice => t("gpui.ui.generate_a_local_voice"),
            FormKind::Unban => t("gpui.ui.unban_a_person"),
            FormKind::RecoveryKey => t("gpui.ui.new_recovery_key"),
            FormKind::SpaceRename => t("gpui.ui.rename_the_space"),
            FormKind::SpaceTopic => t("gpui.ui.space_description"),
            FormKind::SpaceInvite => t("gpui.ui.invite_to_the_space"),
            FormKind::SpaceLeave => t("gpui.ui.leave_the_space"),
            FormKind::SpaceAttach => t("gpui.ui.add_an_existing_channel"),
            FormKind::SpaceDetach => t("gpui.ui.remove_a_channel_from_the_space"),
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
        } else if matches!(
            kind,
            FormKind::CreateRoom
                | FormKind::SpaceRename
                | FormKind::SpaceTopic
                | FormKind::SpaceInvite
                | FormKind::SpaceLeave
                | FormKind::SpaceAttach
                | FormKind::SpaceDetach
        ) {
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
            let input = cx.new(|cx| {
                let input = InputState::new(window, cx)
                    .default_value(value)
                    .masked(secret);
                if multiline {
                    input.multi_line(true).auto_grow(3, 7)
                } else {
                    input
                }
            });
            fields.push(Field {
                key,
                label,
                input,
                required,
                secret,
            });
        };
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
                    "source",
                    t("gpui.ui.selected_file"),
                    String::new(),
                    false,
                    false,
                    false,
                );
                add(
                    "url",
                    t("gpui.ui.or_an_http_https_address"),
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
                if matches!(kind, FormKind::CreateSpace) {
                    add(
                        "topic",
                        t("spaces.description"),
                        String::new(),
                        false,
                        false,
                        true,
                    );
                }
            }
            FormKind::JoinRoom => add(
                "target",
                t("gpui.ui.matrix_id_or_alias_channel_server_or_channel_server"),
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::DirectMessage
            | FormKind::Invite
            | FormKind::Unban
            | FormKind::SpaceInvite => add(
                "target",
                t("gpui.ui.matrix_id_person_server"),
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::Rename => add(
                "name",
                t("spaces.roomName"),
                self.active_room()
                    .map(|room| room.name.clone())
                    .unwrap_or_default(),
                true,
                false,
                false,
            ),
            FormKind::Topic => add(
                "topic",
                t("channels.editTopic"),
                self.active_room()
                    .and_then(|room| room.topic.clone())
                    .unwrap_or_default(),
                false,
                false,
                true,
            ),
            FormKind::ProfileName => add(
                "name",
                t("soundboard.label"),
                self.user_id()
                    .trim_start_matches('@')
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .into(),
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
                    t("gpui.ui.question"),
                    String::new(),
                    true,
                    false,
                    false,
                );
                add(
                    "answers",
                    t("gpui.ui.answers_one_per_line"),
                    String::new(),
                    true,
                    false,
                    true,
                );
            }
            FormKind::AdminCommand => add(
                "command",
                t("gpui.ui.command"),
                target.clone(),
                true,
                false,
                true,
            ),
            FormKind::SpaceRename => add(
                "name",
                t("gpui.ui.space_name"),
                self.rooms
                    .iter()
                    .find(|space| space.id == room)
                    .map(|space| space.name.clone())
                    .unwrap_or_default(),
                true,
                false,
                false,
            ),
            FormKind::SpaceTopic => add(
                "topic",
                t("spaces.description"),
                self.rooms
                    .iter()
                    .find(|space| space.id == room)
                    .and_then(|space| space.topic.clone())
                    .unwrap_or_default(),
                false,
                false,
                true,
            ),
            FormKind::SpaceAttach | FormKind::SpaceDetach => add(
                "target",
                t("gpui.ui.channel_id_channel_server"),
                target.clone(),
                true,
                false,
                false,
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
            FormKind::Kick | FormKind::VoiceKick | FormKind::Ban => add(
                "reason",
                t("gpui.ui.reason"),
                String::new(),
                false,
                false,
                true,
            ),
            FormKind::Power => add(
                "level",
                t("gpui.ui.permission_level_0_member_50_moderator_100_administrator"),
                "0".into(),
                true,
                false,
                false,
            ),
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
        for field in &fields {
            if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
                self.form_subscriptions.push(cx.subscribe_in(
                    &field.input,
                    window,
                    |this, _, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { secondary: false }) {
                            this.act(UiAction::Submit, window, cx);
                        }
                        cx.notify();
                    },
                ));
            } else {
                self.form_subscriptions
                    .push(cx.subscribe(&field.input, |_, _, _: &InputEvent, cx| cx.notify()));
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
            flags.insert("secret", false);
        }
        if matches!(kind, FormKind::Conservation) {
            flags.insert("unlimited", false);
        }
        let initial = if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            fields.iter().find(|f| f.key == "name")
        } else {
            fields.first()
        };
        if let Some(field) = initial {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        }
        let board_edit = matches!(kind, FormKind::EditSound | FormKind::EditMeme);
        if matches!(kind, FormKind::EditSound | FormKind::ImportSound) {
            let gain = fields
                .iter()
                .find(|f| f.key == "gain")
                .and_then(|f| f.input.read(cx).value().parse::<f32>().ok())
                .unwrap_or(1.);
            self.edit_gain
                .update(cx, |slider, cx| slider.set_value(gain, window, cx));
        }
        let original: serde_json::Map<String, Value> = fields
            .iter()
            .map(|f| {
                (
                    f.key.to_owned(),
                    json!(f.input.read(cx).value().to_string()),
                )
            })
            .collect();
        let retention = matches!(kind, FormKind::Conservation);
        self.overlay = Some(Overlay {
            kind: OverlayKind::Form(kind),
            title: title.into(),
            room,
            target,
            fields,
            flags,
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        if board_edit {
            self.overlay.as_mut().unwrap().data = json!({"original_fields":original});
        }
        if retention {
            self.overlay_query(Query::Conservation, String::new());
        }
    }

    pub(super) fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.opening_media = None;
        self.stop_player(window);
        self.emoji_picker = None;
        let title = match page {
            Page::Discover => t("gpui.ui.discover_channels"),
            Page::People => t("gpui.ui.find_a_person"),
            Page::Room => t("gpui.ui.manage_the_channel"),
            Page::Space => t("gpui.ui.manage_the_space"),
            Page::Admin => t("gpui.ui.administration"),
            Page::Summary => t("gpui.ui.local_summary"),
            _ => t("camera.effects.adjustments"),
        };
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
                input,
                required: true,
                secret: false,
            }]
        } else if page == Page::About {
            [
                ("ffmpeg", self.preferences.ffmpeg_path.clone()),
                ("yt-dlp", self.preferences.ytdlp_path.clone()),
            ]
            .into_iter()
            .map(|(key, value)| Field {
                key,
                label: "",
                input: cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(value)
                        .placeholder(t("gpui.advanced.automaticPath"))
                }),
                required: false,
                secret: false,
            })
            .collect()
        } else if page == Page::People {
            vec![Field {
                key: "term",
                label: t("gpui.ui.name_or_matrix_id"),
                input: cx
                    .new(|cx| InputState::new(window, cx).placeholder(t("gpui.ui.search_people"))),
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
                    &field.input,
                    window,
                    move |this, input, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { secondary: false }) {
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
        let query = match page {
            Page::Profile => Some(Query::Account),
            Page::Devices => Some(Query::Devices),
            Page::Security => Some(Query::Security),
            Page::Discover => Some(Query::Discover),
            Page::Models | Page::About | Page::ChatSettings => Some(Query::Models),
            Page::Room => Some(Query::Members),
            Page::Space => Some(Query::SpaceHierarchy),
            Page::Admin => Some(Query::Admin),
            Page::Ignored => Some(Query::Ignored),
            _ => None,
        };
        if let Some(query) = query {
            if self.preview_mode && matches!(page, Page::About | Page::Models | Page::ChatSettings)
            {
                if let Some(o) = &mut self.overlay {
                    o.data = std::fs::read(self.backend.directory.join("preview-model-inventory.json")).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_else(||json!({"tools":{"ffmpeg":{"available":true,"version":"ffmpeg version fixture","path":"ffmpeg"},"yt-dlp":{"available":true,"version":"2026.01.01","path":"yt-dlp"}},"diagnostic":{"actif":false,"expire_a":0,"plateforme":"linux","capture_disponible":true,"rapports":1,"taille_rapports":1048576},"tts":[],"asr":[],"summary":{}}));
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
                    o.data = match page {
                        Page::Profile => json!({"ignored_count":2,"server_admin":false}),
                        Page::Security => json!({"verified":true}),
                        Page::Devices => json!([]),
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
        if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            let action = if overlay.data["import_preview"]["file"].is_string() {
                UiAction::ImportPublish
            } else {
                UiAction::ImportStage("prepare")
            };
            self.act(action, _window, cx);
            return;
        }
        let mut fields = serde_json::Map::new();
        if let FormKind::AdminAccount(action) = &kind {
            fields.insert("action".into(), json!(action));
        }
        for field in &overlay.fields {
            let value = field.input.read(cx).value().to_string();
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
            let id = self.next_request();
            if let Some(overlay) = &mut self.overlay {
                overlay.request = Some(id);
                overlay.error = None;
            }
            self.backend.dispatch(Action::LoginQr { id, password });
            return;
        }
        if matches!(kind, FormKind::Password) && fields.get("new") != fields.get("confirm") {
            overlay.error = Some(t("gpui.ui.the_new_passwords_do_not_match").into());
            return;
        }
        if matches!(kind, FormKind::Power) {
            let Some(level) = fields
                .get("level")
                .and_then(Value::as_str)
                .and_then(|text| text.parse::<i64>().ok())
                .filter(|level| *level >= 0)
            else {
                overlay.error = Some(t("gpui.ui.the_level_must_be_a_non_negative_integer").into());
                return;
            };
            fields.insert("level".into(), json!(level));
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
        if matches!(kind, FormKind::DeleteMessage) {
            self.backend.dispatch(Action::Delete {
                room,
                event: target,
            });
            self.overlay = None;
            return;
        }
        let mutation = match kind {
            FormKind::DeleteAccount => Mutation::DeleteAccount,
            FormKind::CreateRoom => Mutation::CreateRoom,
            FormKind::CreateSpace => Mutation::CreateSpace,
            FormKind::JoinRoom => Mutation::Join,
            FormKind::DirectMessage => Mutation::DirectMessage,
            FormKind::Invite => Mutation::Invite,
            FormKind::Rename => Mutation::RenameRoom,
            FormKind::Topic => Mutation::RoomTopic,
            FormKind::ProfileName => Mutation::ProfileName,
            FormKind::Password => Mutation::Password,
            FormKind::Recover => Mutation::Recover,
            FormKind::InitializeEncryption => Mutation::InitializeEncryption,
            FormKind::RemoveDevice => Mutation::RemoveDevice,
            FormKind::Poll => Mutation::Poll,
            FormKind::AdminCommand => Mutation::AdminCommand,
            FormKind::AdminAccount(_) => Mutation::AdminAccount,
            FormKind::EditSound => Mutation::EditSound,
            FormKind::EditMeme => Mutation::EditMeme,
            FormKind::LeaveRoom => Mutation::Leave,
            FormKind::DeleteBoardEntry => Mutation::DeleteBoardEntry,
            FormKind::Kick => Mutation::Kick,
            FormKind::VoiceKick => Mutation::VoiceKick,
            FormKind::Ban => Mutation::Ban,
            FormKind::Power => Mutation::Power,
            FormKind::Unban => Mutation::Unban,
            FormKind::RecoveryKey => Mutation::RecoveryKey,
            FormKind::SpaceRename => Mutation::RenameRoom,
            FormKind::SpaceTopic => Mutation::RoomTopic,
            FormKind::SpaceInvite => Mutation::Invite,
            FormKind::SpaceLeave => Mutation::Leave,
            FormKind::SpaceAttach => Mutation::SpaceAttach,
            FormKind::SpaceDetach => Mutation::SpaceDetach,
            FormKind::Conservation => Mutation::ConservationPreview,
            _ => return,
        };
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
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
        if self.overlay.as_ref().is_some_and(|o| {
            matches!(
                o.kind,
                OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
            )
        }) {
            return self.render_board_import(window, cx);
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
        let compact = matches!(
            overlay.kind,
            OverlayKind::Form(_)
                | OverlayKind::Page(
                    Page::Profile
                        | Page::Layout
                        | Page::Room
                        | Page::People
                        | Page::Discover
                        | Page::Space
                )
        );
        let compact_height = if matches!(overlay.kind, OverlayKind::Form(_)) {
            (overlay.fields.len() as f32 * 70. + overlay.flags.len() as f32 * 42. + 170.)
                .clamp(230., 700.)
        } else {
            600.
        };
        let content = match &overlay.kind {
            OverlayKind::Form(_) => self.render_form(cx),
            OverlayKind::Page(page) => self.render_page(page.clone(), window, cx),
            OverlayKind::Image { image, name } => self.render_image_viewer(
                image.clone(),
                name,
                &overlay.target,
                overlay.data["zoomed"].as_bool().unwrap_or(false),
                window,
                cx,
            ),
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
        let mut body = div().flex_1().min_h_0().flex().gap_6();
        body = body.child(
            div()
                .id("overlay-content")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .pr_2()
                .child(content),
        );
        let mut dialog = div()
            .id("dialog")
            .relative()
            .w(px(if compact { 500. } else { 920. }))
            .max_w(relative(0.94))
            .h(px(if compact { compact_height } else { 650. }))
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
                    .child(self.heading(title).min_w_0().flex_1().text_ellipsis())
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
        div()
            .id("dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x000000aa))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.act(UiAction::Close, window, cx)))
            .child(dialog)
            .into_any_element()
    }

    fn render_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let mut body = div().flex().flex_col().gap_5();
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
        for field in &overlay.fields {
            let input = Input::new(&field.input).disabled(preview || field.key == "source");
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(field.label))
                    .child(if field.secret {
                        input.mask_toggle()
                    } else {
                        input
                    }),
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
                FormKind::DeleteMessage | FormKind::DeleteBoardEntry => Some(t(
                    "gpui.ui.this_deletion_will_be_published_in_the_channel_and_cannot_be_undone",
                )),
                FormKind::LeaveRoom => Some(t(
                    "gpui.ui.you_will_leave_this_channel_a_private_channel_may_require_a_new_invita",
                )),
                FormKind::RemoveDevice => Some(t(
                    "gpui.ui.future_connections_from_this_device_will_require_a_new_sign_in",
                )),
                FormKind::RecoveryKey => Some(t(
                    "gpui.ui.the_current_key_will_be_replaced_save_the_new_key_after_creating_it",
                )),
                FormKind::Recover => Some(t(
                    "gpui.ui.the_key_stays_in_the_local_encryption_engine_it_is_not_published_in_ch",
                )),
                _ => None,
            };
            if let Some(description) = description {
                body = body.child(self.caption(description));
            }
        }
        if overlay.data["qr"] == true {
            let valid = overlay.data["expires_at"]
                .as_i64()
                .is_some_and(|expires| chrono::Utc::now().timestamp_millis() < expires);
            if valid {
                if let Some(image) = &self.login_qr {
                    body = body.child(
                        img(image.clone())
                            .w(px(300.))
                            .h(px(300.))
                            .object_fit(ObjectFit::Contain),
                    );
                }
                body = body.child(self.caption(t("gpui.ui.scan_this_code_with_sion_on_your_phone_this_sign_in_code_is_personal_a")));
            } else {
                body = body
                    .child(self.caption(t("gpui.ui.the_code_has_expired")))
                    .child(self.button(
                        "renew-login-qr",
                        t("gpui.ui.create_a_new_code"),
                        UiAction::Form(FormKind::LoginQr, String::new()),
                        cx,
                    ));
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
            body = body.child(
                div()
                    .flex()
                    .justify_end()
                    .gap_3()
                    .child(self.button("cancel-form", t("camera.cancel"), UiAction::Close, cx))
                    .child(
                        self.button(
                            "submit-form",
                            if matches!(overlay.kind, OverlayKind::Form(FormKind::Conservation)) {
                                t("gpui.ui.see_preview")
                            } else {
                                if matches!(
                                    overlay.kind,
                                    OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                                ) {
                                    t("gpui.ui.prepare_the_clip")
                                } else {
                                    t("admin.actions.confirmYes")
                                }
                            },
                            UiAction::Submit,
                            cx,
                        )
                        .primary()
                        .disabled(
                            overlay.request.is_some()
                                || overlay.data.get("conservation").is_some_and(|retention| {
                                    retention["scope"]["editable"] != true
                                }),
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
            | Page::Layout
            | Page::ChatSettings
            | Page::Appearance
            | Page::Audio
            | Page::Camera
            | Page::Models
            | Page::Security
            | Page::Devices
            | Page::Ignored
            | Page::Shortcuts
            | Page::Notifications
            | Page::About => self.render_settings(page, window, cx),
            Page::Room | Page::Space => self.render_room_management(page == Page::Space, cx),
            Page::Discover | Page::People => self.render_directory(page == Page::People, cx),
            Page::Admin => self.render_admin(cx),
            Page::Summary => {
                let summary = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data["summary_text"].as_str())
                    .unwrap_or(t("gpui.ui.generating_summary"))
                    .to_owned();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        TextView::markdown("local-summary", summary.clone(), window, cx)
                            .selectable(true),
                    )
                    .child(self.button(
                        "copy-summary",
                        t("gpui.ui.copy_summary"),
                        UiAction::Copy(summary),
                        cx,
                    ))
                    .into_any_element()
            }
        }
    }

    fn render_directory(&mut self, people: bool, cx: &mut Context<Self>) -> AnyElement {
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
                .map(|field| field.input.clone())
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
            body = body.child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        self.button(
                            "join-by-id",
                            t("gpui.ui.join_by_id"),
                            UiAction::Form(FormKind::JoinRoom, String::new()),
                            cx,
                        )
                        .primary(),
                    )
                    .child(self.button(
                        "directory-create-room",
                        t("admin.actions.createRoom"),
                        UiAction::Form(FormKind::CreateRoom, String::new()),
                        cx,
                    )),
            );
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

    pub(super) fn render_room_management(
        &mut self,
        space: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_4();
        if space {
            let current = self
                .preferences
                .active_space
                .as_ref()
                .and_then(|id| self.rooms.iter().find(|room| &room.id == id));
            if let Some(current) = current {
                body = body
                    .child(self.heading(current.name.clone()))
                    .child(self.caption(current.id.clone()));
                let data = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.data.clone())
                    .unwrap_or_default();
                if let Some(rooms) = data["rooms"].as_array() {
                    for (index, room) in rooms.iter().enumerate() {
                        let id = room["room_id"].as_str().unwrap_or_default().to_owned();
                        body = body.child(
                            div()
                                .p_3()
                                .rounded_lg()
                                .bg(self.palette.card)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(room["name"].as_str().unwrap_or(&id).to_owned())
                                .child(self.button(
                                    SharedString::from(format!("space-room-{index}")),
                                    t("transcript.joinShort"),
                                    UiAction::Mutate(Mutation::Join, id, Value::Null),
                                    cx,
                                )),
                        );
                    }
                }
            }
            body = body
                .child(
                    self.button(
                        "space-add-room",
                        t("gpui.ui.create_a_channel_in_this_space"),
                        UiAction::Form(FormKind::CreateRoom, String::new()),
                        cx,
                    )
                    .primary(),
                )
                .child(self.button(
                    "space-attach-room",
                    t("gpui.ui.add_an_existing_channel"),
                    UiAction::Form(FormKind::SpaceAttach, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-detach-room",
                    t("gpui.ui.remove_a_channel_from_this_space"),
                    UiAction::Form(FormKind::SpaceDetach, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-rename",
                    t("gpui.ui.rename_the_space"),
                    UiAction::Form(FormKind::SpaceRename, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-topic",
                    t("gpui.ui.edit_the_description"),
                    UiAction::Form(FormKind::SpaceTopic, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-invite",
                    t("gpui.ui.invite_a_person"),
                    UiAction::Form(FormKind::SpaceInvite, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-link",
                    t("gpui.ui.copy_the_invitation_link"),
                    UiAction::Copy(format!(
                        "https://matrix.to/#/{}",
                        self.preferences.active_space.as_deref().unwrap_or_default()
                    )),
                    cx,
                ))
                .child(self.button(
                    "space-leave",
                    t("gpui.ui.leave_the_space"),
                    UiAction::Form(FormKind::SpaceLeave, String::new()),
                    cx,
                ));
            if let Some(space) = &self.preferences.active_space {
                body = body.child(self.button(
                    "space-conservation",
                    t("gpui.ui.message_and_file_retention"),
                    UiAction::Form(FormKind::Conservation, space.clone()),
                    cx,
                ));
            }
        } else if let Some(room) = self.active_room() {
            body = body
                .child(self.heading(room.name.clone()))
                .child(self.caption(room.id.clone()));
            if self.can_manage() {
                body = body
                    .child(self.button(
                        "rename-room",
                        t("gpui.ui.rename"),
                        UiAction::Form(FormKind::Rename, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "room-topic",
                        t("gpui.ui.edit_the_topic"),
                        UiAction::Form(FormKind::Topic, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "room-public",
                        t("gpui.ui.make_public"),
                        UiAction::Mutate(
                            Mutation::RoomAccess,
                            String::new(),
                            json!({ "public": true }),
                        ),
                        cx,
                    ))
                    .child(self.button(
                        "room-private",
                        t("gpui.ui.invite_only_access"),
                        UiAction::Mutate(
                            Mutation::RoomAccess,
                            String::new(),
                            json!({ "public": false }),
                        ),
                        cx,
                    ));
                body = body.child(self.button(
                    "room-unban",
                    t("gpui.ui.unban_a_person"),
                    UiAction::Form(FormKind::Unban, String::new()),
                    cx,
                ));
            }
            body = body
                .child(self.button(
                    "invite-member",
                    t("gpui.ui.invite_a_person"),
                    UiAction::Form(FormKind::Invite, String::new()),
                    cx,
                ))
                .child(self.button(
                    "leave-room",
                    t("gpui.ui.leave_this_channel"),
                    UiAction::Form(FormKind::LeaveRoom, String::new()),
                    cx,
                ));
            body = body.child(self.button(
                "room-client-versions",
                t("gpui.ui.show_client_versions"),
                UiAction::Query(Query::Versions, String::new()),
                cx,
            ));
            body = body.child(self.button(
                "room-conservation",
                t("gpui.ui.message_and_file_retention"),
                UiAction::Form(FormKind::Conservation, room.id.clone()),
                cx,
            ));
            if let Some(versions) = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.data.as_array())
            {
                for version in versions {
                    body = body.child(self.caption(format!(
                        "{} · {} · {}",
                        version["userId"].as_str().unwrap_or_default(),
                        version["version"].as_str().unwrap_or_default(),
                        version["os"].as_str().unwrap_or_default()
                    )));
                }
            }
        }
        body.into_any_element()
    }

    fn render_admin(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|overlay| overlay.data.clone())
            .unwrap_or_default();
        let admins = data["admins"].as_array();
        let authorized = admins.is_some_and(|admins| {
            admins
                .iter()
                .any(|admin| admin.as_str() == Some(self.user_id()))
        });
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.record_bounds("admin-panel"))
            .child(self.heading(t("gpui.ui.server_administration")));
        if authorized {
            body = body.child(
                self.button(
                    "admin-command",
                    t("gpui.ui.run_an_administration_command"),
                    UiAction::Form(FormKind::AdminCommand, String::new()),
                    cx,
                )
                .primary(),
            );
            if let Some(room) = data["admin_room"].as_str() {
                body = body.child(
                    div()
                        .relative()
                        .child(self.button(
                            "open-admin-room",
                            t("gpui.ui.open_the_administration_room"),
                            UiAction::Room(room.into()),
                            cx,
                        ))
                        .child(self.record_bounds("open-admin-room")),
                );
            }
            body = body
                .child(self.button(
                    "admin-accounts",
                    t("gpui.ui.accounts_and_admissions"),
                    UiAction::Query(Query::AdminAccounts, String::new()),
                    cx,
                ))
                .child(self.button(
                    "admin-stats",
                    t("gpui.ui.server_statistics"),
                    UiAction::Query(Query::AdminStats, String::new()),
                    cx,
                ))
                .child(self.button(
                    "admin-tokens",
                    t("gpui.ui.list_registration_tokens"),
                    UiAction::Mutate(
                        Mutation::AdminCommand,
                        String::new(),
                        json!({ "command": "!admin token list" }),
                    ),
                    cx,
                ))
                .child(self.button(
                    "admin-users",
                    t("gpui.ui.list_accounts"),
                    UiAction::Mutate(
                        Mutation::AdminCommand,
                        String::new(),
                        json!({ "command": "!admin users list-users" }),
                    ),
                    cx,
                ));
            if let Some(reply) = data["reply"].as_str() {
                body = body.child(
                    div()
                        .p_4()
                        .rounded_lg()
                        .bg(self.palette.card)
                        .child(reply.to_owned()),
                );
            }
            if let Some(error) = data["admission_error"].as_str() {
                body = body.child(self.caption(error.to_owned()));
            }
            if let Some(accounts) = data["accounts"].as_array() {
                let scope = self
                    .preferences
                    .active_space
                    .as_ref()
                    .and_then(|id| self.rooms.iter().find(|room| &room.id == id))
                    .map(|room| room.name.as_str())
                    .unwrap_or(t("gpui.noSpaceSelected"));
                body = body.child(self.heading(t_args(
                    "gpui.accountsInScope",
                    &[("scope", scope.to_owned())],
                )));
                for account in accounts {
                    let user = account["id"].as_str().unwrap_or_default();
                    let own = user == self.user_id();
                    let inactive = account["inactive"] == true;
                    let status = if inactive {
                        t("gpui.ui.deactivated")
                    } else if account["suspended"] == true {
                        t("admin.pending.badgeSuspended")
                    } else if account["isolated"] == true {
                        t("gpui.ui.awaiting_admission_to_this_space")
                    } else if account["admin"] == true {
                        t("gpui.ui.server_administrator")
                    } else {
                        t("gpui.ui.active_account")
                    };
                    let mut controls = div().flex().flex_wrap().gap_2();
                    if !own && !inactive {
                        let actions = [
                            ("approve", t("gpui.ui.admit")),
                            (
                                if account["suspended"] == true {
                                    "resume"
                                } else {
                                    "suspend"
                                },
                                if account["suspended"] == true {
                                    t("gpui.ui.reactivate")
                                } else {
                                    t("gpui.ui.suspend")
                                },
                            ),
                            (
                                if account["admin"] == true {
                                    "demote"
                                } else {
                                    "promote"
                                },
                                if account["admin"] == true {
                                    t("gpui.ui.remove_permissions")
                                } else {
                                    t("spaces.admin")
                                },
                            ),
                            ("deactivate", t("gpui.ui.deactivate")),
                        ];
                        for (action, label) in actions {
                            controls = controls.child(
                                self.button(
                                    SharedString::from(format!("account-{user}-{action}")),
                                    label,
                                    UiAction::Form(FormKind::AdminAccount(action), user.into()),
                                    cx,
                                )
                                .ghost(),
                            );
                        }
                    }
                    body = body.child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .bg(self.palette.card)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(user.to_owned())
                            .child(self.caption(status))
                            .child(controls),
                    );
                }
                body = body.child(self.button(
                    "account-manual",
                    t("gpui.ui.other_account"),
                    UiAction::Form(FormKind::AdminAccount("approve"), String::new()),
                    cx,
                ));
            }
            if data["version"].is_object() {
                body = body.child(
                    self.caption(t_args(
                        "gpui.localAccounts",
                        &[
                            (
                                "name",
                                data["version"]["name"].as_str().unwrap_or_default().into(),
                            ),
                            (
                                "version",
                                data["version"]["version"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .into(),
                            ),
                            ("count", data["users"]["count"].to_string()),
                        ],
                    )),
                );
            }
        } else {
            body = body.child(self.caption(t(
                "gpui.ui.access_to_administration_depends_on_your_accounts_permissions_on_the_s",
            )));
        }
        body.into_any_element()
    }
}
