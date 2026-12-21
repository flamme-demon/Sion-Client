use super::*;

impl SionApp {
    pub(super) fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::i18n::apply(&self.preferences.language);
        for (input, key) in [
            (&self.username, "entry.usernamePlaceholder"),
            (&self.registration_token, "entry.tokenPlaceholder"),
            (&self.login.email, "entry.emailPlaceholder"),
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
        // « Message #salon », ou « Répondre dans le fil de … » dans un fil.
        let placeholder = self.composer_placeholder();
        self.composer
            .update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        self.members_fingerprint = 0;
        self.board_layout_keys = [0; 2];
        window.refresh();
        cx.notify();
    }
}
