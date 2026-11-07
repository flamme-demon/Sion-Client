use crate::backend::Event;
use crate::i18n::t;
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
    bindings: [String; 3],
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
            if let Err(error) = portal(events.clone(), receiver, generation, bindings).await {
                if !is_current(generation) {
                    return;
                }
                let _ = events.send(Event::ShortcutsActive(generation, false)).await;
                let _ = events
                    .send(Event::Failed {
                        id: None,
                        message: crate::i18n::args(
                            "gpui.globalShortcutsError",
                            &[("error", error.to_string())],
                        ),
                    })
                    .await;
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = runtime;
        let _ = events.try_send(Event::Failed {
            id: None,
            message: t(
                "gpui.ui.global_shortcuts_in_this_version_use_the_linux_portal_window_shortcuts",
            )
            .into(),
        });
    }
}

#[cfg(target_os = "linux")]
async fn portal(
    events: async_channel::Sender<Event>,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    generation: u64,
    bindings: [String; 3],
) -> anyhow::Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let applications = directories::BaseDirs::new()
        .ok_or_else(|| anyhow::anyhow!(t("gpui.ui.user_folder_unavailable")))?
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
    let triggers = bindings.map(|binding| portal_trigger(&binding));
    let shortcuts = [
        NewShortcut::new(
            "sion-gpui-mute-f8",
            t("gpui.ui.mute_or_unmute_the_microphone"),
        )
        .preferred_trigger(triggers[0].as_str()),
        NewShortcut::new("sion-gpui-deafen-f9", t("gpui.ui.toggle_deafen"))
            .preferred_trigger(triggers[1].as_str()),
        NewShortcut::new("sion-gpui-push-f10", t("gpui.ui.push_to_talk"))
            .preferred_trigger(triggers[2].as_str()),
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

pub fn bindings(preferences: &crate::config::Preferences) -> [String; 3] {
    [
        preferences.mute_shortcut.clone(),
        preferences.deafen_shortcut.clone(),
        preferences.push_shortcut.clone(),
    ]
}
fn portal_trigger(key: &str) -> String {
    key.split('-')
        .map(|part| match part {
            "ctrl" => "CTRL".into(),
            "alt" => "ALT".into(),
            "shift" => "SHIFT".into(),
            "super" | "cmd" => "LOGO".into(),
            _ if part.starts_with('f') && part[1..].parse::<u8>().is_ok() => part.to_uppercase(),
            "enter" => "Return".into(),
            "backspace" => "BackSpace".into(),
            "escape" => "Escape".into(),
            _ => part.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("+")
}
pub fn matches(key: &gpui::Keystroke, configured: &str) -> bool {
    gpui::Keystroke::parse(configured).is_ok_and(|other| {
        other.modifiers == key.modifiers && other.key.eq_ignore_ascii_case(&key.key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portal_and_window_use_the_same_recorded_combination() {
        assert_eq!(portal_trigger("ctrl-alt-m"), "CTRL+ALT+m");
        assert_eq!(portal_trigger("f8"), "F8");
        assert!(matches(
            &gpui::Keystroke::parse("ctrl-alt-m").unwrap(),
            "ctrl-alt-m"
        ));
        assert!(!matches(
            &gpui::Keystroke::parse("alt-m").unwrap(),
            "ctrl-alt-m"
        ));
        assert!(!matches(
            &gpui::Keystroke::parse("f8").unwrap(),
            "ctrl-alt-m"
        ));
    }
}
