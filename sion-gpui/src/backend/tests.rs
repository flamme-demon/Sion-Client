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
        backend.execute(Action::Send { room: room.clone(), text: "Bonjour depuis GPUI 👋".into(), reply: None, edit: None, transaction: "gpui-roundtrip-1".into() }).await.unwrap();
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
        backend.execute(Action::Send { room: room.clone(), text: "Message modifié".into(), reply: None, edit: Some(original.clone()), transaction: "gpui-roundtrip-edit".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.event_id == original && message.text == "Message modifié")).await;
        wait_until(&peer.core, &room, |timeline| timeline.messages.iter().any(|message| message.event_id == original && message.text == "Message modifié")).await;
        peer.execute(Action::Send { room: room.clone(), text: "Bien reçu depuis le deuxième client".into(), reply: None, edit: None, transaction: "gpui-peer-reply".into() }).await.unwrap();
        wait_until(&backend.core, &room, |timeline| timeline.messages.iter().any(|message| message.text == "Bien reçu depuis le deuxième client")).await;
        backend.execute(Action::Send { room: room.clone(), text: "Réponse chiffrée".into(), reply: Some(original.clone()), edit: None, transaction: "gpui-roundtrip-reply".into() }).await.unwrap();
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
