//! Fixture graphique de la bande caméra (L3), sans webcam ni appel réel.
//!
//! Le scénario `parity-camera-strip[-en]` installe deux caméras et un partage
//! puis le harnais pilote mute / démutage / retrait et la piste locale par un
//! canal de commandes. Chaque commande écrit un rapport exploitable par
//! `check-gpui-camera.py`. Aucune API LiveKit, aucun compte : les frames sont
//! des dégradés et les événements imitent ceux du moteur.
use super::*;

pub(super) const REMOTE_CAMERA: &str = "camera:@camille:sion.test:APPAREIL";
const SHARE_KEY: &str = "@alex:sion.test";
const REMOTE_SID: &str = "sid-camera-1";

/// Deux caméras et quatre partages : six flux pour la réunion L7a.
const MEETING_REMOTE: &str = "camera:@camille:sion.test:APPAREIL";
const MEETING_SHARES: [(&str, [u8; 3]); 4] = [
    ("@alex:sion.test", [90, 110, 220]),
    ("@bruno:sion.test", [220, 150, 60]),
    ("@chloe:sion.test", [70, 190, 170]),
    ("@dina:sion.test", [190, 80, 200]),
];
const MEETING_ARRIVAL: (&str, [u8; 3]) = ("@elio:sion.test", [160, 200, 90]);

impl SionApp {
    pub(super) fn preview_camera_strip(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.voice.room = Some("!preview-3:sion.test".into());
        self.voice.connected = true;
        self.voice.camera = true;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: 1,
            session: 1,
            phase: crate::camera_state::CameraPhase::Published,
            device_id: Some("fixture-camera-0".into()),
            error: None,
        };
        self.backend
            .voice
            .preview_camera_track(REMOTE_CAMERA, REMOTE_SID, true);
        self.preview_camera_strip_frame(REMOTE_CAMERA, [210, 80, 80], window, cx);
        self.preview_camera_strip_frame(crate::camera::PREVIEW_KEY, [80, 170, 120], window, cx);
        self.preview_camera_strip_frame(SHARE_KEY, [90, 110, 220], window, cx);
        self.preview_camera_strip_command(window, cx);
    }

    fn preview_camera_strip_frame(
        &mut self,
        key: &str,
        color: [u8; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (width, height) = (320u32, 180u32);
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([
                color[0].saturating_add((x * 25 / width) as u8),
                color[1].saturating_add((y * 35 / height) as u8),
                color[2],
                255,
            ])
        });
        self.backend.voice.frames.push(
            key.into(),
            Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
        );
        self.receive_voice(crate::voice::VoiceEvent::Frames, window, cx);
    }

    fn preview_camera_strip_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self
            .backend
            .directory
            .join("preview-camera-strip-command.json");
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let Ok(bytes) = std::fs::read(&command) else {
                    continue;
                };
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                    continue;
                };
                let _ = std::fs::remove_file(&command);
                let updated = view.update_in(cx, |this, window, cx| {
                    let remote = REMOTE_CAMERA;
                    match value["action"].as_str().unwrap_or("") {
                        "status" => {}
                        "mute" => {
                            this.backend
                                .voice
                                .preview_camera_track(remote, REMOTE_SID, false);
                            this.receive_voice(
                                crate::voice::VoiceEvent::RemoveVideo(remote.into()),
                                window,
                                cx,
                            );
                        }
                        "late-frame" => {
                            // Arrivée après le mute : la garde de présentation
                            // doit la jeter, comme une frame restée en vol.
                            this.preview_camera_strip_frame(
                                remote,
                                [30, 200, 60],
                                window,
                                cx,
                            );
                        }
                        "unmute" => {
                            this.backend
                                .voice
                                .preview_camera_track(remote, REMOTE_SID, true);
                            this.preview_camera_strip_frame(
                                remote,
                                [80, 90, 230],
                                window,
                                cx,
                            );
                        }
                        "remove" => {
                            this.backend
                                .voice
                                .preview_camera_track(remote, REMOTE_SID, false);
                            this.receive_voice(
                                crate::voice::VoiceEvent::RemoveVideo(remote.into()),
                                window,
                                cx,
                            );
                        }
                        "local-stop" => {
                            this.voice.camera = false;
                            this.voice.camera_state = Default::default();
                            this.receive_voice(
                                crate::voice::VoiceEvent::RemoveVideo(
                                    crate::camera::PREVIEW_KEY.into(),
                                ),
                                window,
                                cx,
                            );
                        }
                        "local-late-frame" => {
                            this.preview_camera_strip_frame(
                                crate::camera::PREVIEW_KEY,
                                [230, 40, 40],
                                window,
                                cx,
                            );
                        }
                        "local-publish" => {
                            this.voice.camera = true;
                            this.voice.camera_state =
                                crate::camera_state::CameraStatus {
                                    attempt: 1,
                                    session: 1,
                                    phase: crate::camera_state::CameraPhase::Published,
                                    device_id: Some("fixture-camera-0".into()),
                                    error: None,
                                };
                            this.preview_camera_strip_frame(
                                crate::camera::PREVIEW_KEY,
                                [80, 170, 120],
                                window,
                                cx,
                            );
                        }
                        "pip-back" => {
                            if let Some(handle) = this.pips.get(remote) {
                                let _ = handle.update(cx, |view, window, cx| {
                                    view.preview_back(window, cx)
                                });
                            }
                        }
                        _ => {}
                    }
                    let pips: Value = this
                        .pips
                        .iter()
                        .filter_map(|(key, handle)| {
                            handle
                                .update(cx, |view, window, cx| view.pip_status(window, cx))
                                .ok()
                                .map(|status| (key.clone(), status))
                        })
                        .collect::<serde_json::Map<_, _>>()
                        .into();
                    let report = json!({
                        "id": value["id"],
                        "videos": {
                            "remote": this.videos.contains_key(remote),
                            "local": this.videos.contains_key(crate::camera::PREVIEW_KEY),
                            "share": this.videos.contains_key(SHARE_KEY),
                        },
                        "camera_keys": this.camera_keys(),
                        "names": this
                            .camera_keys()
                            .into_iter()
                            .map(|key| {
                                let name = this.camera_display_name(&key);
                                (key, Value::String(name))
                            })
                            .collect::<serde_json::Map<_, _>>(),
                        "camera_published": this.voice.camera_state.published(),
                        "expanded": this.camera_expanded,
                        "pips": pips,
                        "share_keys": this.share_keys(),
                        "room": this.voice.room,
                    });
                    std::fs::write(
                        this.backend
                            .directory
                            .join("preview-camera-strip-report.json"),
                        report.to_string(),
                    )
                    .unwrap();
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    // ── Réunion caméras + partages (L7a) ──────────────────────────────────

    /// Deux caméras publiées et quatre partages : six flux, au-delà de
    /// l'ancien plafond de quatre. Aucune webcam, aucun appel réel.
    pub(super) fn preview_camera_meeting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice.room = Some("!preview-meeting:sion.test".into());
        self.voice.connected = true;
        self.voice.camera = true;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: 1,
            session: 1,
            phase: crate::camera_state::CameraPhase::Published,
            device_id: Some("fixture-camera-0".into()),
            error: None,
        };
        self.backend
            .voice
            .preview_camera_track(MEETING_REMOTE, "sid-meeting-1", true);
        self.preview_meeting_frame(MEETING_REMOTE, [210, 80, 80], window, cx);
        self.preview_meeting_frame(crate::camera::PREVIEW_KEY, [80, 170, 120], window, cx);
        for (key, color) in MEETING_SHARES {
            self.preview_meeting_frame(key, color, window, cx);
        }
        self.preview_meeting_command(window, cx);
    }

    fn preview_meeting_frame(
        &mut self,
        key: &str,
        color: [u8; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (width, height) = (320u32, 180u32);
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([
                color[0].saturating_add((x * 25 / width) as u8),
                color[1].saturating_add((y * 35 / height) as u8),
                color[2],
                255,
            ])
        });
        self.backend.voice.frames.push(
            key.into(),
            Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
        );
        self.receive_voice(crate::voice::VoiceEvent::Frames, window, cx);
    }

    fn preview_meeting_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = self
            .backend
            .directory
            .join("preview-meeting-command.json");
        cx.spawn_in(window, async move |view, cx| {
            // Le rapport est réécrit à chaque tour : il garde l'id de la
            // dernière commande traitée, sinon le tour suivant le remettait à
            // `null` avant que le contrôle ne l'ait lu.
            let mut last_id = Value::Null;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let parsed = std::fs::read(&command)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                if let Some(value) = &parsed {
                    let _ = std::fs::remove_file(&command);
                    last_id = value["id"].clone();
                }
                let id = last_id.clone();
                let updated = view.update_in(cx, |this, window, cx| {
                    // Le rapport est réécrit à chaque tour, pas seulement sur
                    // commande : un clic réel sur la carte reste observable.
                    let value = parsed.unwrap_or_else(|| json!({}));
                    let action = value["action"].as_str().unwrap_or("");
                    let key = value["key"].as_str().unwrap_or("");
                    match action {
                        "open" => this.act(UiAction::MeetingShow(None), window, cx),
                        "system" => this.act(UiAction::MeetingSystem, window, cx),
                        "internal" => this.act(UiAction::MeetingInternal, window, cx),
                        "close" => this.act(UiAction::MeetingClose, window, cx),
                        "grid" => this.act(UiAction::MeetingFocus(String::new()), window, cx),
                        "focus" => this.act(UiAction::MeetingFocus(key.to_owned()), window, cx),
                        "toggle" => this.act(UiAction::MeetingToggle(key.to_owned()), window, cx),
                        "only" => this.act(UiAction::MeetingOnly(key.to_owned()), window, cx),
                        "all" => this.act(UiAction::MeetingAll, window, cx),
                        "pick" => this.act(UiAction::MeetingPick, window, cx),
                        "arrival" => {
                            this.preview_meeting_frame(
                                MEETING_ARRIVAL.0,
                                MEETING_ARRIVAL.1,
                                window,
                                cx,
                            );
                        }
                        "depart" => {
                            this.backend.voice.preview_camera_track(
                                MEETING_REMOTE,
                                "sid-meeting-1",
                                false,
                            );
                            this.receive_voice(
                                crate::voice::VoiceEvent::RemoveVideo(MEETING_REMOTE.into()),
                                window,
                                cx,
                            );
                        }
                        "mute-share" => {
                            this.receive_voice(
                                crate::voice::VoiceEvent::RemoveVideo(MEETING_SHARES[0].0.into()),
                                window,
                                cx,
                            );
                        }
                        "late-frame" => {
                            // Arrivée après le retrait : la garde de la caméra
                            // doit la jeter, jamais repeindre l'ancienne.
                            this.preview_meeting_frame(MEETING_REMOTE, [30, 200, 60], window, cx);
                        }
                        _ => {}
                    }
                    let mode = match this.meeting.mode {
                        meeting::MeetingMode::Closed => "closed",
                        meeting::MeetingMode::Internal => "internal",
                        meeting::MeetingMode::System => "system",
                    };
                    let catalog: Vec<Value> = this
                        .meeting_catalog()
                        .into_iter()
                        .map(|stream| {
                            json!({
                                "key": stream.key,
                                "name": stream.name,
                                "kind": match stream.kind {
                                    meeting::MeetingKind::Camera => "camera",
                                    meeting::MeetingKind::Screen => "screen",
                                },
                            })
                        })
                        .collect();
                    let selected: Vec<String> = this
                        .meeting_selected()
                        .into_iter()
                        .map(|stream| stream.key)
                        .collect();
                    let pips: Value = this
                        .pips
                        .iter()
                        .filter_map(|(key, handle)| {
                            handle
                                .update(cx, |view, window, cx| view.pip_status(window, cx))
                                .ok()
                                .map(|status| (key.clone(), status))
                        })
                        .collect::<serde_json::Map<_, _>>()
                        .into();
                    let report = json!({
                        "id": id,
                        "mode": mode,
                        "selection": this.meeting.selection,
                        "focus": this.meeting.focus,
                        "rect": this.meeting.rect,
                        "catalog": catalog,
                        "selected": selected,
                        "pips": pips,
                        "pip_keys": this.meeting.pip_keys,
                        "share_keys": this.share_keys(),
                        "camera_keys": this.camera_keys(),
                        "videos": this.videos.len(),
                        "room": this.voice.room,
                    });
                    std::fs::write(
                        this.backend.directory.join("preview-meeting-report.json"),
                        report.to_string(),
                    )
                    .unwrap();
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

// ── L7b : flux suspendus et 9e item sans première image ─────────────────

/// Caméra distante présente au catalogue du moteur mais sans pixels.
const SUSPENDED_REMOTE: &str = "camera:@sacha:sion.test:APPAREIL";
const SUSPENDED_CAMERA_SID: &str = "sid-suspended-camera";
const SUSPENDED_ROOM: &str = "!preview-suspended:sion.test";
/// Seuil réduit contrôlé : admet le partage focalisé, quatre vignettes et une
/// caméra (six flux distants sur huit) ; le dernier partage et la seconde
/// caméra restent suspendus. Le budget normal (192 Mio) admet les huit.
const ADMISSION_BUDGET: u64 = 148_000_000;
/// Six partages : le dernier n'a jamais livré de première image.
const SUSPENDED_SHARES: [(&str, [u8; 3]); 6] = [
    ("@alex:sion.test", [90, 110, 220]),
    ("@bruno:sion.test", [220, 150, 60]),
    ("@chloe:sion.test", [70, 190, 170]),
    ("@dina:sion.test", [190, 80, 200]),
    ("@elio:sion.test", [160, 200, 90]),
    ("@fanny:sion.test", [120, 100, 240]),
];

impl SionApp {
    /// Neuf flux au catalogue (caméra locale publiée + 2 caméras + 6
    /// partages). Le catalogue et les `receiving` viennent du vrai
    /// `VideoAdmission` : budget réduit contrôlé, le dernier partage et la
    /// caméra suspendue sont réellement refusés par le plan. Aucun appel SFU :
    /// le plan est appliqué à un transport factice.
    pub(super) fn preview_camera_suspended(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.voice.room = Some(SUSPENDED_ROOM.into());
        self.voice.connected = true;
        self.voice.camera = true;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: 1,
            session: 1,
            phase: crate::camera_state::CameraPhase::Published,
            device_id: Some("fixture-camera-0".into()),
            error: None,
        };
        self.backend
            .voice
            .preview_camera_track(MEETING_REMOTE, "sid-meeting-1", true);
        self.backend
            .voice
            .preview_camera_track(SUSPENDED_REMOTE, SUSPENDED_CAMERA_SID, true);
        #[cfg(debug_assertions)]
        {
            // Les frames de ce scénario passent la garde d'admission réelle.
            self.preview_engine_gate = true;
        }
        // Ordre d'arrivée du moteur : les partages d'abord, puis les caméras.
        // À budget réduit, le dernier partage et la seconde caméra sont les
        // derniers candidats et restent hors admission.
        let mut catalog: Vec<(String, bool)> = Vec::new();
        for (key, _) in &SUSPENDED_SHARES {
            catalog.push(((*key).into(), false));
        }
        catalog.push((MEETING_REMOTE.into(), true));
        catalog.push((SUSPENDED_REMOTE.into(), true));
        self.backend
            .voice
            .preview_video_reset(SUSPENDED_ROOM, ADMISSION_BUDGET, catalog);
        // Première passe sans focus : elle peuple le catalogue UI dont
        // `video_view_demand` déduit le partage ciblé. La seconde passe
        // applique cette demande au plan réel.
        let (catalog_snapshot, _) = self.backend.voice.preview_video_step();
        self.voice.video_streams = catalog_snapshot;
        self.sync_video_view();
        self.preview_suspended_admission(window, cx, true);
        self.preview_camera_suspended_command(window, cx);
    }

    /// Applique le plan réel au transport factice, puis aligne les pixels :
    /// un flux non admis perd son image, un flux réadmis en reçoit une. Le
    /// snapshot publié (`video_streams`) vient uniquement du plan.
    fn preview_suspended_admission(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        initial: bool,
    ) {
        let previous = self.voice.video_streams.clone();
        let (snapshot, _) = self.backend.voice.preview_video_step();
        let changed = initial || snapshot != previous;
        self.voice.video_streams = snapshot.clone();
        if !changed {
            return;
        }
        for stream in &snapshot {
            if stream.receiving {
                self.suspended_streams.remove(&stream.key);
                if !self.videos.contains_key(&stream.key) {
                    self.preview_meeting_frame(
                        &stream.key,
                        suspended_color(&stream.key),
                        window,
                        cx,
                    );
                }
            } else {
                // Événement du moteur : pixels retirés, entrée de catalogue,
                // sélection et fenêtre conservées.
                self.receive_voice(
                    crate::voice::VoiceEvent::VideoSuspended(stream.key.clone()),
                    window,
                    cx,
                );
            }
        }
        if initial {
            self.preview_meeting_frame(crate::camera::PREVIEW_KEY, [80, 170, 120], window, cx);
        }
    }

    /// Neuf caméras (huit distantes + la locale) au budget normal : toutes
    /// admises et peintes dans une seule carte de réunion.
    fn preview_suspended_nine_cameras(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys: Vec<String> = (1..=8)
            .map(|index| format!("camera:@u{index}:sion.test:APPAREIL"))
            .collect();
        self.voice.room = Some(SUSPENDED_ROOM.into());
        self.backend.voice.preview_video_reset(
            SUSPENDED_ROOM,
            crate::video_budget::REMOTE_BUDGET_BYTES,
            keys.iter().map(|key| (key.clone(), true)).collect(),
        );
        self.voice.video_streams.clear();
        let (snapshot, _) = self.backend.voice.preview_video_step();
        self.voice.video_streams = snapshot;
        self.suspended_streams.clear();
        for (index, key) in keys.iter().enumerate() {
            self.backend
                .voice
                .preview_camera_track(key, &format!("sid-nine-{index}"), true);
            self.preview_meeting_frame(key, suspended_color(key), window, cx);
        }
        self.act(UiAction::MeetingShow(None), window, cx);
        self.sync_video_view();
    }

    fn preview_camera_suspended_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self
            .backend
            .directory
            .join("preview-suspended-command.json");
        cx.spawn_in(window, async move |view, cx| {
            let mut last_id = Value::Null;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let parsed = std::fs::read(&command)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                if let Some(value) = &parsed {
                    let _ = std::fs::remove_file(&command);
                    last_id = value["id"].clone();
                }
                let report_id = last_id.clone();
                let updated = view.update_in(cx, move |this, window, cx| {
                    let value = parsed.unwrap_or_else(|| json!({}));
                    let action = value["action"].as_str().unwrap_or("");
                    let key = value["key"].as_str().unwrap_or("").to_owned();
                    match action {
                        "open" => this.act(UiAction::MeetingShow(None), window, cx),
                        "system" => this.act(UiAction::MeetingSystem, window, cx),
                        "internal" => this.act(UiAction::MeetingInternal, window, cx),
                        "close" => this.act(UiAction::MeetingClose, window, cx),
                        "grid" => this.act(UiAction::MeetingFocus(String::new()), window, cx),
                        "focus" => this.act(UiAction::MeetingFocus(key), window, cx),
                        "toggle" => this.act(UiAction::MeetingToggle(key), window, cx),
                        "only" => this.act(UiAction::MeetingOnly(key), window, cx),
                        "all" => this.act(UiAction::MeetingAll, window, cx),
                        "pick" => this.act(UiAction::MeetingPick, window, cx),
                        "pip" => this.act(UiAction::Pip(key), window, cx),
                        "suspend" => this.receive_voice(
                            crate::voice::VoiceEvent::VideoSuspended(key),
                            window,
                            cx,
                        ),
                        "remove" => this.receive_voice(
                            crate::voice::VoiceEvent::RemoveVideo(key),
                            window,
                            cx,
                        ),
                        "frame" | "stale" => {
                            this.preview_meeting_frame(&key, [60, 200, 120], window, cx);
                        }
                        "nine-cams" => {
                            this.preview_suspended_nine_cameras(window, cx);
                        }
                        "mosaic-off" => {
                            // Le panneau fermé garde des onglets par partage :
                            // la mosaïque n'en peint aucun.
                            this.preferences.layout.share_mosaic = false;
                            this.sync_video_view();
                            cx.notify();
                        }
                        _ => {}
                    }
                    // Le plan réel est recalculé après chaque action, jamais à
                    // chaque frame : l'UI n'a poussé la vue que sur un vrai
                    // changement.
                    this.preview_suspended_admission(window, cx, false);
                    let mode = match this.meeting.mode {
                        meeting::MeetingMode::Closed => "closed",
                        meeting::MeetingMode::Internal => "internal",
                        meeting::MeetingMode::System => "system",
                    };
                    let catalog: Vec<Value> = this
                        .meeting_catalog()
                        .into_iter()
                        .map(|stream| {
                            json!({
                                "key": stream.key,
                                "name": stream.name,
                                "kind": match stream.kind {
                                    meeting::MeetingKind::Camera => "camera",
                                    meeting::MeetingKind::Screen => "screen",
                                },
                            })
                        })
                        .collect();
                    let selected: Vec<String> = this
                        .meeting_selected()
                        .into_iter()
                        .map(|stream| stream.key)
                        .collect();
                    let videos: Vec<String> = this.videos.keys().cloned().collect();
                    let receiving: Vec<String> = this
                        .voice
                        .video_streams
                        .iter()
                        .filter(|stream| stream.receiving)
                        .map(|stream| stream.key.clone())
                        .collect();
                    let (transport, plan) = this.backend.voice.preview_video_state();
                    let plan: Vec<Value> = plan
                        .iter()
                        .map(|command| match command {
                            crate::video_budget::SubscriptionCommand::Unsubscribe { key } => {
                                json!({"unsubscribe": key})
                            }
                            crate::video_budget::SubscriptionCommand::Subscribe { key, focus } => {
                                json!({"subscribe": key, "focus": focus})
                            }
                        })
                        .collect();
                    let budget = this.backend.voice.preview_video_budget();
                    let pips: Value = this
                        .pips
                        .iter()
                        .filter_map(|(key, handle)| {
                            handle
                                .update(cx, |view, window, cx| view.pip_status(window, cx))
                                .ok()
                                .map(|status| (key.clone(), status))
                        })
                        .collect::<serde_json::Map<_, _>>()
                        .into();
                    let report = json!({
                        "id": report_id,
                        "mode": mode,
                        "selection": this.meeting.selection,
                        "focus": this.meeting.focus,
                        "catalog": catalog,
                        "selected": selected,
                        "videos": videos,
                        "receiving": receiving,
                        "admission": {"budget": budget, "transport": transport, "plan": plan},
                        "suspended": this.suspended_streams,
                        "camera_keys": this.camera_keys(),
                        "share_keys": this.share_keys(),
                        "view": this.video_view_trace(),
                        "pips": pips,
                        "room": this.voice.room,
                    });
                    std::fs::write(
                        this.backend
                            .directory
                            .join("preview-suspended-report.json"),
                        report.to_string(),
                    )
                    .unwrap();
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

/// Couleur stable d'un flux du scénario suspendu.
fn suspended_color(key: &str) -> [u8; 3] {
    if key == MEETING_REMOTE {
        return [210, 80, 80];
    }
    SUSPENDED_SHARES
        .iter()
        .find(|(share, _)| *share == key)
        .map_or([60, 200, 120], |(_, color)| *color)
}
