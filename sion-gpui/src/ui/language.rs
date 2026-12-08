use super::*;

impl SionApp {
    pub(super) fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::i18n::apply(&self.preferences.language);
        for (input, key) in [
            (&self.username, "auth.username"),
            (&self.password, "auth.password"),
            (&self.registration_token, "gpui.login.tokenPlaceholder"),
            (&self.login.display_name, "gpui.login.displayNamePlaceholder"),
            (&self.login.confirm, "gpui.login.confirmPlaceholder"),
            (&self.search, "spaces.searchRooms"),
            (&self.space_search, "spaces.searchRoomsPlaceholder"),
            (&self.member_search, "members.search"),
            (&self.board_search[0], "soundboard.searchPlaceholder"),
            (&self.board_search[1], "gpui.searchMeme"),
            (&self.emoji_search, "chat.searchEmoji"),
            (&self.gif_search, "chat.searchGif"),
        ] {
            input.update(cx, |input, cx| input.set_placeholder(t(key), window, cx));
        }
        let channel = self
            .active_room()
            .map(|room| room.name.clone())
            .unwrap_or_default();
        self.composer.update(cx, |input, cx| {
            input.set_placeholder(
                t_args("chat.placeholder", &[("channel", channel)]),
                window,
                cx,
            )
        });
        self.thread_composer.update(cx, |input, cx| {
            input.set_placeholder(t("gpui.threads.composerPlaceholder"), window, cx)
        });
        self.members_fingerprint = 0;
        self.board_layout_keys = [0; 2];
        window.refresh();
        cx.notify();
    }
}
