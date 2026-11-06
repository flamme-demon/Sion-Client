use crate::backend::Event;
use std::sync::{Arc, Mutex};

static CANCEL: Mutex<Option<tokio::sync::oneshot::Sender<()>>> = Mutex::new(None);

pub fn configure(
    runtime: &Arc<tokio::runtime::Runtime>,
    events: async_channel::Sender<Event>,
    enabled: bool,
) {
    if let Some(cancel) = CANCEL
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        let _ = cancel.send(());
    }
    let _ = events.try_send(Event::ShortcutsActive(false));
    if !enabled {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let (cancel, receiver) = tokio::sync::oneshot::channel();
        *CANCEL.lock().unwrap_or_else(|error| error.into_inner()) = Some(cancel);
        runtime.spawn(async move {
            if let Err(error) = portal(events.clone(), receiver).await {
                let _ = events.send(Event::ShortcutsActive(false)).await;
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
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let mut activated = std::pin::pin!(portal.receive_activated().await?);
    let mut deactivated = std::pin::pin!(portal.receive_deactivated().await?);
    let shortcuts = [
        NewShortcut::new("sion-gpui-mute-f8", "Couper ou réactiver le micro")
            .preferred_trigger("F8"),
        NewShortcut::new("sion-gpui-deafen-f9", "Activer ou désactiver la sourdine")
            .preferred_trigger("F9"),
        NewShortcut::new("sion-gpui-push-f10", "Maintenir pour parler").preferred_trigger("F10"),
    ];
    let request = portal
        .bind_shortcuts(&session, &shortcuts, None, Default::default())
        .await?;
    request.response()?;
    events.send(Event::ShortcutsActive(true)).await?;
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
    let _ = events.send(Event::ShortcutsActive(false)).await;
    Ok(())
}
