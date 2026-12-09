use crate::backend::Event;
use crate::i18n::t;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::sync::Arc;

pub fn should_notify(mode: &str, direct: bool, mention: bool, reply: bool, voice: bool) -> bool {
    match mode {
        "all" => direct || mention || reply || voice,
        "mentions" => direct || mention || reply,
        "minimal" => direct,
        _ => false,
    }
}

/// Le robot d'administration de Continuwuity, reconnu à sa partie locale
/// exacte : `@conduit:`, `@conduwuit:` ou `@continuwuity:`. Le client Tauri
/// filtre l'expéditeur (`isAdminBot`, `senderId.includes("conduit")`) en plus
/// de la salle, parce que deux salles peuvent contenir le robot — la salle
/// d'administration et le MP avec lui — et que l'élection n'en désigne qu'une.
pub fn is_admin_bot(user: &str) -> bool {
    let local = user
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        local.as_str(),
        "@conduit" | "@conduwuit" | "@continuwuity"
    )
}

/// Ce qu'on sait du message à annoncer : le salon d'administration élu par le
/// cœur et la présence du robot dans la salle, comme `isAdminRoomNotif` côté
/// Tauri (`botDansLaSalle || roomId === findAdminRoom()`).
#[derive(Clone, Copy)]
pub struct MessageContext<'a> {
    pub room: &'a str,
    pub admin_room: Option<&'a str>,
    pub bot_present: bool,
    pub sender: &'a str,
    /// Salon de session de transcription : jamais annoncé ni sonné.
    pub transcript: bool,
}

impl MessageContext<'_> {
    /// Salon d'administration, salle où répond le robot, message du robot ou
    /// salon de transcription : rien à annoncer.
    pub fn excluded(&self) -> bool {
        self.admin_room == Some(self.room)
            || self.bot_present
            || self.transcript
            || is_admin_bot(self.sender)
    }
}

/// Son de message : même exclusion que l'alerte, sans le réglage de
/// notification (Tauri ne sonne pas non plus dans le salon d'administration).
pub fn should_cue(context: MessageContext<'_>) -> bool {
    !context.excluded()
}

/// Notification système : l'exclusion du salon d'administration d'abord, puis
/// le réglage (MP, mentions, réponses, salon vocal).
pub fn should_alert(
    context: MessageContext<'_>,
    mode: &str,
    direct: bool,
    mention: bool,
    reply: bool,
    voice: bool,
) -> bool {
    !context.excluded() && should_notify(mode, direct, mention, reply, voice)
}

/// Message visé par une notification. Ses champs ne sont relus que par le
/// service Linux (clic, réponse) : ailleurs, `Service::show` refuse.
#[derive(Clone)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct Target {
    pub user: String,
    pub room: String,
    pub event: String,
}

#[derive(Default)]
pub struct Service {
    #[cfg(target_os = "linux")]
    inner: tokio::sync::OnceCell<Arc<linux::Inner>>,
}

impl Service {
    /// Notifications du bureau disponibles ici (Linux seulement pour
    /// l'instant) : une annonce qui ne peut pas s'afficher n'est pas faite.
    pub const SUPPORTED: bool = cfg!(target_os = "linux");

    #[cfg(target_os = "linux")]
    pub async fn show(
        &self,
        directory: &Path,
        events: async_channel::Sender<Event>,
        title: &str,
        body: &str,
        target: Target,
    ) -> anyhow::Result<()> {
        let inner = self
            .inner
            .get_or_try_init(|| linux::connect(directory, events))
            .await?;
        inner.show(title, body, target).await?;
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    pub async fn show(
        &self,
        _directory: &Path,
        _events: async_channel::Sender<Event>,
        _title: &str,
        _body: &str,
        _target: Target,
    ) -> anyhow::Result<()> {
        anyhow::bail!(t(
            "gpui.ui.system_notifications_are_unavailable_on_this_platform"
        ))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::sync_ext::LockExt;
    use futures_util::StreamExt;
    use std::{
        collections::{HashMap, VecDeque},
        sync::Mutex,
    };
    use zbus::zvariant::Value;

    #[zbus::proxy(
        interface = "org.freedesktop.Notifications",
        default_service = "org.freedesktop.Notifications",
        default_path = "/org/freedesktop/Notifications"
    )]
    trait Notifications {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            app: &str,
            replaces: u32,
            icon: &str,
            title: &str,
            body: &str,
            actions: &[&str],
            hints: HashMap<&str, Value<'_>>,
            timeout: i32,
        ) -> zbus::Result<u32>;
        fn get_capabilities(&self) -> zbus::Result<Vec<String>>;
        #[zbus(signal)]
        fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;
        #[zbus(signal)]
        fn notification_replied(&self, id: u32, text: String) -> zbus::Result<()>;
    }

    pub struct Inner {
        proxy: NotificationsProxy<'static>,
        icon: String,
        reply: bool,
        targets: Mutex<(HashMap<u32, Target>, VecDeque<u32>)>,
    }

    pub async fn connect(
        directory: &Path,
        events: async_channel::Sender<Event>,
    ) -> anyhow::Result<Arc<Inner>> {
        let connection = zbus::Connection::session().await?;
        let proxy = NotificationsProxy::new(&connection).await?;
        let reply = proxy
            .get_capabilities()
            .await
            .unwrap_or_default()
            .iter()
            .any(|capability| capability == "inline-reply");
        let icon = directory.join("cache/notification.png");
        if !icon.exists() {
            crate::config::private_write(
                &icon,
                include_bytes!("../../src-tauri/icons/128x128.png"),
            )?;
        }
        let inner = Arc::new(Inner {
            proxy,
            icon: icon.to_string_lossy().into(),
            reply,
            targets: Mutex::new((HashMap::new(), VecDeque::new())),
        });
        let weak = Arc::downgrade(&inner);
        let mut actions = inner.proxy.receive_action_invoked().await?;
        let mut replies = inner.proxy.receive_notification_replied().await?;
        tokio::spawn(async move {
            loop {
                let (id, text) = tokio::select! {
                    action = actions.next() => {
                        let Some(action) = action else { break };
                        let Ok(args) = action.args() else { continue };
                        if !matches!(args.action_key.as_str(), "default" | "open" | "inline-reply") { continue; }
                        (args.id, None)
                    }
                    reply = replies.next() => {
                        let Some(reply) = reply else { break };
                        let Ok(args) = reply.args() else { continue };
                        (args.id, Some(args.text.to_owned()))
                    }
                    _ = events.closed() => break,
                };
                let Some(inner) = weak.upgrade() else { break };
                let target = inner.targets.lock_or_recover().0.get(&id).cloned();
                if let Some(target) = target {
                    if events
                        .send(Event::Notification {
                            target,
                            reply: text,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });
        Ok(inner)
    }

    impl Inner {
        pub async fn show(&self, title: &str, body: &str, target: Target) -> anyhow::Result<()> {
            let mut actions = vec!["default", t("download.open")];
            let mut hints = HashMap::from([
                ("desktop-entry", Value::from("com.sion.gpui")),
                ("category", Value::from("im.received")),
            ]);
            if self.reply {
                actions.extend(["inline-reply", t("chat.reply")]);
                hints.insert(
                    "x-kde-reply-placeholder-text",
                    Value::from(t("gpui.ui.your_reply")),
                );
                hints.insert("x-kde-reply-submit-button-text", Value::from("Envoyer"));
            }
            let escaped = body
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let id = self
                .proxy
                .notify(
                    "Sion Client",
                    0,
                    &self.icon,
                    title,
                    &escaped,
                    &actions,
                    hints,
                    -1,
                )
                .await?;
            let mut targets = self.targets.lock_or_recover();
            if targets.0.insert(id, target).is_none() {
                targets.1.push_back(id);
            }
            while targets.1.len() > 500 {
                if let Some(old) = targets.1.pop_front() {
                    targets.0.remove(&old);
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_room_traffic_does_not_notify_but_direct_messages_do() {
        for mode in ["all", "mentions", "minimal"] {
            assert!(!should_notify(mode, false, false, false, false));
            assert!(should_notify(mode, true, false, false, false));
        }
        assert!(should_notify("mentions", false, false, true, false));
        assert!(!should_notify("minimal", false, true, false, true));
        assert!(should_notify("all", false, false, false, true));
        assert!(!should_notify("off", true, true, true, true));
    }

    fn context<'a>(room: &'a str, admin: Option<&'a str>, bot: bool, sender: &'a str) -> MessageContext<'a> {
        MessageContext {
            room,
            admin_room: admin,
            bot_present: bot,
            sender,
            transcript: false,
        }
    }

    #[test]
    fn a_transcript_session_room_never_notifies_nor_cues() {
        let transcript = MessageContext {
            transcript: true,
            ..context("!session:sion.test", None, false, "@alice:sion.test")
        };
        assert!(transcript.excluded());
        assert!(!should_cue(transcript));
        assert!(!should_alert(transcript, "all", true, true, true, true));
        // Salon ordinaire : inchangé.
        let ordinaire = context("!general:sion.test", None, false, "@alice:sion.test");
        assert!(!ordinaire.excluded());
        assert!(should_cue(ordinaire));
    }

    /// Les robots sont reconnus à leur partie locale, jamais à un fragment de
    /// l'identifiant : `@conduitfan:` n'est pas le robot du serveur.
    #[test]
    fn admin_bots_are_recognised_by_their_exact_local_part() {
        for bot in [
            "@conduit:sion.test",
            "@conduwuit:sion.test",
            "@continuwuity:matrix.example",
            "@Conduit:SION.TEST",
        ] {
            assert!(is_admin_bot(bot), "{bot}");
        }
        for human in [
            "@camille:sion.test",
            "@conduitfan:sion.test",
            "@monconduit:sion.test",
            "conduit",
            "",
        ] {
            assert!(!is_admin_bot(human), "{human}");
        }
    }

    /// Reprise exacte de Tauri : ni notification ni son dans le salon
    /// d'administration, dans une salle où répond le robot, ni pour un message
    /// du robot — même en mode « tout » et même pour un MP.
    #[test]
    fn the_admin_room_and_the_bot_never_alert_or_ring() {
        let admin_room = context("!admin", Some("!admin"), true, "@greg:sion.test");
        assert!(!should_alert(admin_room, "all", true, true, true, true));
        assert!(!should_cue(admin_room));

        // Le MP avec le robot : l'élection ne désigne que la salle admin, mais
        // l'expéditeur suffit à faire taire l'alerte.
        let bot_sender = context("!mp-robot", Some("!admin"), false, "@conduit:sion.test");
        assert!(!should_alert(bot_sender, "all", true, true, true, true));
        assert!(!should_cue(bot_sender));

        // Une salle où le robot répond aux commandes : même un humain n'y
        // déclenche rien.
        let bot_room = context("!mp-robot", Some("!admin"), true, "@camille:sion.test");
        assert!(!should_alert(bot_room, "all", true, true, true, true));
        assert!(!should_cue(bot_room));

        // Un salon ordinaire garde le réglage : le son passe, l'alerte suit le
        // mode.
        let normal = context("!general", Some("!admin"), false, "@camille:sion.test");
        assert!(should_cue(normal));
        assert!(!should_alert(normal, "all", false, false, false, false));
        assert!(should_alert(normal, "all", true, false, false, false));
        assert!(should_alert(normal, "mentions", false, true, false, false));
        assert!(!should_alert(normal, "off", true, true, true, true));
    }
}
