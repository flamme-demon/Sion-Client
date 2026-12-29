//! Settings window: navigation on the left (14 sections in 4 groups, with a
//! search), content of the section on the right.
//!
//! Each section relies on an existing `Page`, which carries the loading of its
//! data (`open_page`): going from one section to another of the same page
//! reloads nothing.

use super::*;
use super::advanced_settings::AdvancedPart;
use super::appearance::AppearancePart;
use super::settings_parity::ChatPart;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SettingsSection {
    Appearance,
    Layout,
    Language,
    Audio,
    Camera,
    ScreenShare,
    Shortcuts,
    Notifications,
    Links,
    Transcription,
    Updates,
    Tools,
    Diagnostic,
    Storage,
}

use SettingsSection as S;

/// Groups of the navigation, in display order.
pub(super) const SETTINGS_GROUPS: [(&str, &[SettingsSection]); 4] = [
    ("gpui.settingsWindow.groups.display", &[S::Appearance, S::Layout, S::Language]),
    (
        "gpui.settingsWindow.groups.voice",
        &[S::Audio, S::Camera, S::ScreenShare, S::Shortcuts],
    ),
    (
        "gpui.settingsWindow.groups.messages",
        &[S::Notifications, S::Links, S::Transcription],
    ),
    (
        "gpui.settingsWindow.groups.app",
        &[S::Updates, S::Tools, S::Diagnostic, S::Storage],
    ),
];

impl SettingsSection {
    pub(super) fn id(self) -> &'static str {
        match self {
            S::Appearance => "appearance",
            S::Layout => "layout",
            S::Language => "language",
            S::Audio => "audio",
            S::Camera => "camera",
            S::ScreenShare => "share",
            S::Shortcuts => "shortcuts",
            S::Notifications => "notifications",
            S::Links => "links",
            S::Transcription => "transcription",
            S::Updates => "updates",
            S::Tools => "tools",
            S::Diagnostic => "diagnostic",
            S::Storage => "storage",
        }
    }

    fn title_key(self) -> &'static str {
        match self {
            S::Appearance => "settings.appearance",
            S::Layout => "gpui.settingsWindow.sections.layout",
            S::Language => "gpui.settingsWindow.sections.language",
            S::Audio => "common.audio",
            S::Camera => "camera.device",
            S::ScreenShare => "gpui.settingsWindow.sections.share",
            S::Shortcuts => "gpui.settingsWindow.sections.shortcuts",
            S::Notifications => "gpui.settingsWindow.sections.notifications",
            S::Links => "gpui.settingsWindow.sections.links",
            S::Transcription => "gpui.settingsWindow.sections.transcription",
            S::Updates => "update.title",
            S::Tools => "gpui.settingsWindow.sections.tools",
            S::Diagnostic => "gpui.settingsWindow.sections.diagnostic",
            S::Storage => "gpui.settingsWindow.sections.storage",
        }
    }

    pub(super) fn title(self) -> &'static str {
        t(self.title_key())
    }

    fn icon(self) -> IconName {
        match self {
            S::Appearance => IconName::Palette,
            S::Layout => IconName::Layout,
            S::Language => IconName::Globe,
            S::Audio => IconName::Headphone,
            S::Camera => IconName::Video,
            S::ScreenShare => IconName::Monitor,
            S::Shortcuts => IconName::Keyboard,
            S::Notifications => IconName::Bell,
            S::Links => IconName::Link,
            S::Transcription => IconName::Captions,
            S::Updates => IconName::RefreshCw,
            S::Tools => IconName::Package,
            S::Diagnostic => IconName::Activity,
            S::Storage => IconName::HardDrive,
        }
    }

    /// Page that loads the data of the section.
    pub(super) fn page(self) -> Page {
        match self {
            S::Appearance | S::Layout | S::Language => Page::Appearance,
            S::Audio => Page::Audio,
            S::Camera => Page::Camera,
            S::Shortcuts => Page::Shortcuts,
            S::ScreenShare | S::Notifications | S::Links | S::Transcription => Page::ChatSettings,
            S::Updates | S::Tools | S::Diagnostic | S::Storage => Page::About,
        }
    }

    /// Section opened by a page called from outside (cog, microphone menu,
    /// "Manage the models"…).
    pub(super) fn from_page(page: &Page) -> Self {
        match page {
            Page::Audio => S::Audio,
            Page::Camera => S::Camera,
            Page::Shortcuts => S::Shortcuts,
            Page::ChatSettings => S::Notifications,
            Page::About => S::Updates,
            Page::Models => S::Tools,
            #[cfg(debug_assertions)]
            Page::Notifications => S::Notifications,
            _ => S::Appearance,
        }
    }

    /// True when the section shows for this page: its data page, or a sub-page
    /// that it opens (the management of the models for Tools).
    pub(super) fn shows(self, page: &Page) -> bool {
        if self.page() == *page {
            return true;
        }
        #[cfg(debug_assertions)]
        if self == S::Notifications && *page == Page::Notifications {
            return true;
        }
        self == S::Tools && *page == Page::Models
    }

    /// Labels of the settings of the section, for the search.
    fn keywords(self) -> &'static [&'static str] {
        match self {
            S::Appearance => &[
                "settings.appearance",
                "settings.accent",
                "settings.themeImport",
                "settings.themeExport",
                "layout.backgrounds",
                "layout.bgOpacity",
                "layout.bgPosition",
                "common.text",
                "gpui.fontSize",
            ],
            S::Layout => &[
                "gpui.dispositionMenuState",
                "gpui.dispositionMenuSide",
                "gpui.dispositionSpacesBar",
                "gpui.dispositionModules",
                "gpui.dispositionPanelSizes",
                "gpui.layoutReset",
            ],
            S::Language => &[
                "settings.language",
                "settings.defaultChannel",
                "settings.autoJoinVoice",
            ],
            S::Audio => &[
                "settings.audioInput",
                "settings.audioOutput",
                "settings.micThreshold",
                "settings.speakerTestStart",
                "settings.noiseSuppression",
                "settings.echoCancellation",
                "settings.autoGainControl",
                "settings.audioQuality",
                "settings.mutedSpeakAlert",
                "settings.joinMuted",
            ],
            S::Camera => &[
                "camera.device",
                "camera.effects.background",
                "camera.effects.filter",
                "camera.effects.accessory",
                "camera.effects.light",
                "camera.effects.autoFrame",
            ],
            S::ScreenShare => &[
                "screenShare.autoQuality",
                "screenShare.resolution",
                "screenShare.framerate",
                "screenShare.codec",
                "screenShare.audio",
                "screenShare.cursorOverlay",
                "gpui.dispositionShareDock",
            ],
            S::Shortcuts => &[
                "settings.muteShortcut",
                "settings.deafenShortcut",
                "gpui.ui.push_to_talk",
                "gpui.ui.enable_shortcuts_in_the_background",
            ],
            S::Notifications => &[
                "settings.notifications",
                "settings.voiceChannelSounds",
                "settings.muteSoundsWhenDeafened",
                "settings.eventSoundsSection",
                "settings.actionSoundsSection",
                "settings.cuePoke",
            ],
            S::Links => &[
                "settings.linkPreviews",
                "settings.linkPreviewsSource",
                "settings.linkPreviewsEncrypted",
                "settings.enableGifs",
            ],
            S::Transcription => &[
                "settings.transcribeTitle",
                "settings.transcribeModel",
                "settings.transcribeLang",
                "settings.assetSummary",
            ],
            S::Updates => &["update.title"],
            S::Tools => &[
                "tts.settings.title",
                "gpui.advanced.modelsTitle",
                "gpui.ui.manage_models",
                "gpui.videoSites.settingsTitle",
            ],
            S::Diagnostic => &[
                "diagnostic.title",
                "diagnostic.verboseTitle",
                "diagnostic.export",
                "diagnostic.openLogs",
            ],
            S::Storage => &[
                "gpui.downloads.title",
                "gpui.downloads.folder",
                "account.profileSection",
                "profile.exportButton",
                "profile.importButton",
                "settings.purgeCache",
                "gpui.tauriImport.title",
            ],
        }
    }

    /// True when `query` (already folded) appears in the title of the section
    /// or in one of its settings.
    fn matches(self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let extra: &[&str] = match self {
            S::Tools => &[
                "yt-dlp",
                "ffmpeg",
                "audio.cpp",
                "instagram",
                "tiktok",
                "facebook",
                "firefox",
                "chrome",
            ],
            S::Links => &["klipy", "gif"],
            S::Transcription => &["whisper", "parakeet"],
            _ => &[],
        };
        std::iter::once(self.title())
            .chain(self.keywords().iter().map(|key| t(key)))
            .chain(extra.iter().copied())
            .any(|label| fold_search(label).contains(query))
    }
}

/// Lower case without accents, so that "reglage" finds "Réglage".
pub(super) fn fold_search(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            '’' => '\'',
            'œ' | 'æ' => {
                folded.push_str(if c == 'œ' { "oe" } else { "ae" });
                continue;
            }
            other => other,
        };
        folded.push(plain);
    }
    folded
}

impl SionApp {
    /// Changes the section; only reloads the page when it changes.
    pub(super) fn open_settings_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.default_channel_open = false;
        self.settings_section = section;
        let current = self.overlay.as_ref().and_then(|overlay| match &overlay.kind {
            OverlayKind::Page(page) => Some(page.clone()),
            _ => None,
        });
        if current.as_ref() != Some(&section.page()) {
            self.open_page(section.page(), window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_settings_window(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let viewport = window.viewport_size();
        let width = (viewport.width - px(48.)).min(px(880.)).max(px(320.));
        let height = (viewport.height - px(48.)).min(px(720.)).max(px(320.));
        let section = self.settings_section;
        let nav = self.render_settings_nav(section, cx);
        let content = self.render_settings_section(section, page.clone(), window, cx);
        let scroll_key = format!("settings-{}", section.id());
        let title = if page == Page::Models {
            t("gpui.ui.manage_models")
        } else {
            section.title()
        };
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(18.))
            .pb(px(10.))
            .pl(px(28.))
            .pr(px(16.))
            .flex_shrink_0();
        if page == Page::Models {
            // Sub-page of "Models and tools": a way back to the section.
            header = header.child(
                self.icon_control(
                    "settings-back",
                    IconName::ChevronLeft,
                    UiAction::SettingsSection(S::Tools),
                    cx,
                )
                .ml(px(-10.))
                .relative()
                .child(self.record_bounds("settings-back")),
            );
        }
        let header = header
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .font_family("Sion Heading")
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(title)
                    .child(self.record_bounds("settings-title")),
            )
            .child(
                self.icon_control("close-settings", IconName::X, UiAction::Close, cx)
                    .relative()
                    .child(self.record_bounds("close-settings")),
            );
        let pane = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_r(px(15.))
            .bg(p.card)
            .child(header)
            .child(self.model_delete_confirmation(cx))
            .child(
                // Visible area of the scroll, published for the harnesses.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        self.with_scrollbar(
                            &scroll_key,
                            ScrollbarAxis::Vertical,
                            div()
                                .id(SharedString::from(format!("{scroll_key}-scroll")))
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px(px(28.))
                                .pt(px(4.))
                                .pb(px(24.))
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .max_w(px(560.))
                                        .child(content)
                                        .child(self.record_bounds("settings-content")),
                                ),
                        ),
                    )
                    .child(self.record_bounds("settings-scroll-area")),
            );
        self.kit_window("settings", (width, height), nav, pane, cx)
    }

    fn render_settings_nav(&self, current: SettingsSection, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let query = fold_search(self.settings_search.read(cx).value().trim());
        let mut list = div().flex().flex_col().gap(px(10.));
        let mut found = false;
        for (group, sections) in SETTINGS_GROUPS {
            let shown: Vec<SettingsSection> =
                sections.iter().copied().filter(|s| s.matches(&query)).collect();
            if shown.is_empty() {
                continue;
            }
            found = true;
            let mut column = div().flex().flex_col().gap(px(1.)).child(self.kit_nav_caption(group));
            for section in shown {
                let selected = section == current;
                let id = format!("settings-nav-{}", section.id());
                column = column.child(
                    self.kit_nav_item(&id, section.icon(), UiAction::SettingsSection(section), selected, cx)
                        .child(
                            div()
                                .relative()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(section.title())
                                .child(self.record_bounds(&format!("settings-nav-label-{}", section.id()))),
                        )
                        .child(self.record_bounds(&id)),
                );
            }
            list = list.child(column);
        }
        if !found {
            list = list.child(
                div()
                    .px(px(8.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("gpui.settingsWindow.noResult")),
            );
        }
        let search = self.kit_search(&self.settings_search, "settings-search", false);
        div()
            .w(px(228.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(18.))
            .px(px(12.))
            // GPUI only crops the children to a rectangle, even under
            // `overflow_hidden`: a square background would overflow in the
            // rounded corners of the card (16 px minus its 1 px border).
            .rounded_l(px(15.))
            .bg(p.surface)
            .child(
                div()
                    .px(px(6.))
                    .font_family("Sion Heading")
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("settings.title")),
            )
            .child(search)
            .child(
                // Visible area of the navigation, published for the harnesses:
                // a small window makes it scroll.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        self.with_scrollbar(
                            "settings-nav",
                            ScrollbarAxis::Vertical,
                            div()
                                .id("settings-nav-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .pb(px(14.))
                                .child(list),
                        ),
                    )
                    .child(self.record_bounds("settings-nav-area")),
            )
            .into_any_element()
    }

    fn render_settings_section(
        &mut self,
        section: SettingsSection,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match page {
            Page::Models => return self.render_models(cx),
            #[cfg(debug_assertions)]
            Page::Notifications => return self.render_settings(page, window, cx),
            _ => {}
        }
        match section {
            S::Appearance => self.appearance_controls(AppearancePart::Look, cx).into_any_element(),
            S::Layout => self.render_advanced_settings(AdvancedPart::Layout, cx),
            S::Language => self.appearance_controls(AppearancePart::Locale, cx).into_any_element(),
            S::Audio => self.render_audio_settings(cx),
            S::Camera => self.render_settings(Page::Camera, window, cx),
            S::ScreenShare => self.render_chat_settings(ChatPart::Share, cx),
            S::Shortcuts => self.render_shortcut_settings(cx),
            S::Notifications => self.render_chat_settings(ChatPart::Notifications, cx),
            S::Links => self.render_chat_settings(ChatPart::Links, cx),
            S::Transcription => self.render_chat_settings(ChatPart::Transcription, cx),
            S::Updates => self.render_advanced_settings(AdvancedPart::Updates, cx),
            S::Tools => self.render_advanced_settings(AdvancedPart::Tools, cx),
            S::Diagnostic => self.render_advanced_settings(AdvancedPart::Diagnostic, cx),
            S::Storage => div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(self.render_download_folder_setting(cx))
                .child(self.appearance_controls(AppearancePart::Backup, cx))
                .child(self.render_advanced_settings(AdvancedPart::Storage, cx))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: the GPUI prelude exports a `test` attribute.
    use super::{fold_search, SettingsSection, SETTINGS_GROUPS};
    use crate::ui::Page;

    /// Each section appears only once in the navigation, and each settings page
    /// opens a section that shows it.
    #[test]
    fn every_section_is_listed_once_and_pages_land_on_a_section() {
        let listed: Vec<SettingsSection> =
            SETTINGS_GROUPS.iter().flat_map(|(_, s)| s.iter().copied()).collect();
        assert_eq!(listed.len(), 14);
        for section in &listed {
            assert_eq!(listed.iter().filter(|s| *s == section).count(), 1);
            assert!(section.shows(&section.page()));
        }
        for page in [
            Page::Appearance,
            Page::Audio,
            Page::Camera,
            Page::ChatSettings,
            Page::Shortcuts,
            Page::About,
            Page::Models,
        ] {
            assert!(SettingsSection::from_page(&page).shows(&page), "{page:?}");
        }
    }

    #[test]
    fn search_ignores_case_and_accents() {
        assert_eq!(fold_search("Réglage Été"), "reglage ete");
        assert!(SettingsSection::Tools.matches("yt-dlp"));
        assert!(!SettingsSection::Shortcuts.matches("yt-dlp"));
    }
}
