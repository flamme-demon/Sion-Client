use crate::backend::Event;
#[cfg(not(windows))]
use crate::i18n::t;
use crate::sync_ext::LockExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
#[path = "shortcuts_windows.rs"]
mod shortcuts_windows;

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
    if let Some(cancel) = CANCEL.lock_or_recover().take() {
        let _ = cancel.send(());
    }
    #[cfg(windows)]
    shortcuts_windows::stop();
    let _ = events.try_send(Event::ShortcutsActive(generation, false));
    // Isolated previews exercise the foreground handlers only. Never grab
    // the user's real F8/F9 keys or open the compositor's permission dialog.
    if cfg!(test) {
        return;
    }
    if !enabled {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let (cancel, receiver) = tokio::sync::oneshot::channel();
        *CANCEL.lock_or_recover() = Some(cancel);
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
    #[cfg(windows)]
    {
        let _ = runtime;
        if bindings.iter().any(|binding| !binding.is_empty()) {
            shortcuts_windows::spawn(events, generation, bindings);
        } else {
            let _ = events.try_send(Event::ShortcutsActive(generation, true));
        }
    }
    // macOS: still no global shortcut backend.
    #[cfg(all(not(target_os = "linux"), not(windows)))]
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
    // Lancé depuis l'AppImage : l'exécutable est dans un montage temporaire,
    // le lanceur doit viser le fichier AppImage lui-même.
    let executable = match crate::updater::installation() {
        Some(crate::updater::Installation::AppImage(appimage)) => appimage,
        _ => std::env::current_exe()?,
    };
    let executable = executable
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    std::fs::write(
        applications.join("com.sion.gpui.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Sion Client\nExec=\"{executable}\"\nTerminal=false\nCategories=Network;Chat;\n"
        ),
    )?;
    let _ = ashpd::register_host_app("com.sion.gpui".parse()?).await;
    let portal = tokio::select! { result = GlobalShortcuts::new() => result?, _ = &mut cancel => return Ok(()) };
    let session = tokio::select! { result = portal.create_session(Default::default()) => result?, _ = &mut cancel => return Ok(()) };
    let mut activated = std::pin::pin!(portal.receive_activated().await?);
    let mut deactivated = std::pin::pin!(portal.receive_deactivated().await?);
    let triggers = bindings.each_ref().map(|binding| portal_trigger(binding));
    let entries = [
        ("mute", t("gpui.ui.mute_or_unmute_the_microphone")),
        ("deafen", t("gpui.ui.toggle_deafen")),
        ("push", t("gpui.ui.push_to_talk")),
    ];
    let ids: Vec<_> = entries
        .iter()
        .zip(bindings.iter())
        .map(|((action, _), key)| shortcut_id(action, key))
        .collect();
    let shortcuts: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(i, _)| !bindings[*i].is_empty())
        .map(|(i, (_, label))| {
            NewShortcut::new(ids[i].clone(), *label).preferred_trigger(triggers[i].as_str())
        })
        .collect();
    let request = tokio::select! {
        result = portal.bind_shortcuts(&session, &shortcuts, None, Default::default()) => result?,
        _ = &mut cancel => { let _ = session.close().await; return Ok(()); }
    };
    let response = match request.response() {
        Ok(response) => response,
        Err(error) => {
            let _ = session.close().await;
            return Err(error.into());
        }
    };
    let bound: std::collections::HashSet<_> = response
        .shortcuts()
        .iter()
        .map(|shortcut| shortcut.id().to_owned())
        .collect();
    if let Some(id) = ids
        .iter()
        .enumerate()
        .find(|(i, id)| !bindings[*i].is_empty() && !bound.contains(*id))
        .map(|(_, id)| id)
    {
        let _ = session.close().await;
        anyhow::bail!("{}: {id}", t("gpui.shortcutsNotAssigned"));
    }
    events
        .send(Event::ShortcutsActive(generation, true))
        .await?;
    loop {
        let (action, pressed) = tokio::select! {
            signal = activated.next() => { let Some(signal) = signal else { break }; (signal.shortcut_id().to_owned(), true) }
            signal = deactivated.next() => { let Some(signal) = signal else { break }; (signal.shortcut_id().to_owned(), false) }
            _ = &mut cancel => break,
        };
        let Some(index) = ids.iter().position(|id| id == &action) else {
            continue;
        };
        let action = entries[index].0;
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
        if preferences.push_to_talk {
            preferences.push_shortcut.clone()
        } else {
            String::new()
        },
    ]
}
fn shortcut_id(action: &str, key: &str) -> String {
    format!(
        "sion-gpui-{action}-{}",
        key.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            })
            .collect::<String>()
    )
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
/// Système de l'hôte pour lire un raccourci saisi (`Keystroke::parse`
/// n'accepte plus que des chaînes statiques).
pub fn host_os() -> gpui::OperatingSystem {
    if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else {
        gpui::OperatingSystem::Linux
    }
}

/// Raccourci configuré (texte de l'utilisateur), lu pour l'hôte.
pub fn parse(configured: &str) -> Option<gpui::Keystroke> {
    gpui::Keystroke::parse_with_os(configured, host_os()).ok()
}

pub fn matches(key: &gpui::Keystroke, configured: &str) -> bool {
    parse(configured).is_some_and(|other| {
        other.modifiers == key.modifiers && other.key.eq_ignore_ascii_case(&key.key)
    })
}

/// A held combination ends when any required modifier is released, even
/// before the base key produces its key-up event.
pub fn required_modifiers_held(current: gpui::Modifiers, configured: &str) -> bool {
    parse(configured).is_some_and(|key| {
        let needed = key.modifiers;
        (!needed.control || current.control)
            && (!needed.alt || current.alt)
            && (!needed.shift || current.shift)
            && (!needed.platform || current.platform)
            && (!needed.function || current.function)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn releasing_a_required_modifier_ends_push_to_talk() {
        let held = gpui::Keystroke::parse("ctrl-alt-space").unwrap().modifiers;
        assert!(required_modifiers_held(held, "ctrl-alt-space"));
        let released = gpui::Modifiers {
            control: false,
            ..held
        };
        assert!(!required_modifiers_held(released, "ctrl-alt-space"));
        assert!(required_modifiers_held(released, "alt-space"));
        assert!(required_modifiers_held(gpui::Modifiers::default(), "f10"));
    }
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
        assert_ne!(shortcut_id("mute", "f8"), shortcut_id("mute", "ctrl-alt-m"));
        assert_ne!(shortcut_id("mute", "f8"), shortcut_id("deafen", "f8"));
        let mut prefs = crate::config::Preferences::default();
        assert_eq!(bindings(&prefs)[2], "");
        prefs.push_to_talk = true;
        assert_eq!(bindings(&prefs)[2], "f10");
        assert!(!matches(
            &gpui::Keystroke::parse("f8").unwrap(),
            "ctrl-alt-m"
        ));
    }
}
