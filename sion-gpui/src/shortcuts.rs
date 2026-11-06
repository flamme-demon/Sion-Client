use crate::backend::Event;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static CANCEL: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn is_current(generation: u64) -> bool {
    GENERATION.load(Ordering::Acquire) == generation
}

pub fn configure(
    runtime: &Arc<crate::runtime::Runtime>,
    events: async_channel::Sender<Event>,
    enabled: bool,
) {
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    if let Some(cancel) = CANCEL
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        let _ = cancel.send(());
    }
    let _ = events.try_send(Event::ShortcutsActive(generation, false));
    if !enabled {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let (cancel, receiver) = tokio::sync::oneshot::channel();
        *CANCEL.lock().unwrap_or_else(|error| error.into_inner()) = Some(cancel);
        runtime.spawn(async move {
            if let Err(error) = portal(events.clone(), receiver, generation).await {
                if !is_current(generation) {
                    return;
                }
                let _ = events.send(Event::ShortcutsActive(generation, false)).await;
                let _ = events
                    .send(Event::Failed {
                        id: None,
                        message: format!("Raccourcis globaux : {error}"),
                    })
                    .await;
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = runtime;
        let _ = events.try_send(Event::Failed { id: None, message: "Les raccourcis globaux de cette version utilisent le portail Linux. Les raccourcis de la fenêtre restent disponibles.".into() });
    }
}

#[cfg(target_os = "linux")]
async fn portal(
    events: async_channel::Sender<Event>,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    generation: u64,
) -> anyhow::Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let applications = directories::BaseDirs::new()
        .ok_or_else(|| anyhow::anyhow!("Dossier utilisateur indisponible"))?
        .data_dir()
        .join("applications");
    std::fs::create_dir_all(&applications)?;
    let executable = std::env::current_exe()?
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    std::fs::write(
        applications.join("com.sion.gpui.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Sion GPUI\nExec=\"{executable}\"\nTerminal=false\nCategories=Network;Chat;\n"
        ),
    )?;
    let _ = ashpd::register_host_app("com.sion.gpui".parse()?).await;
    let portal = tokio::select! { result = GlobalShortcuts::new() => result?, _ = &mut cancel => return Ok(()) };
    let session = tokio::select! { result = portal.create_session(Default::default()) => result?, _ = &mut cancel => return Ok(()) };
    let mut activated = std::pin::pin!(portal.receive_activated().await?);
    let mut deactivated = std::pin::pin!(portal.receive_deactivated().await?);
    let shortcuts = [
        NewShortcut::new("sion-gpui-mute-f8", "Couper ou réactiver le micro")
            .preferred_trigger("F8"),
        NewShortcut::new("sion-gpui-deafen-f9", "Activer ou désactiver la sourdine")
            .preferred_trigger("F9"),
        NewShortcut::new("sion-gpui-push-f10", "Maintenir pour parler").preferred_trigger("F10"),
    ];
    let request = tokio::select! {
        result = portal.bind_shortcuts(&session, &shortcuts, None, Default::default()) => result?,
        _ = &mut cancel => { let _ = session.close().await; return Ok(()); }
    };
    request.response()?;
    events
        .send(Event::ShortcutsActive(generation, true))
        .await?;
    loop {
        let (action, pressed) = tokio::select! {
            signal = activated.next() => { let Some(signal) = signal else { break }; (signal.shortcut_id().to_owned(), true) }
            signal = deactivated.next() => { let Some(signal) = signal else { break }; (signal.shortcut_id().to_owned(), false) }
            _ = &mut cancel => break,
        };
        let action = if action.contains("mute") {
            "mute"
        } else if action.contains("deafen") {
            "deafen"
        } else {
            "push"
        };
        if events
            .send(Event::Shortcut {
                generation,
                action: action.into(),
                pressed,
            })
            .await
            .is_err()
        {
            break;
        }
    }
    let _ = session.close().await;
    let _ = events.send(Event::ShortcutsActive(generation, false)).await;
    Ok(())
}
