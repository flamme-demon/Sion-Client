use crate::backend::Event;
use crate::i18n::t;
use std::{path::Path, sync::Arc};

pub fn should_notify(mode: &str, direct: bool, mention: bool, reply: bool, voice: bool) -> bool {
    match mode {
        "all" => direct || mention || reply || voice,
        "mentions" => direct || mention || reply,
        "minimal" => direct,
        _ => false,
    }
}

#[derive(Clone)]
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
    pub async fn show(
        &self,
        directory: &Path,
        events: async_channel::Sender<Event>,
        title: &str,
        body: &str,
        target: Target,
    ) -> anyhow::Result<()> {
        #[cfg(target_os = "linux")]
        {
            let inner = self
                .inner
                .get_or_try_init(|| linux::connect(directory, events))
                .await?;
            inner.show(title, body, target).await?;
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (directory, events, title, body, target);
            anyhow::bail!(t(
                "gpui.ui.system_notifications_are_unavailable_on_this_platform"
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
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
                let target = inner
                    .targets
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .0
                    .get(&id)
                    .cloned();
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
                    "Sion GPUI",
                    0,
                    &self.icon,
                    title,
                    &escaped,
                    &actions,
                    hints,
                    -1,
                )
                .await?;
            let mut targets = self
                .targets
                .lock()
                .unwrap_or_else(|error| error.into_inner());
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
}
