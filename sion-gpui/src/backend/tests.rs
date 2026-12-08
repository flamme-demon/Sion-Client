use super::*;
use std::time::Duration;

#[test]
fn logout_cancels_a_draft_before_it_acquires_the_upload_slot() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        global_shortcuts: false,
        ..Default::default()
    };
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        let permit = backend.draft_sends.acquire().await.unwrap();
        backend.dispatch(Action::SendDraft(crate::composer_backend::DraftBatch {
            owner: "@one:test".into(),
            request: 900,
            room: "!draft:test".into(),
            files: vec![],
            text: String::new(),
            reply: None,
            caption: false,
            text_transaction: "draft-text".into(),
        }));
        assert!(
            backend
                .draft_cancellations
                .lock()
                .unwrap()
                .contains_key(&900)
        );
        backend.dispatch(Action::Logout);
        drop(permit);
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(backend.draft_cancellations.lock().unwrap().is_empty());
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(event, Event::DraftFinished { request: 900, .. }));
        }
    });
}

#[test]
fn pin_refreshes_coalesce_bursts_but_read_again_after_an_inflight_change() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        global_shortcuts: false,
        ..Default::default()
    };
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        let permits = backend.pin_fetches.acquire_many(2).await.unwrap();
        for _ in 0..100 {
            backend.dispatch(Action::Pins("!pins:test".into()));
        }
        assert_eq!(backend.pin_refreshes.lock().unwrap().len(), 1);
        assert_eq!(
            backend.pin_refreshes.lock().unwrap().get("!pins:test"),
            Some(&true)
        );
        drop(permits);
        tokio::time::timeout(Duration::from_secs(3), async {
            let mut reads = 0;
            while reads < 2 {
                match events.recv().await.unwrap() {
                    Event::PinsFailed { room, .. } => {
                        assert_eq!(room, "!pins:test");
                        reads += 1;
                    }
                    Event::Failed { .. } => panic!("a pin error escaped its room"),
                    _ => {}
                }
            }
            while !backend.pin_refreshes.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(event, Event::PinsFailed { .. }));
        }
    });
}

#[test]
fn message_reads_cancel_before_io_and_keep_their_request_on_failure() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        global_shortcuts: false,
        ..Default::default()
    };
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        let permits = backend.message_fetches.acquire_many(2).await.unwrap();
        for request in 700..800 {
            backend.dispatch(Action::ReadMessage {
                request,
                room: "!fixture:test".into(),
                event: "$pin".into(),
            });
            backend.dispatch(Action::CancelMessage(request));
        }
        drop(permits);
        tokio::time::sleep(Duration::from_millis(60)).await;
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(
                event,
                Event::MessageRead {request,..} if (700..800).contains(&request)
            ));
        }
        assert!(backend.message_cancellations.lock().unwrap().is_empty());
        backend.dispatch(Action::ReadMessage {
            request: 900,
            room: "!fixture:test".into(),
            event: "$pin".into(),
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Event::MessageRead {
                    request,
                    room,
                    event,
                    result,
                } = events.recv().await.unwrap()
                {
                    assert_eq!(request, 900);
                    assert_eq!(room, "!fixture:test");
                    assert_eq!(event, "$pin");
                    assert!(result.is_err());
                    break;
                }
            }
        })
        .await
        .unwrap();
    });
}

#[test]
fn cancelling_media_while_waiting_for_cache_never_publishes_a_late_file_or_failure() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        global_shortcuts: false,
        ..Default::default()
    };
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        let cache = backend.media_cache.write().await;
        for request in [900, 901] {
            backend.dispatch(Action::OpenMedia {
                request,
                url: "fixture:must-not-be-read".into(),
                name: "video.mkv".into(),
            });
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        backend.dispatch(Action::CancelMedia(900));
        backend.dispatch(Action::CancelMedia(901));
        drop(cache);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(backend.media_cancellations.lock().unwrap().is_empty());
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(
                    event,
                    Event::OpenFile {
                        request: 900 | 901,
                        ..
                    } | Event::MediaFailed {
                        request: 900 | 901,
                        ..
                    }
                ),
                "A cancelled media request published a result"
            );
        }
    });
}

#[test]
fn media_requests_keep_their_identity_and_purge_waits_for_cache_users() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        global_shortcuts: false,
        ..Default::default()
    };
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        // Unsupported media fails locally, with the same request as the click.
        backend.dispatch(Action::OpenMedia {
            request: 41,
            url: "fixture:invalid".into(),
            name: "test.png".into(),
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Event::MediaFailed { request, .. } = events.recv().await.unwrap() {
                    assert_eq!(request, 41);
                    break;
                }
            }
        })
        .await
        .unwrap();
        use std::hash::{DefaultHasher, Hash, Hasher};
        let url = "http://127.0.0.1:1/already-cached";
        let mut hash = DefaultHasher::new();
        url.hash(&mut hash);
        let path = directory
            .path()
            .join(format!("cache/media/{:016x}-test.png", hash.finish()));
        crate::config::private_write(&path, b"cached image").unwrap();
        backend
            .execute(Action::OpenMedia {
                request: 42,
                url: url.into(),
                name: "test.png".into(),
            })
            .await
            .unwrap();
        loop {
            if let Event::OpenFile {
                request,
                path: received,
                name,
            } = events.recv().await.unwrap()
            {
                assert_eq!(request, 42);
                assert_eq!(received, path);
                assert_eq!(name, "test.png");
                break;
            }
        }
        let reading = backend.media_cache.read().await;
        let worker = backend.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let mut purge = tokio::spawn(async move {
            let _ = started_tx.send(());
            worker
                .local_setting(43, "settings-cache-purge", serde_json::Value::Null)
                .await
        });
        started_rx.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut purge)
                .await
                .is_err()
        );
        assert!(path.exists());
        drop(reading);
        tokio::time::timeout(Duration::from_secs(3), purge)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!path.exists());
        backend.events.close();
    });
}

#[cfg(feature = "native-voice")]
#[test]
fn releasing_push_closes_capture_while_connect_is_queued() {
    let directory = tempfile::tempdir().unwrap();
    let preferences = Preferences {
        push_to_talk: true,
        ..Default::default()
    };
    let (backend, _events) = Backend::with_vault(
        directory.path().into(),
        &preferences,
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        use crate::voice::VoiceCommand;
        backend
            .voice
            .dispatch(VoiceCommand::Join("!test:invalid".into()));
        backend.voice.dispatch(VoiceCommand::Push(true));
        backend.voice.dispatch(VoiceCommand::Push(false));
        // The capture callback sees release before the command worker gets
        // any opportunity to complete a connection or a Matrix request.
        assert!(!sion_native_audio::device_capture_allowed());
        backend.events.close();
        backend.voice.leave().await;
    });
}

async fn wait_until(core: &CoeurMatrix, room: &str, condition: impl Fn(&FilSalon) -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if core
                .fils_actuels()
                .iter()
                .any(|timeline| timeline.salon == room && condition(timeline))
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("le fil Matrix n'a pas atteint l'état attendu");
}

#[test]
#[ignore = "serveur Matrix jetable : SION_GPUI_TEST_SERVER et SION_GPUI_TEST_TOKEN"]
fn encrypted_roundtrip_through_the_gpui_backend() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let server = std::env::var("SION_GPUI_TEST_SERVER").expect("serveur de test");
    let token = std::env::var("SION_GPUI_TEST_TOKEN").expect("jeton du serveur de test");
    assert!(
        server.starts_with("http://127.0.0.1:"),
        "ce test ne doit utiliser qu'un serveur local jetable"
    );
    let directory = tempfile::tempdir().unwrap();
    let peer_directory = tempfile::tempdir().unwrap();
    let (backend, events) = Backend::with_vault(
        directory.path().into(),
        &Preferences::default(),
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    let (peer, peer_events) = Backend::with_vault(
        peer_directory.path().into(),
        &Preferences::default(),
        Arc::new(sion_matrix::CoffreMemoire::refusant()),
    )
    .unwrap();
    backend.runtime.block_on(async {
        let account = format!("gpui-{}", uuid::Uuid::new_v4().simple());
        backend.execute(Action::Login { server: server.clone(), username: account, password: uuid::Uuid::new_v4().to_string(), token: Some(token.clone()), register: true }).await.expect("inscription et connexion");
        peer.execute(Action::Login { server: server.clone(), username: format!("gpui-peer-{}", uuid::Uuid::new_v4().simple()), password: uuid::Uuid::new_v4().to_string(), token: Some(token), register: true }).await.expect("inscription du deuxième appareil");
        let drain = tokio::spawn(async move { while peer_events.recv().await.is_ok() {} });
        assert!(matches!(backend.core.etat_actuel(), EtatConnexion::Connecte { .. }));
        backend.execute(Action::Mutate { id: 42, kind: Mutation::CreateRoom, room: String::new(), target: String::new(), fields: json!({ "name": "Sion GPUI — test chiffré", "encrypted": true, "public": false, "voice": false }) }).await.unwrap();
        let room = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Event::Completed { id: 42, data } = events.recv().await.unwrap() { break data["room"].as_str().unwrap().to_owned(); }
            }
        }).await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            while !backend.core.salons_actuels().iter().any(|channel| channel.id == room) { tokio::time::sleep(Duration::from_millis(100)).await; }
        }).await.unwrap();
        backend.execute(Action::Select(room.clone())).await.unwrap();
        let peer_user = peer.core.client().await.unwrap().user_id().unwrap().to_string();
        backend.core.inviter(&room, &peer_user).await.unwrap();
        peer.execute(Action::Mutate { id: 43, kind: Mutation::Join, room: String::new(), target: room.clone(), fields: Value::Null }).await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            while !peer.core.salons_actuels().iter().any(|channel| channel.id == room && channel.membership == "join") { tokio::time::sleep(Duration::from_millis(100)).await; }
        }).await.unwrap();
        peer.execute(Action::More(room.clone())).await.unwrap();
        assert!(backend.core.details_salon(&room).await.unwrap().peut_ecrire);
        backend.execute(Action::Send { room: room.clone(), text: "Bonjour depuis GPUI 👋".into(), reply: None, edit: None, thread: None, also_in_room: false, transaction: "gpui-roundtrip-1".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.text == "Bonjour depuis GPUI 👋")).await;
        wait_until(&peer.core, &room, |timeline| timeline.messages.iter().any(|message| message.text == "Bonjour depuis GPUI 👋")).await;
        let original = backend.core.fils_actuels().iter().find(|timeline| timeline.salon == room).unwrap().messages.iter().find(|message| message.text == "Bonjour depuis GPUI 👋").unwrap().event_id.clone();
        let mut raw_url = reqwest::Url::parse(&server).unwrap();
        raw_url.path_segments_mut().unwrap().extend(["_matrix", "client", "v3", "rooms", &room, "event", &original]);
        let raw: Value = reqwest::Client::new().get(raw_url).bearer_auth(backend.core.client().await.unwrap().access_token().unwrap()).send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
        assert_eq!(raw["type"], "m.room.encrypted", "le serveur ne doit recevoir que le contenu chiffré");
        backend.execute(Action::React { room: room.clone(), event: original.clone(), emoji: "👍".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.event_id == original && message.reactions.as_ref().is_some_and(|reactions| reactions.iter().any(|reaction| reaction.emoji == "👍")))).await;
        backend.execute(Action::Pin { room: room.clone(), event: original.clone() }).await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), async {
            while !backend.core.epingles(&room).await.unwrap().iter().any(|pin| pin.event_id == original) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await.expect("synchronisation de l'épingle");
        backend.execute(Action::Send { room: room.clone(), text: "Message modifié".into(), reply: None, edit: Some(original.clone()), thread: None, also_in_room: false, transaction: "gpui-roundtrip-edit".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.event_id == original && message.text == "Message modifié")).await;
        wait_until(&peer.core, &room, |timeline| timeline.messages.iter().any(|message| message.event_id == original && message.text == "Message modifié")).await;
        peer.execute(Action::Send { room: room.clone(), text: "Bien reçu depuis le deuxième client".into(), reply: None, edit: None, thread: None, also_in_room: false, transaction: "gpui-peer-reply".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.text == "Bien reçu depuis le deuxième client")).await;
        backend.execute(Action::Send { room: room.clone(), text: "Réponse chiffrée".into(), reply: Some(original.clone()), edit: None, thread: None, also_in_room: false, transaction: "gpui-roundtrip-reply".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.text == "Réponse chiffrée" && message.reply_to.as_ref().is_some_and(|reply| reply.event_id == original))).await;
        backend.execute(Action::Delete { room: room.clone(), event: original.clone() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| !timeline.messages.iter().any(|message| message.event_id == original)).await;
        backend.execute(Action::Logout).await.unwrap();
        assert!(matches!(backend.core.etat_actuel(), EtatConnexion::Deconnecte));
        assert!(!directory.path().join("matrix/session.json").exists());
        peer.execute(Action::Logout).await.unwrap();
        drain.abort();
    });
}

#[test]
fn un_salon_est_commun_par_sa_regle_publique_ou_son_allow_d_espace() {
    let espace = "!equipe:test";
    assert!(space_common_rule(None, espace) == false);
    assert!(space_common_rule(Some(&json!({"join_rule": "public"})), espace));
    assert!(space_common_rule(
        Some(&json!({"join_rule": "restricted", "allow": [
            {"type": "m.room_membership", "room_id": "!autre:test"},
            {"type": "m.room_membership", "room_id": "!equipe:test"},
        ]})),
        espace
    ));
    assert!(space_common_rule(
        Some(&json!({"join_rule": "knock_restricted", "allow": [
            {"type": "m.room_membership", "room_id": "!equipe:test"},
        ]})),
        espace
    ));
    assert!(!space_common_rule(
        Some(&json!({"join_rule": "restricted", "allow": [
            {"type": "m.room_membership", "room_id": "!autre:test"},
        ]})),
        espace
    ));
    assert!(!space_common_rule(Some(&json!({"join_rule": "invite"})), espace));
}

#[test]
fn un_avatar_est_recadre_en_carre_256_pixels_avant_l_envoi() {
    use crate::image_crop::{crop_rect, decode, final_image};
    use image::{Rgba, RgbaImage};
    // 400×240 : le carré vient de la hauteur (240), centré, puis 256×256.
    let source = RgbaImage::from_fn(400, 240, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, 40, 255])
    });
    let mut png = Vec::new();
    source
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let decoded = decode(&png).unwrap();
    let rect = crop_rect(decoded.width(), decoded.height(), 1., (0., 0.), (crate::image_crop::VIEW, crate::image_crop::VIEW));
    assert!((rect.width - 240.).abs() < 0.01, "{rect:?}");
    let jpeg = final_image(&decoded, rect, (256, 256)).unwrap();
    let decoded = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (256, 256));
    assert!(jpeg.starts_with(&[0xFF, 0xD8]), "l'avatar part en JPEG");
    // Un fichier vide ou illisible est refusé explicitement.
    assert!(decode(b"pas une image").is_err());
}

#[test]
fn un_avatar_trop_grand_est_refuse_avant_decodage() {
    use image::{Rgba, RgbaImage};
    let source = RgbaImage::from_pixel(4097, 8, Rgba([0, 0, 0, 255]));
    let mut png = Vec::new();
    source
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let error = crate::image_crop::decode(&png).unwrap_err().to_string();
    assert!(!error.is_empty());
}

#[test]
fn la_hierarchie_espace_fusionne_les_pages_sans_perdre_children_state() {
    // `hierarchieEspace` de Tauri suit `next_batch` : la première page porte le
    // children_state de la racine, les suivantes les salons plus lointains.
    let page1 = json!({
        "rooms": [
            {
                "room_id": "!espace:test",
                "room_type": "m.space",
                "children_state": [
                    {"type": "m.space.child", "state_key": "!a:test",
                     "content": {"via": ["test"], "suggested": true}},
                ],
            },
            {"room_id": "!a:test", "name": "A"},
        ],
        "next_batch": "page-2",
    });
    let page2 = json!({
        "rooms": [
            {"room_id": "!a:test", "name": "A (doublon de page)"},
            {"room_id": "!b:test", "name": "B"},
        ],
    });
    let fusion = fusionner_hierarchie(vec![page1, page2]);
    let rooms = fusion["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 3);
    // La racine garde son children_state (elle vient de la première page).
    assert_eq!(rooms[0]["room_id"], "!espace:test");
    assert_eq!(rooms[0]["children_state"][0]["content"]["suggested"], true);
    // Un doublon ne remplace pas la première version.
    assert_eq!(rooms[1]["name"], "A");
    assert_eq!(rooms[2]["room_id"], "!b:test");
}

#[test]
fn un_echec_de_lecture_apres_creation_conserve_l_id_de_l_espace() {
    // Contrat de `space_create` dès que `creer_espace` a réussi : une lecture
    // de détails qui échoue devient un échec partiel, l'ID reste renvoyé et
    // l'UI peut reprendre sans créer un second Espace.
    let payload = Backend::space_create_payload(
        "!cree:sion.test",
        vec!["!cree:sion.test : lecture impossible".to_owned()],
    );
    assert_eq!(payload["space"], "!cree:sion.test");
    assert_eq!(payload["partial_failures"].as_array().unwrap().len(), 1);
    let complet = Backend::space_create_payload("!cree:sion.test", Vec::new());
    assert_eq!(complet["space"], "!cree:sion.test");
    assert!(complet["partial_failures"].as_array().unwrap().is_empty());
}

/// Petit serveur HTTP local : `/` redirige vers `location`, toute autre page
/// répond « secret ». Renvoie le port et le compteur des pages secrètes servies.
fn redirecting_server(
    location: impl Fn(u16) -> String + Send + 'static,
) -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let secrets = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let served = secrets.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]);
            let reply = if request.starts_with("GET / ") {
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    location(port)
                )
            } else {
                served.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret".into()
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    (port, secrets)
}

#[tokio::test]
async fn media_from_messages_never_reaches_the_local_network() {
    let (port, secrets) = redirecting_server(|port| format!("http://127.0.0.1:{port}/secret"));
    // Adresse privée d'emblée : refusée avant toute connexion.
    assert!(download_http(&format!("http://127.0.0.1:{port}/secret"), false).await.is_err());
    // Redirection vers le réseau local : refusée AVANT d'être suivie. Le
    // premier saut est forcé ici par le client public lui-même (un vrai
    // appelant aurait refusé l'adresse de départ).
    let client = crate::link_preview_fetch::public_client_builder().build().unwrap();
    assert!(client.get(format!("http://127.0.0.1:{port}/")).send().await.is_err());
    assert!(crate::link_preview_fetch::client().get(format!("http://127.0.0.1:{port}/")).send().await.is_err());
    assert_eq!(secrets.load(std::sync::atomic::Ordering::SeqCst), 0, "aucune page privée servie");
    // L'adresse tapée par l'utilisateur lui-même (son de signal) passe.
    assert_eq!(download_http(&format!("http://127.0.0.1:{port}/secret"), true).await.unwrap(), b"secret");
}

#[test]
fn decouvrir_separe_le_serveur_de_la_recherche() {
    assert_eq!(discover_term(""), (None, None));
    assert_eq!(discover_term("\njeux"), (None, Some("jeux")));
    assert_eq!(discover_term("matrix.org\n"), (Some("matrix.org"), None));
    assert_eq!(
        discover_term(" https://matrix.org/ \n  Matrix HQ "),
        (Some("matrix.org"), Some("Matrix HQ"))
    );
    assert_eq!(discover_term("http://exemple.fr"), (Some("exemple.fr"), None));
}

#[test]
fn seules_les_adhesions_knock_sont_des_demandes() {
    let adhesions = vec![
        ("@lea:sion.test".to_owned(), json!({"membership": "knock", "displayname": "Léa", "reason": "  Salut  "})),
        ("@paul:sion.test".to_owned(), json!({"membership": "knock"})),
        ("@alex:sion.test".to_owned(), json!({"membership": "join", "displayname": "Alex"})),
        ("@zoe:sion.test".to_owned(), json!({"membership": "invite"})),
    ];
    assert_eq!(
        knock_requests(&adhesions),
        vec![
            json!({"userId": "@lea:sion.test", "displayName": "Léa", "reason": "Salut"}),
            json!({"userId": "@paul:sion.test", "displayName": "paul", "reason": ""}),
        ]
    );
}
