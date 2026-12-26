use crate::backend::Event;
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

/// Voice actions: when the system refuses one, everything goes through the
/// window again (`ShortcutsActive(false)`). The refused sounds, memes and board
/// toggles are only reported (`ShortcutsRefused`).
pub const VOICE_ACTIONS: [&str; 3] = ["mute", "deafen", "push"];
pub const TOGGLE_SOUNDBOARD: &str = "board-toggle-sound";
pub const TOGGLE_MEMEBOARD: &str = "board-toggle-meme";
const SOUND_PREFIX: &str = "board-sound:";
const MEME_PREFIX: &str = "board-meme:";

/// A shortcut to register: action returned by `Event::Shortcut`, name shown by
/// the desktop (portal), `gpui::Keystroke` combination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub action: String,
    pub label: String,
    pub key: String,
}

impl Binding {
    pub fn essential(&self) -> bool {
        VOICE_ACTIONS.contains(&self.action.as_str())
    }
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn push(&self) -> bool {
        self.action == "push"
    }
}

/// Action of a sound or meme shortcut.
pub fn board_action(meme: bool, id: &str) -> String {
    format!("{}{id}", if meme { MEME_PREFIX } else { SOUND_PREFIX })
}

/// Sound (`false`) or meme (`true`) targeted by an action, with its identifier.
pub fn board_target(action: &str) -> Option<(bool, &str)> {
    action
        .strip_prefix(SOUND_PREFIX)
        .map(|id| (false, id))
        .or_else(|| action.strip_prefix(MEME_PREFIX).map(|id| (true, id)))
}

pub fn configure(
    runtime: &Arc<crate::runtime::Runtime>,
    events: async_channel::Sender<Event>,
    enabled: bool,
    bindings: Vec<Binding>,
) {
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    if let Some(cancel) = CANCEL.lock_or_recover().take() {
        let _ = cancel.send(());
    }
    #[cfg(windows)]
    shortcuts_windows::stop();
    let _ = events.try_send(Event::ShortcutsActive(generation, false));
    let _ = events.try_send(Event::ShortcutsRefused(generation, Vec::new()));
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
        if !bindings.is_empty() {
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
    bindings: Vec<Binding>,
) -> anyhow::Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    // The portal identifies Sion by its launcher (deep_links.rs), which also
    // declares the `matrix:` and `sion:` links.
    crate::deep_links::register_desktop_entry()?;
    let _ = ashpd::register_host_app("com.sion.gpui".parse()?).await;
    let portal = tokio::select! { result = GlobalShortcuts::new() => result?, _ = &mut cancel => return Ok(()) };
    let session = tokio::select! { result = portal.create_session(Default::default()) => result?, _ = &mut cancel => return Ok(()) };
    let mut activated = std::pin::pin!(portal.receive_activated().await?);
    let mut deactivated = std::pin::pin!(portal.receive_deactivated().await?);
    let ids: Vec<_> = bindings
        .iter()
        .map(|binding| shortcut_id(&binding.action, &binding.key))
        .collect();
    let triggers: Vec<_> = bindings
        .iter()
        .map(|binding| portal_trigger(&binding.key))
        .collect();
    let shortcuts: Vec<_> = bindings
        .iter()
        .enumerate()
        .map(|(i, binding)| {
            NewShortcut::new(ids[i].clone(), binding.label.as_str())
                .preferred_trigger(triggers[i].as_str())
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
        .zip(&bindings)
        .find(|(id, binding)| binding.essential() && !bound.contains(*id))
        .map(|(id, _)| id)
    {
        let _ = session.close().await;
        anyhow::bail!("{}: {id}", t("gpui.shortcutsNotAssigned"));
    }
    let refused: Vec<String> = ids
        .iter()
        .zip(&bindings)
        .filter(|(id, _)| !bound.contains(*id))
        .map(|(_, binding)| binding.action.clone())
        .collect();
    events
        .send(Event::ShortcutsRefused(generation, refused))
        .await?;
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
        if events
            .send(Event::Shortcut {
                generation,
                action: bindings[index].action.clone(),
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

/// Everything to register, in order: voice, board toggles, then sounds and
/// memes. An empty combination is never registered.
pub fn bindings(preferences: &crate::config::Preferences) -> Vec<Binding> {
    let mut list = Vec::new();
    let mut add = |action: String, label: String, key: &str| {
        if !key.is_empty() {
            list.push(Binding {
                action,
                label,
                key: key.to_owned(),
            });
        }
    };
    add(
        "mute".into(),
        t("gpui.ui.mute_or_unmute_the_microphone").into(),
        &preferences.mute_shortcut,
    );
    add(
        "deafen".into(),
        t("gpui.ui.toggle_deafen").into(),
        &preferences.deafen_shortcut,
    );
    if preferences.push_to_talk {
        add(
            "push".into(),
            t("gpui.ui.push_to_talk").into(),
            &preferences.push_shortcut,
        );
    }
    add(
        TOGGLE_SOUNDBOARD.into(),
        t("gpui.boardShortcuts.toggleSoundboard").into(),
        &preferences.soundboard_shortcut,
    );
    add(
        TOGGLE_MEMEBOARD.into(),
        t("memeboard.disable").into(),
        &preferences.memeboard_shortcut,
    );
    for entry in &preferences.board_shortcuts {
        let name = if entry.label.trim().is_empty() {
            t(if entry.meme {
                "gpui.boardShortcuts.unnamedMeme"
            } else {
                "gpui.boardShortcuts.unnamedSound"
            })
            .to_owned()
        } else {
            entry.label.clone()
        };
        add(
            board_action(entry.meme, &entry.id),
            crate::i18n::args(
                if entry.meme {
                    "gpui.boardShortcuts.playMeme"
                } else {
                    "gpui.boardShortcuts.playSound"
                },
                &[("name", name)],
            ),
            &entry.key,
        );
    }
    list
}

/// Combination usable as a global shortcut: Ctrl, Alt or Super, or a function
/// key alone. A plain key would block typing.
pub fn global_combo(key: &gpui::Keystroke) -> bool {
    key.modifiers.control
        || key.modifiers.alt
        || key.modifiers.platform
        || key.key.starts_with('f') && key.key[1..].parse::<u8>().is_ok()
}

/// Readable combination (`Ctrl+Shift+B`, `F6`), for the cards and the Settings.
pub fn display(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    key.split('-')
        .map(|part| match part {
            "ctrl" | "control" => "Ctrl".to_owned(),
            "alt" => "Alt".to_owned(),
            "shift" => t("gpui.boardShortcuts.shift").to_owned(),
            "super" | "cmd" | "win" | "platform" => {
                if cfg!(windows) { "Win".to_owned() } else { "Super".to_owned() }
            }
            "space" => t("gpui.boardShortcuts.space").to_owned(),
            "" => "-".to_owned(),
            _ if part.starts_with('f') && part[1..].parse::<u8>().is_ok() => part.to_uppercase(),
            _ => {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().chain(chars).collect(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(any(test, target_os = "linux"))]
fn shortcut_id(action: &str, key: &str) -> String {
    // Sounds and memes: the event identifier (`$…`, sometimes `:server`) is
    // reduced to characters that are safe for the configuration of the desktop.
    // `mute`, `deafen` and `push` keep their earlier identifier.
    let action: String = action
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect();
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
#[cfg(any(test, target_os = "linux"))]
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
/// System of the host to read a typed shortcut (`Keystroke::parse` only accepts
/// static strings now).
pub fn host_os() -> gpui::OperatingSystem {
    if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else {
        gpui::OperatingSystem::Linux
    }
}

/// Configured shortcut (text of the user), read for the host.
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
    fn boards_toggles_and_entries_follow_the_voice_actions() {
        let mut prefs = crate::config::Preferences::default();
        prefs.soundboard_shortcut = "ctrl-f7".into();
        prefs.board_shortcuts = vec![
            crate::config::BoardShortcut {
                id: "$son:sion.test".into(),
                meme: false,
                key: "ctrl-1".into(),
                label: "Bravo".into(),
            },
            crate::config::BoardShortcut {
                id: "$meme:sion.test".into(),
                meme: true,
                key: String::new(),
                label: "Vide".into(),
            },
        ];
        let list = bindings(&prefs);
        let actions: Vec<_> = list.iter().map(|binding| binding.action.as_str()).collect();
        assert_eq!(
            actions,
            ["mute", "deafen", TOGGLE_SOUNDBOARD, "board-sound:$son:sion.test"]
        );
        assert!(list[0].essential() && !list[2].essential() && !list[3].essential());
        assert_eq!(board_target(&list[3].action), Some((false, "$son:sion.test")));
        assert_eq!(board_target(&board_action(true, "$m")), Some((true, "$m")));
        assert_eq!(board_target("mute"), None);
        // Two sounds on the same key do not exist, nor do two keys for the same
        // sound: the portal identifier stays unique.
        assert_ne!(
            shortcut_id(&board_action(false, "$a"), "ctrl-1"),
            shortcut_id(&board_action(false, "$b"), "ctrl-2")
        );
    }

    #[test]
    fn combinations_read_like_keys() {
        assert_eq!(display("f6"), "F6");
        assert_eq!(display("ctrl-2"), "Ctrl+2");
        assert_eq!(display("alt-shift-t").split('+').count(), 3);
        assert_eq!(display(""), "");
        assert!(global_combo(&gpui::Keystroke::parse("ctrl-2").unwrap()));
        assert!(global_combo(&gpui::Keystroke::parse("f6").unwrap()));
        assert!(!global_combo(&gpui::Keystroke::parse("a").unwrap()));
        assert!(!global_combo(&gpui::Keystroke::parse("shift-a").unwrap()));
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
        assert_eq!(shortcut_id("mute", "f8"), "sion-gpui-mute-f8");
        assert_eq!(
            shortcut_id(&board_action(false, "$Ab_c-9:sion.test"), "ctrl-1"),
            "sion-gpui-board-sound--Ab_c-9-sion.test-ctrl-1"
        );
        let mut prefs = crate::config::Preferences::default();
        let push = |prefs: &crate::config::Preferences| {
            bindings(prefs)
                .into_iter()
                .find(|binding| binding.action == "push")
                .map(|binding| binding.key)
        };
        assert_eq!(push(&prefs), None);
        prefs.push_to_talk = true;
        assert_eq!(push(&prefs).as_deref(), Some("f10"));
        assert!(!matches(
            &gpui::Keystroke::parse("f8").unwrap(),
            "ctrl-alt-m"
        ));
    }
}
