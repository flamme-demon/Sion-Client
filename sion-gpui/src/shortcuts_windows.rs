// Global hotkeys on Windows.
//
// Tauri's `src-tauri/src/win_shortcuts.rs` is the reference: hotkeys only
// fire on the thread that registered them, so a dedicated thread owns the
// `RegisterHotKey` calls and runs the message loop; replacement posts
// `WM_QUIT` and the thread unregisters on its way out.
//
// The stored combination is a `gpui::Keystroke` (`ctrl-alt-m`, `f8`,
// `space`), i.e. characters as GPUI reports them, not W3C physical codes.
// Named keys therefore map to fixed virtual keys, while a single character
// goes through `VkKeyScanExW` on the active layout: on AZERTY `m` becomes
// `VK_M` (the key that types `m`), never the US position. GPUI strips the
// Shift modifier for characters that require it (`1` on AZERTY is typed with
// Shift), so the conversion's shift bit is folded back into the registered
// modifiers to bind the same physical key as the window shortcut.
//
// Push-to-talk is a hold: the hotkey press only yields `pressed: true`, then
// the thread polls the key and its required modifiers every 15 ms and emits
// `pressed: false` as soon as one of them is released — same contract as
// `shortcuts::required_modifiers_held` for the in-window path.

use crate::sync_ext::LockExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, HKL, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT,
    VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VkKeyScanExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_HOTKEY, WM_QUIT,
};

use crate::backend::Event;
use crate::i18n::t;

const POLL_INTERVAL: Duration = Duration::from_millis(15);
const KEY_DOWN_MASK: u16 = 0x8000;
/// Serialises `spawn`/`stop`: only one worker may own the hotkey ids.
static LIFECYCLE: Mutex<()> = Mutex::new(());
/// Message-loop thread currently owning the registered hotkeys (0 = none).
static ACTIVE: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct Resolved {
    id: i32,
    modifiers: HOT_KEY_MODIFIERS,
    vk: u32,
    action: String,
    push: bool,
    /// Mute, deafen, talk: a refusal makes everything go through the window
    /// again.
    essential: bool,
}

/// Stop the worker installed by a previous generation. The worker
/// unregisters its hotkeys before exiting; wait briefly so a new generation
/// does not race it and report a bogus `RegisterHotKey` conflict.
pub(crate) fn stop() {
    let _lifecycle = LIFECYCLE.lock_or_recover();
    stop_locked();
}

fn stop_locked() {
    let previous = ACTIVE.swap(0, Ordering::AcqRel);
    if previous == 0 {
        return;
    }
    unsafe {
        let _ = PostThreadMessageW(previous, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    while RUNNING.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(2));
    }
    RUNNING.store(false, Ordering::Release);
}

/// Install a new hotkey set and return the worker thread id (0 when nothing
/// could be installed). Registered combinations are resolved on the calling
/// thread's layout, like the Tauri reference.
pub(crate) fn spawn(
    events: async_channel::Sender<Event>,
    generation: u64,
    bindings: Vec<crate::shortcuts::Binding>,
) -> u32 {
    let _lifecycle = LIFECYCLE.lock_or_recover();
    stop_locked();

    let layout = unsafe { GetKeyboardLayout(0) };
    let mut hotkeys = Vec::new();
    let mut refused = Vec::new();
    for (slot, binding) in bindings.iter().enumerate() {
        match keystroke_to_hotkey(&binding.key, layout) {
            Some((modifiers, vk)) => hotkeys.push(Resolved {
                id: slot as i32 + 1,
                modifiers,
                vk,
                action: binding.action.clone(),
                push: binding.push(),
                essential: binding.essential(),
            }),
            None if binding.essential() => {
                fail(
                    &events,
                    generation,
                    &binding.action,
                    "aucune touche sur la disposition active",
                );
                return 0;
            }
            None => {
                log::warn!(
                    "[Sion][raccourcis] {}: aucune touche sur la disposition active",
                    binding.action
                );
                refused.push(binding.action.clone());
            }
        }
    }

    let (tid_tx, tid_rx) = mpsc::channel::<u32>();
    let spawned = thread::Builder::new()
        .name("sion-global-shortcuts".into())
        .spawn(move || run(events, generation, hotkeys, refused, tid_tx));
    if let Err(error) = spawned {
        log::warn!("[Sion][raccourcis] fil indisponible: {error}");
        return 0;
    }
    tid_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0)
}

fn send(events: &async_channel::Sender<Event>, event: Event) {
    // `send_blocking`, not `try_send`: dropping a push-to-talk release would
    // leave the microphone open, and the channel drains on the GPUI thread.
    let _ = events.send_blocking(event);
}

fn press(events: &async_channel::Sender<Event>, generation: u64, action: &str, pressed: bool) {
    send(
        events,
        Event::Shortcut {
            generation,
            action: action.into(),
            pressed,
        },
    );
}

fn fail(events: &async_channel::Sender<Event>, generation: u64, action: &str, reason: &str) {
    log::warn!("[Sion][raccourcis] {action}: {reason}");
    send(events, Event::ShortcutsActive(generation, false));
    send(
        events,
        Event::Failed {
            id: None,
            message: format!("{}: {action}", t("gpui.shortcutsNotAssigned")),
        },
    );
}

fn run(
    events: async_channel::Sender<Event>,
    generation: u64,
    hotkeys: Vec<Resolved>,
    mut refused: Vec<String>,
    tid_tx: mpsc::Sender<u32>,
) {
    unsafe {
        // Force-create this thread's message queue before publishing its id
        // so a `WM_QUIT` posted by an immediate reconfigure cannot be lost.
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let thread_id = GetCurrentThreadId();
        ACTIVE.store(thread_id, Ordering::Release);
        RUNNING.store(true, Ordering::Release);
        let _ = tid_tx.send(thread_id);

        let mut registered = Vec::new();
        for hotkey in &hotkeys {
            match RegisterHotKey(None, hotkey.id, hotkey.modifiers, hotkey.vk) {
                Ok(()) => {
                    log::info!(
                        "[Sion][raccourcis] {} enregistré (vk=0x{:X})",
                        hotkey.action,
                        hotkey.vk
                    );
                    registered.push(hotkey.id);
                }
                Err(error) if hotkey.essential => {
                    for id in &registered {
                        let _ = UnregisterHotKey(None, *id);
                    }
                    fail(
                        &events,
                        generation,
                        &hotkey.action,
                        &format!("RegisterHotKey: {error}"),
                    );
                    finish(thread_id);
                    return;
                }
                // Sound, meme or toggle taken by another application: the other
                // shortcuts stay active, the line is reported.
                Err(error) => {
                    log::warn!(
                        "[Sion][raccourcis] {} refusé : RegisterHotKey: {error}",
                        hotkey.action
                    );
                    refused.push(hotkey.action.clone());
                }
            }
        }
        send(&events, Event::ShortcutsRefused(generation, refused));
        send(&events, Event::ShortcutsActive(generation, true));

        let push = hotkeys.iter().find(|hotkey| hotkey.push).cloned();
        let mut pushed = false;
        let mut checked = Instant::now();
        loop {
            // While the push-to-talk key is held, poll instead of blocking so
            // the release is reported even when no further message arrives.
            let available = if pushed {
                PeekMessageW(&mut message, None, 0, 0, PM_REMOVE)
            } else {
                GetMessageW(&mut message, None, 0, 0)
            }
            .as_bool();
            if available {
                if message.message == WM_QUIT {
                    break;
                }
                if message.message == WM_HOTKEY {
                    let id = message.wParam.0 as i32;
                    if let Some(hotkey) = hotkeys
                        .iter()
                        .find(|hotkey| hotkey.id == id && registered.contains(&id))
                    {
                        if !hotkey.push {
                            press(&events, generation, &hotkey.action, true);
                        } else if !pushed {
                            pushed = true;
                            checked = Instant::now();
                            press(&events, generation, &hotkey.action, true);
                        }
                    }
                } else {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            } else if pushed {
                thread::sleep(POLL_INTERVAL);
            } else {
                // GetMessageW returned 0: WM_QUIT (or a message-loop error).
                break;
            }

            if pushed && checked.elapsed() >= POLL_INTERVAL {
                checked = Instant::now();
                if let Some(hotkey) = push.as_ref() {
                    if !combination_held(hotkey.vk, hotkey.modifiers) {
                        press(&events, generation, &hotkey.action, false);
                        pushed = false;
                    }
                }
            }
        }

        for id in registered {
            let _ = UnregisterHotKey(None, id);
        }
        finish(thread_id);
    }
}

fn finish(thread_id: u32) {
    let _ = ACTIVE.compare_exchange(thread_id, 0, Ordering::AcqRel, Ordering::Acquire);
    RUNNING.store(false, Ordering::Release);
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16) & KEY_DOWN_MASK != 0 }
}

fn modifier_down(left: VIRTUAL_KEY, right: VIRTUAL_KEY, generic: VIRTUAL_KEY) -> bool {
    key_down(left.0 as i32) || key_down(right.0 as i32) || key_down(generic.0 as i32)
}

/// Whether the hotkey's key and every required modifier are still held —
/// the global counterpart of `shortcuts::required_modifiers_held`.
fn combination_held(vk: u32, modifiers: HOT_KEY_MODIFIERS) -> bool {
    if !key_down(vk as i32) {
        return false;
    }
    if modifiers.contains(MOD_CONTROL) && !modifier_down(VK_LCONTROL, VK_RCONTROL, VK_CONTROL) {
        return false;
    }
    if modifiers.contains(MOD_SHIFT) && !modifier_down(VK_LSHIFT, VK_RSHIFT, VK_SHIFT) {
        return false;
    }
    if modifiers.contains(MOD_ALT) && !modifier_down(VK_LMENU, VK_RMENU, VK_MENU) {
        return false;
    }
    if modifiers.contains(MOD_WIN) && !(key_down(VK_LWIN.0 as i32) || key_down(VK_RWIN.0 as i32)) {
        return false;
    }
    true
}

/// `gpui::Keystroke` text (`ctrl-alt-m`, `f8`, `space`) → modifiers and
/// virtual key for the given keyboard layout.
pub(crate) fn keystroke_to_hotkey(spec: &str, layout: HKL) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    if spec.is_empty() {
        return None;
    }
    let keystroke = crate::shortcuts::parse(spec)?;
    if keystroke.key.is_empty() {
        return None;
    }
    let mut modifiers = HOT_KEY_MODIFIERS(0);
    if keystroke.modifiers.control {
        modifiers |= MOD_CONTROL;
    }
    if keystroke.modifiers.alt {
        modifiers |= MOD_ALT;
    }
    if keystroke.modifiers.shift {
        modifiers |= MOD_SHIFT;
    }
    if keystroke.modifiers.platform {
        modifiers |= MOD_WIN;
    }
    let (vk, shift) = match fixed_vk(&keystroke.key) {
        Some(vk) => (vk, false),
        None => character_vk(&keystroke.key, layout)?,
    };
    if shift {
        // GPUI reports the character printed on the key and clears Shift for
        // shifted characters (AZERTY `1`, `²`…): bind the same physical key.
        modifiers |= MOD_SHIFT;
    }
    Some((modifiers | MOD_NOREPEAT, vk))
}

/// Layout-independent virtual keys, named as GPUI's Windows backend names
/// them (`up`, `left`, `pageup`, `f8`…).
fn fixed_vk(key: &str) -> Option<u32> {
    let vk = match key {
        "space" => VK_SPACE.0 as u32,
        "enter" => VK_RETURN.0 as u32,
        "escape" => VK_ESCAPE.0 as u32,
        "tab" => VK_TAB.0 as u32,
        "backspace" => VK_BACK.0 as u32,
        "insert" => VK_INSERT.0 as u32,
        "delete" => VK_DELETE.0 as u32,
        "home" => VK_HOME.0 as u32,
        "end" => VK_END.0 as u32,
        "pageup" => VK_PRIOR.0 as u32,
        "pagedown" => VK_NEXT.0 as u32,
        "up" => VK_UP.0 as u32,
        "down" => VK_DOWN.0 as u32,
        "left" => VK_LEFT.0 as u32,
        "right" => VK_RIGHT.0 as u32,
        _ if key.len() > 1 && key.starts_with('f') => {
            let number: u32 = key[1..].parse().ok()?;
            if !(1..=24).contains(&number) {
                return None;
            }
            0x70 + number - 1
        }
        _ => return None,
    };
    Some(vk)
}

/// Character → virtual key of the layout, plus whether Shift is required to
/// type it there.
fn character_vk(key: &str, layout: HKL) -> Option<(u32, bool)> {
    let mut chars = key.chars();
    let character = chars.next()?;
    if chars.next().is_some() || u32::from(character) > 0xFFFF {
        return None;
    }
    let scan = unsafe { VkKeyScanExW(character as u16, layout) };
    if scan == -1 {
        return None;
    }
    let vk = (scan as u32) & 0xFF;
    if vk == 0xFF {
        return None;
    }
    Some((vk, (scan as u32) & 0x0100 != 0))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F8, VK_F24};

    fn layout() -> HKL {
        unsafe { GetKeyboardLayout(0) }
    }

    #[test]
    fn named_keys_map_to_fixed_vk() {
        assert_eq!(
            keystroke_to_hotkey("f8", layout()).unwrap().1,
            VK_F8.0 as u32
        );
        assert_eq!(
            keystroke_to_hotkey("space", layout()).unwrap().1,
            VK_SPACE.0 as u32
        );
        assert_eq!(
            keystroke_to_hotkey("f24", layout()).unwrap().1,
            VK_F24.0 as u32
        );
    }

    #[test]
    fn modifiers_include_norepeat() {
        let (modifiers, _) = keystroke_to_hotkey("ctrl-alt-m", layout()).unwrap();
        assert_eq!(modifiers, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT);
    }

    #[test]
    fn letter_follows_layout() {
        let expected = unsafe { VkKeyScanExW('a' as u16, layout()) } as u32 & 0xFF;
        assert_eq!(keystroke_to_hotkey("a", layout()).unwrap().1, expected);
    }

    #[test]
    fn invalid_spec_is_none() {
        assert!(keystroke_to_hotkey("", layout()).is_none());
        assert!(keystroke_to_hotkey("ctrl-", layout()).is_none());
    }
}
