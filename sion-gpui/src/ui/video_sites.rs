//! Choix du navigateur et de son profil quand un site demande une connexion
//! (Instagram, TikTok, Facebook, X), commun à l'import vidéo du chat et à
//! l'import d'un lien dans un board, et mémoire du profil par site.
//!
//! Un navigateur à un seul profil (ou dont aucun profil n'est lisible) part
//! d'un clic, comme avant ; à plusieurs profils, la liste s'affiche, le
//! dernier utilisé pour ce site en tête. Le profil qui a marché est retenu
//! pour ce site seulement ; « Toujours » le réutilise d'office aux liens
//! suivants du même site. Rien de cela ne quitte l'appareil.
use super::settings_kit::KitButton;
use super::*;
use crate::{
    browser_presence::PresentBrowser,
    browser_profiles::{self, BrowserProfile},
    config::{Private, VideoSiteProfile},
    video_browser::{Browser, BrowserAccess, Site},
};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BrowserFlow {
    Chat,
    Board,
}

impl BrowserFlow {
    fn prefix(self) -> &'static str {
        match self {
            BrowserFlow::Chat => "video-browser",
            BrowserFlow::Board => "board-browser",
        }
    }

    fn tile_action(self, browser: Browser) -> UiAction {
        match self {
            BrowserFlow::Chat => UiAction::VideoBrowser(browser),
            BrowserFlow::Board => UiAction::ImportUrlBrowser(browser),
        }
    }

    fn advanced_action(self) -> UiAction {
        match self {
            BrowserFlow::Chat => UiAction::VideoBrowserAdvanced,
            BrowserFlow::Board => UiAction::ImportUrlBrowserAdvanced,
        }
    }
}

/// Ce que donne un clic sur un navigateur.
pub(super) enum BrowserPick {
    /// Relance aussitôt avec cette source.
    Launch(BrowserAccess),
    /// Plusieurs profils : la liste s'affiche, rien ne part.
    List,
}

/// Tout ce que le panneau affiche ; chaque import le remplit depuis son état.
pub(super) struct BrowserPanel {
    pub flow: BrowserFlow,
    pub site: Site,
    pub browsers: Vec<PresentBrowser>,
    pub selected: Option<Browser>,
    /// Source de la sonde en cours (ligne « Lecture de la connexion… »).
    pub trying: Option<BrowserAccess>,
    pub busy: bool,
    pub error: Option<String>,
    pub advanced: bool,
    /// Champ « Autre profil », construit par l'import (son propre état).
    pub field: Option<AnyElement>,
    pub always: bool,
    /// Refus muet de X : tweet réservé aux comptes connectés, ou sans vidéo.
    pub hidden: bool,
}

/// « Firefox · Perso », ou « Firefox » sans profil désigné.
pub(super) fn access_label(access: &BrowserAccess) -> String {
    match profile_name(access) {
        Some(name) => format!("{} · {name}", access.browser().label()),
        None => access.browser().label().to_owned(),
    }
}

/// Nom affiché du profil d'une source : celui du navigateur pour un dossier
/// trouvé, sinon le nom saisi ou le dernier composant du dossier.
fn profile_name(access: &BrowserAccess) -> Option<String> {
    if let Some(dir) = access.dir() {
        return Some(match browser_profiles::find(access.browser(), dir) {
            Some(profile) => profile.name,
            None => dir
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        });
    }
    access.profile().map(str::to_owned)
}

/// Source d'une ligne de la liste : le dossier d'un profil trouvé, ou le nom
/// (ou dossier) saisi à la main et retenu.
fn profile_access(site: Site, profile: &BrowserProfile) -> Option<BrowserAccess> {
    if profile.dir.is_absolute() {
        // Dossier exact, sans rognage : c'est un chemin, pas une saisie.
        BrowserAccess::with_dir(site, profile.browser, &profile.dir).ok()
    } else {
        BrowserAccess::new(site, profile.browser, Some(profile.dir.to_str()?)).ok()
    }
}

/// « Ouvert aujourd'hui à 09:41 », « hier à 18:40 », « le 03/12 ».
fn used_label(used: i64, now: i64) -> Option<String> {
    let local = |ms: i64| {
        chrono::DateTime::from_timestamp_millis(ms).map(|date| date.with_timezone(&chrono::Local))
    };
    let (date, today) = (local(used)?, local(now)?);
    let days = (today.date_naive() - date.date_naive()).num_days();
    Some(match days {
        0 => t_args("gpui.videoSites.usedToday", &[("time", date.format("%H:%M").to_string())]),
        1 => t_args("gpui.videoSites.usedYesterday", &[("time", date.format("%H:%M").to_string())]),
        _ => t_args("gpui.videoSites.usedOn", &[("date", date.format("%d/%m").to_string())]),
    })
}

/// Ligne secondaire d'un profil : compte ou « par défaut », puis dernière
/// utilisation.
fn profile_detail(profile: &BrowserProfile, now: i64) -> String {
    let used = profile.used.and_then(|used| used_label(used, now));
    let first = match &profile.account {
        Some(account) => Some(account.clone()),
        None if profile.default => Some(t("gpui.videoSites.default").to_owned()),
        None => None,
    };
    match (first, used) {
        (Some(first), Some(used)) => format!("{first} · {used}"),
        (Some(first), None) => first,
        // Seule, la date ouvre la ligne : première lettre en capitale.
        (None, Some(used)) => {
            let mut chars = used.chars();
            chars
                .next()
                .map(|letter| letter.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
        (None, None) => String::new(),
    }
}

impl SionApp {
    /// Clic sur un navigateur. Un profil saisi sous « Autre profil » l'emporte ;
    /// sinon un seul profil (ou aucun de lisible) part aussitôt, et plusieurs
    /// affichent la liste.
    pub(super) fn browser_pick(
        &self,
        site: Site,
        browser: Browser,
        typed: &str,
    ) -> Result<BrowserPick, &'static str> {
        let invalid = "gpui.videoSites.profileInvalid";
        if !typed.trim().is_empty() {
            return BrowserAccess::new(site, browser, Some(typed))
                .map(BrowserPick::Launch)
                .map_err(|_| invalid);
        }
        match self.panel_profiles(site, browser).as_slice() {
            [] => BrowserAccess::new(site, browser, None)
                .map(BrowserPick::Launch)
                .map_err(|_| invalid),
            [only] => profile_access(site, only)
                .map(BrowserPick::Launch)
                .ok_or(invalid),
            _ => Ok(BrowserPick::List),
        }
    }

    /// Profils proposés pour ce navigateur : ceux trouvés, plus, en tête, le
    /// profil retenu pour ce site quand il a été saisi à la main (nom, ou
    /// dossier hors des emplacements connus), pour qu'il reste proposé.
    fn panel_profiles(&self, site: Site, browser: Browser) -> Vec<BrowserProfile> {
        let mut profiles = browser_profiles::list(browser);
        let custom = self
            .remembered_access(site)
            .filter(|access| access.browser() == browser)
            .filter(|access| {
                access.profile().is_some()
                    && !access
                        .dir()
                        .is_some_and(|dir| profiles.iter().any(|profile| profile.dir == dir))
            });
        if let Some(access) = custom {
            profiles.insert(
                0,
                BrowserProfile {
                    browser,
                    dir: PathBuf::from(access.profile().unwrap_or_default()),
                    name: profile_name(&access).unwrap_or_default(),
                    account: None,
                    default: false,
                    used: None,
                },
            );
        }
        profiles
    }

    /// Clic sur une ligne de la liste : le dossier doit toujours faire partie
    /// des profils trouvés.
    pub(super) fn browser_profile_access(
        &self,
        site: Site,
        browser: Browser,
        dir: &std::path::Path,
    ) -> Option<BrowserAccess> {
        let profiles = self.panel_profiles(site, browser);
        profile_access(site, profiles.iter().find(|profile| profile.dir == dir)?)
    }

    fn remembered(&self, site: Site) -> Option<&VideoSiteProfile> {
        self.preferences.video_sites.get(site.id())
    }

    /// Profil retenu pour ce site, s'il est toujours utilisable : navigateur
    /// présent, dossier toujours là.
    pub(super) fn remembered_access(&self, site: Site) -> Option<BrowserAccess> {
        let memory = self.remembered(site)?;
        let browser = Browser::from_id(&memory.browser)?;
        if !crate::browser_presence::present()
            .iter()
            .any(|present| present.browser == browser)
        {
            return None;
        }
        let access = BrowserAccess::new(
            site,
            browser,
            memory.profile.as_ref().map(|profile| profile.0.as_str()),
        )
        .ok()?;
        if let Some(dir) = access.dir() {
            if browser_profiles::find(browser, dir).is_none() && !dir.is_dir() {
                return None;
            }
        }
        Some(access)
    }

    /// Navigateur à présélectionner à l'ouverture du panneau.
    pub(super) fn remembered_browser(&self, site: Site) -> Option<Browser> {
        self.remembered_access(site).map(|access| access.browser())
    }

    /// Case « Toujours » à l'ouverture du panneau : l'état retenu pour ce site.
    pub(super) fn remembered_always(&self, site: Site) -> bool {
        self.remembered(site).is_some_and(|memory| memory.always)
    }

    /// Lien d'un site dont le profil est retenu avec « Toujours » : l'URL
    /// canonique et la source à utiliser d'office.
    pub(super) fn always_access(&self, url: &str) -> Option<(String, BrowserAccess)> {
        let (site, address) = crate::video_browser::site_video_url(url).ok()?;
        if !self.remembered_always(site) {
            return None;
        }
        Some((address, self.remembered_access(site)?))
    }

    /// Une sonde avec ce profil a abouti : il devient le dernier utilisé pour
    /// son site, avec l'état de la case « Toujours ».
    pub(super) fn remember_video_site(&mut self, access: &BrowserAccess, always: bool) {
        let memory = VideoSiteProfile {
            browser: access.browser().id().to_owned(),
            profile: access.profile().map(|profile| Private(profile.to_owned())),
            always,
        };
        if self.preferences.video_sites.get(access.site().id()) != Some(&memory) {
            self.preferences
                .video_sites
                .insert(access.site().id().to_owned(), memory);
            self.persist();
        }
    }

    pub(super) fn toggle_video_site_always(&mut self, site: Site) {
        if let Some(memory) = self.preferences.video_sites.get_mut(site.id()) {
            memory.always = !memory.always;
            self.persist();
        }
    }

    pub(super) fn forget_video_site(&mut self, site: Site) {
        if self.preferences.video_sites.remove(site.id()).is_some() {
            self.persist();
        }
    }

    /// Tuile d'un navigateur présent : son icône système (ou son initiale),
    /// son nom et, dessous, le nombre de ses profils ou le nom du seul.
    fn browser_tile(
        &self,
        flow: BrowserFlow,
        present: &PresentBrowser,
        subtitle: Option<String>,
        selected: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let browser = present.browser;
        let id = SharedString::from(format!("{}-{}", flow.prefix(), browser.id()));
        let icon = match &present.icon {
            Some(path) => img(path.clone()).size(px(32.)).into_any_element(),
            None => div()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(p.high)
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(browser.label().chars().next().unwrap_or('?').to_string())
                .into_any_element(),
        };
        self.control(
            id.clone(),
            if enabled {
                flow.tile_action(browser)
            } else {
                UiAction::Noop
            },
            cx,
        )
        .relative()
        .w(px(84.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .px(px(6.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(if selected { p.accent } else { p.border })
        .bg(if selected { p.accent_container } else { p.high })
        .opacity(if enabled { 1. } else { 0.5 })
        .child(icon)
        .child(div().text_size(px(12.)).text_color(p.text).child(browser.label()))
        .when_some(subtitle, |tile, subtitle| {
            tile.child(
                div()
                    .max_w_full()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(10.))
                    .text_color(p.muted)
                    .child(subtitle),
            )
        })
        .child(self.record_bounds(&id))
    }

    fn browser_checkbox(&self, on: bool) -> Div {
        let p = self.palette;
        div()
            .flex_shrink_0()
            .mt(px(1.))
            .size(px(16.))
            .rounded(px(4.))
            .border_2()
            .border_color(if on { p.accent } else { p.outline })
            .when(on, |d| d.bg(p.accent))
            .flex()
            .items_center()
            .justify_center()
            .when(on, |d| d.child(Icon::new(IconName::Check).size(px(11.)).text_color(p.on_accent)))
    }

    /// Panneau « {site} demande une connexion ».
    pub(super) fn render_browser_choice(&self, panel: BrowserPanel, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let flow = panel.flow;
        let prefix = flow.prefix();
        let site = panel.site;
        let site_label = [("site", site.label().to_owned())];
        let remembered = self.remembered_access(site);
        let mut tiles = div().flex().flex_wrap().gap(px(8.));
        for present in &panel.browsers {
            let profiles = self.panel_profiles(site, present.browser);
            let subtitle = match profiles.as_slice() {
                [] => None,
                [only] => Some(only.name.clone()),
                many => Some(t_args("gpui.videoSites.profiles", &[("count", many.len().to_string())])),
            };
            tiles = tiles.child(self.browser_tile(
                flow,
                present,
                subtitle,
                panel.selected == Some(present.browser),
                !panel.busy,
                cx,
            ));
        }
        let mut body = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.highest)
            .child(
                div()
                    .relative()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t_args(
                        if panel.hidden { "gpui.videoSites.titleHidden" } else { "gpui.videoSites.title" },
                        &site_label,
                    ))
                    .child(self.record_bounds(&format!("{}-title", flow.prefix()))),
            )
            .when(panel.hidden, |body| {
                body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t_args("gpui.videoSites.hiddenHint", &site_label)),
                )
            })
            .child(div().text_size(px(12.)).child(t_args("gpui.videoSites.pick", &site_label)))
            .child(tiles);

        // Plusieurs profils pour le navigateur choisi : la liste, le profil
        // retenu pour ce site en tête, puis le plus récent.
        let selected = panel.selected;
        let mut listed = false;
        if let Some(browser) = selected {
            let mut profiles = self.panel_profiles(site, browser);
            if profiles.len() > 1 {
                listed = true;
                let remembered_dir = remembered
                    .as_ref()
                    .filter(|access| access.browser() == browser)
                    .and_then(|access| access.profile().map(PathBuf::from));
                if let Some(dir) = &remembered_dir {
                    if let Some(index) = profiles.iter().position(|profile| &profile.dir == dir) {
                        let first = profiles.remove(index);
                        profiles.insert(0, first);
                    }
                }
                let trying_dir = panel
                    .trying
                    .as_ref()
                    .filter(|access| access.browser() == browser)
                    .and_then(|access| access.profile().map(PathBuf::from));
                let now = chrono::Utc::now().timestamp_millis();
                let mut rows = div().flex().flex_col().gap(px(6.));
                for (index, profile) in profiles.iter().enumerate() {
                    let id = SharedString::from(format!("{prefix}-profile-{index}"));
                    let last = remembered_dir.as_ref() == Some(&profile.dir);
                    let trying = panel.busy && trying_dir.as_ref() == Some(&profile.dir);
                    let initial = profile.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                    let detail = profile_detail(profile, now);
                    let action = if panel.busy {
                        UiAction::Noop
                    } else {
                        UiAction::BrowserProfile(flow, browser, profile.dir.clone())
                    };
                    rows = rows.child(
                        self.bare_control(id.clone(), action, cx)
                            .relative()
                            .w_full()
                            .min_h(px(48.))
                            .justify_start()
                            .gap(px(10.))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(if trying || last { p.accent } else { p.border })
                            .bg(if trying { p.accent_container } else { p.high })
                            .hover(move |style| style.bg(p.card))
                            .when(panel.busy && !trying, |d| d.opacity(0.5))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .size(px(28.))
                                    .rounded_full()
                                    .bg(p.secondary_container)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(initial),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text)
                                                    .child(profile.name.clone()),
                                            )
                                            .when(last, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(7.))
                                                        .rounded_full()
                                                        .bg(p.accent_container)
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.on_accent_container)
                                                        .child(t("gpui.videoSites.lastUsed")),
                                                )
                                            }),
                                    )
                                    .when(!detail.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .text_size(px(11.))
                                                .text_color(p.muted)
                                                .child(detail),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if trying { p.text } else { p.accent })
                                    .child(if trying {
                                        t("gpui.videoSites.reading")
                                    } else {
                                        t("gpui.videoSites.use")
                                    }),
                            )
                            .child(self.record_bounds(&id)),
                    );
                }
                body = body
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t_args(
                                "gpui.videoSites.which",
                                &[("browser", browser.label().to_owned())],
                            )),
                    )
                    .child(rows);
            }
        }
        if let (true, false, Some(access)) = (panel.busy, listed, &panel.trying) {
            body = body.child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                "extVideo.browserProbing",
                &[("browser", access_label(access))],
            )));
        }
        if let Some(message) = panel.error {
            body = body.child(
                div()
                    .relative()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(message)
                    .child(self.record_bounds(&format!("{prefix}-error"))),
            );
        }
        let always_id = SharedString::from(format!("{prefix}-always"));
        body = body.child(
            self.bare_control(
                always_id.clone(),
                if panel.busy {
                    UiAction::Noop
                } else {
                    UiAction::BrowserAlways(flow)
                },
                cx,
            )
            .relative()
            .w_full()
            .items_start()
            .justify_start()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(if panel.always { p.accent } else { p.border })
            .bg(p.high)
            .child(self.browser_checkbox(panel.always))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(t_args("gpui.videoSites.always", &site_label)),
                    )
                    .child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                        if panel.always {
                            "gpui.videoSites.alwaysOn"
                        } else {
                            "gpui.videoSites.alwaysOff"
                        },
                        &site_label,
                    ))),
            )
            .child(self.record_bounds(&always_id)),
        );
        let advanced_id = format!("{prefix}-advanced");
        body = body
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(p.muted)
                    .child(t("gpui.videoSites.privacy")),
            )
            .child(
                self.control(SharedString::from(advanced_id.clone()), flow.advanced_action(), cx)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_start()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(
                        Icon::new(if panel.advanced {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(12.)),
                    )
                    .child(t("gpui.videoSites.other"))
                    .child(self.record_bounds(&advanced_id)),
            );
        if let (true, Some(field)) = (panel.advanced, panel.field) {
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_shrink_0().text_size(px(11.)).child(t("gpui.videoSites.otherLabel")))
                        .child(field),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(t("gpui.videoSites.otherHint")),
                );
        }
        body.child(self.record_bounds(&format!("{prefix}-panel")))
    }

    /// « Connexion Instagram : Firefox · Perso », et « Changer » pour rouvrir
    /// le choix. Affiché pendant une sonde lancée d'office et sous l'analyse.
    pub(super) fn render_browser_using(
        &self,
        flow: BrowserFlow,
        id: &str,
        access: &BrowserAccess,
        always: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let site = [("site", access.site().label().to_owned())];
        let change = format!("{}-change", flow.prefix());
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(11.)).text_color(p.text).child(t_args(
                        "gpui.videoSites.using",
                        &[
                            ("site", access.site().label().to_owned()),
                            ("source", access_label(access)),
                        ],
                    )))
                    .child(div().text_size(px(10.)).text_color(p.muted).child(if always {
                        t_args("gpui.videoSites.usingAlways", &site)
                    } else {
                        t("gpui.videoSites.usingOnce").to_owned()
                    })),
            )
            .child(
                self.control(
                    SharedString::from(change.clone()),
                    if busy {
                        UiAction::Noop
                    } else {
                        UiAction::BrowserChange(flow)
                    },
                    cx,
                )
                .relative()
                .px(px(10.))
                .h(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .when(busy, |d| d.opacity(0.5))
                .child(t("gpui.videoSites.change"))
                .child(self.record_bounds(&change)),
            )
            .child(self.record_bounds(id))
    }

    /// Paramètres → Outils : profil retenu par site, « Toujours » et
    /// « Oublier ».
    pub(super) fn render_video_sites_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut rows = Vec::new();
        for site in Site::ALL {
            let Some(memory) = self.remembered(site) else {
                continue;
            };
            let source = BrowserAccess::new(
                site,
                Browser::from_id(&memory.browser).unwrap_or(Browser::Firefox),
                memory.profile.as_ref().map(|profile| profile.0.as_str()),
            )
            .ok()
            .filter(|_| Browser::from_id(&memory.browser).is_some())
            .map(|access| access_label(&access))
            .unwrap_or_else(|| memory.browser.clone());
            let hint = if memory.always {
                source
            } else {
                t_args("gpui.videoSites.settingsFirst", &[("source", source)])
            };
            let always_id = format!("settings-video-site-{}-always", site.id());
            rows.push(
                self.kit_row(
                    IconName::Globe,
                    site.label(),
                    Some(hint.into()),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_shrink_0()
                            .child(
                                self.bare_control(
                                    SharedString::from(format!("{always_id}-row")),
                                    UiAction::VideoSiteAlways(site),
                                    cx,
                                )
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(t("gpui.videoSites.settingsAlways"))
                                .child(self.kit_switch(memory.always).child(self.record_bounds(&always_id))),
                            )
                            .child(self.kit_button(
                                format!("settings-video-site-{}-forget", site.id()),
                                t("gpui.videoSites.forget"),
                                UiAction::VideoSiteForget(site),
                                KitButton::Ghost,
                                true,
                                cx,
                            ))
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(
                self.kit_row(IconName::Globe, t("gpui.videoSites.settingsEmpty"), None, None)
                    .into_any_element(),
            );
        }
        self.kit_section(Some(t("gpui.videoSites.settingsTitle")))
            .child(self.kit_group("settings-video-sites", rows))
            .child(self.kit_note(t("gpui.videoSites.settingsNote")))
    }
}

#[cfg(test)]
mod tests {
    use super::{profile_detail, used_label};
    use crate::browser_profiles::BrowserProfile;
    use crate::video_browser::Browser;
    use std::path::PathBuf;

    #[test]
    fn last_use_reads_today_yesterday_then_a_date() {
        let now = chrono::Local::now();
        let ms = |date: chrono::DateTime<chrono::Local>| date.timestamp_millis();
        let today = used_label(ms(now), ms(now)).unwrap();
        assert!(today.contains(&now.format("%H:%M").to_string()), "{today}");
        let earlier = now - chrono::Duration::days(1);
        let yesterday = used_label(ms(earlier), ms(now)).unwrap();
        assert_ne!(yesterday, today);
        let long_ago = now - chrono::Duration::days(20);
        let dated = used_label(ms(long_ago), ms(now)).unwrap();
        assert!(dated.contains(&long_ago.format("%d/%m").to_string()), "{dated}");
    }

    #[test]
    fn profile_detail_prefers_the_account_then_the_default_mark() {
        let profile = |account: Option<&str>, default: bool| BrowserProfile {
            browser: Browser::Chrome,
            dir: PathBuf::from("/x"),
            name: "P".into(),
            account: account.map(str::to_owned),
            default,
            used: None,
        };
        assert_eq!(profile_detail(&profile(Some("moi@exemple.fr"), true), 0), "moi@exemple.fr");
        let default = profile_detail(&profile(None, true), 0);
        assert!(!default.is_empty() && default.chars().next().unwrap().is_uppercase(), "{default}");
        assert_eq!(profile_detail(&profile(None, false), 0), "");
    }
}
