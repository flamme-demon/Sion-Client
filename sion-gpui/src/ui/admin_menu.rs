//! Sion administration: independent sidebar, requests and modal dialogs.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdminRead {
    Accounts,
    Stats,
    Health,
    Rooms,
}
impl AdminRead {
    fn key(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Stats => "stats",
            Self::Health => "health",
            Self::Rooms => "rooms",
        }
    }
    fn query(self) -> Query {
        match self {
            Self::Accounts => Query::AdminAccounts,
            Self::Stats => Query::AdminStats,
            Self::Health => Query::AdminHealth,
            Self::Rooms => Query::AdminRooms,
        }
    }
}
pub(super) enum AdminRequest {
    Read(AdminRead),
    Delete(String),
    /// Découverte globale hors panneau (pastille du bouton serveur).
    Live {
        scope: String,
        ids: Vec<String>,
    },
    /// Nouvel état de suspension d'un membre, ouvert depuis son menu.
    Suspension(String),
    /// Hiérarchie d'un Espace, pour nommer les salons non rejoints.
    Hierarchy(String),
    /// `!admin token list`, analysé par la carte des tokens.
    Tokens,
    /// `!admin token issue …` : la réponse porte le token généré.
    TokenCreate,
    /// `!admin token revoke <token>`.
    TokenRevoke(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdminDialog {
    Users,
    Permissions,
    Rooms,
}
/// Image du salon en création : nom d'origine, octets (pour le téléversement
/// après création) et aperçu déjà décodé par la plateforme.
#[derive(Clone)]
pub(super) struct FormAvatar {
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
    pub(super) mime: String,
    pub(super) preview: gpui::Image,
}
/// Mode d'expiration d'un token d'inscription. Continuwuity n'en accepte
/// qu'un seul par commande (`TokenExpires` : groupe clap `required`,
/// `multiple = false`) ; ce choix est donc explicite, jamais déduit.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TokenMode {
    #[default]
    Uses,
    SingleUse,
    Duration,
    Immortal,
}
impl TokenMode {
    /// Suffixe des identifiants de disposition lus par le harnais.
    fn key(self) -> &'static str {
        match self {
            Self::Uses => "uses",
            Self::SingleUse => "once",
            Self::Duration => "duration",
            Self::Immortal => "immortal",
        }
    }
}
/// Deux champs du formulaire de token ; seul celui du mode choisi est rendu.
pub(super) struct TokenForm {
    uses: Entity<InputState>,
    expiry: Entity<InputState>,
}
#[derive(Default)]
pub(super) struct AdminState {
    pub open: bool,
    scope: String,
    owner: String,
    generation: u64,
    requests: BTreeMap<u64, AdminRequest>,
    retired: std::collections::BTreeSet<u64>,
    accounts: Vec<Value>,
    rooms: Vec<Value>,
    stats: Value,
    health: Value,
    errors: BTreeMap<&'static str, String>,
    pub dialog: Option<AdminDialog>,
    search: Option<Entity<InputState>>,
    search_subscription: Option<Subscription>,
    room_filter: String,
    confirm_room: Option<String>,
    deleting: bool,
    room_rows: Vec<RoomRow>,
    room_list: Option<ListState>,
    account_scroll: UniformListScrollHandle,
    /// Compteur global d'inscriptions en attente, peint sur le bouton serveur
    /// même panneau fermé.
    live_pending: usize,
    live_request: Option<u64>,
    live_generation: u64,
    live_ticks: u64,
    live_accounts: Vec<Value>,
    /// État de suspension lu à l'ouverture du menu d'un membre.
    suspensions: BTreeMap<String, bool>,
    /// Noms des salons non rejoints, par identifiant (`Query::SpaceHierarchy`).
    hierarchy: BTreeMap<String, HierarchyRoom>,
    hierarchy_requested: std::collections::BTreeSet<String>,
    tokens: Vec<TokenInfo>,
    /// Réponse non interprétable : jamais présentée comme « inscription
    /// ouverte ».
    tokens_unknown: bool,
    /// Réponse brute dépliée dans l'état inconnu.
    tokens_raw: bool,
    tokens_reply: Option<String>,
    tokens_error: Option<String>,
    tokens_loading: bool,
    /// Formulaire inline de création d'un token d'inscription.
    token_form: Option<TokenForm>,
    token_mode: TokenMode,
    /// Résumé localisé du mode choisi, recalculé au rendu et publié au
    /// harnais.
    token_summary: String,
    token_form_error: Option<String>,
    token_busy: bool,
    /// Token dont la suppression attend confirmation.
    token_confirm: Option<String>,
    /// Dernière valeur copiée et dernier message de la carte.
    token_copied: Option<String>,
    token_notice: Option<String>,
    /// Image choisie pour le salon en cours de création.
    pub(super) form_avatar: Option<FormAvatar>,
    /// Avis d'inscription déjà comptés, et date de départ du suivi.
    notices_seen: std::collections::BTreeSet<String>,
    notices_since: i64,
    notice_refresh: bool,
    #[cfg(debug_assertions)]
    pub preview_count: usize,
    #[cfg(debug_assertions)]
    preview_hold: bool,
    #[cfg(debug_assertions)]
    preview_navigation: bool,
}
fn pending(a: &Value) -> bool {
    a["inactive"] != true && (a["suspended"] == true || a["isolated"] == true)
}
fn local_name(id: &str) -> &str {
    id.strip_prefix('@')
        .unwrap_or(id)
        .split(':')
        .next()
        .unwrap_or(id)
}
#[derive(Clone, PartialEq, Eq, Default)]
pub(super) struct HierarchyRoom {
    name: Option<String>,
    spaces: Vec<String>,
    room_type: Option<String>,
    /// Logo déjà converti en URL affichable (`mxc` → `sion-media`).
    avatar: Option<String>,
}
/// Serveur sur lequel un salon a été créé. L'identifiant d'une salle en
/// version 12 ne porte plus de domaine : seul le créateur fait foi, et sans
/// preuve on ne devine jamais « fédéré ».
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RoomOrigin {
    Local,
    Federated(String),
    Unknown,
}
/// Domaine d'un identifiant Matrix (`!salon:domaine`, `@compte:domaine`).
fn id_domain(id: &str) -> Option<&str> {
    let (_, domain) = id.split_once(':')?;
    let domain = domain.split('/').next().unwrap_or_default().trim();
    (!domain.is_empty()).then_some(domain)
}
fn same_server(domain: &str, server: &str) -> bool {
    !server.is_empty() && domain.eq_ignore_ascii_case(server)
}
/// Origine d'un salon : créateur (`m.room.create`) d'abord, domaine de
/// l'identifiant ensuite, sinon inconnue — classée locale sans preuve.
fn room_origin(id: &str, creator: Option<&str>, server: &str) -> RoomOrigin {
    if let Some(domain) = creator.and_then(id_domain) {
        return if same_server(domain, server) {
            RoomOrigin::Local
        } else {
            RoomOrigin::Federated(domain.to_owned())
        };
    }
    match id_domain(id) {
        Some(domain) if same_server(domain, server) => RoomOrigin::Local,
        Some(domain) => RoomOrigin::Federated(domain.to_owned()),
        None => RoomOrigin::Unknown,
    }
}
#[derive(Clone, PartialEq, Eq)]
struct RoomView {
    id: String,
    name: String,
    /// Groupe affiché : « federated » sort du groupe local.
    kind: &'static str,
    /// Nature du salon (espace, salon, MP…), même quand il est fédéré.
    shape: &'static str,
    parents: String,
    voice: bool,
    manageable: bool,
    avatar: Option<String>,
    origin: RoomOrigin,
}
#[derive(Clone, PartialEq, Eq)]
enum RoomRow {
    Header(&'static str, usize),
    Room(usize, RoomView),
    /// Confirmation de suppression, sous la ligne concernée.
    Confirm(RoomView),
}
fn kind_order(kind: &str) -> usize {
    match kind {
        "spaces" => 0,
        "channels" => 1,
        "dm" => 2,
        "libraries" => 3,
        // « Autres serveurs » ferme la marche, sous « Tous ».
        "federated" => 5,
        _ => 4,
    }
}
fn kind_label(kind: &str) -> &'static str {
    t(match kind {
        "spaces" => "admin.actions.sectionSpaces",
        "libraries" => "admin.actions.sectionLibraries",
        "dm" => "admin.actions.sectionDMs",
        "channels" => "admin.actions.sectionChannels",
        "federated" => "gpui.ui.admin_rooms_federated",
        _ => "admin.actions.sectionUnknown",
    })
}
fn classify_rooms(
    raw: &[Value],
    known: &[Salon],
    admin: Option<&str>,
    hierarchy: &BTreeMap<String, HierarchyRoom>,
    server: &str,
) -> Vec<RoomView> {
    let mut out = raw
        .iter()
        .filter_map(|v| {
            let id = v["id"].as_str()?;
            if Some(id) == admin {
                return None;
            }
            let r = known.iter().find(|r| r.id == id);
            let cached = hierarchy.get(id);
            let ty = v["room_type"]
                .as_str()
                .or_else(|| cached.and_then(|c| c.room_type.as_deref()))
                .unwrap_or_default();
            let mut parents: Vec<String> = known
                .iter()
                .filter(|r| {
                    r.is_space
                        && (r.space_children.iter().any(|c| c == id)
                            || r.board_room_id.as_deref() == Some(id))
                })
                .map(|r| r.name.clone())
                .collect();
            if parents.is_empty() {
                if let Some(cached) = cached {
                    parents = cached.spaces.clone();
                }
            }
            let library = known.iter().any(|r| r.board_room_id.as_deref() == Some(id))
                || ty == "com.sion.board";
            // Le créateur d'abord : une salle en version 12 n'a pas de
            // domaine dans son identifiant.
            let origin = room_origin(id, v["creator"].as_str(), server);
            let shape = if r.is_some_and(|r| r.is_space)
                || ty == "m.space"
                || cached.is_some_and(|c| c.room_type.as_deref() == Some("m.space"))
            {
                "spaces"
            } else if r.is_some_and(|r| r.is_soundboard) || library {
                "libraries"
            } else if r.is_some_and(|r| r.is_dm) {
                "dm"
            } else if r.is_some()
                || !ty.is_empty()
                || v["name"].as_str().is_some_and(|n| !n.is_empty())
                || cached.is_some_and(|c| c.name.is_some())
            {
                "channels"
            } else {
                "other"
            };
            let kind = if matches!(origin, RoomOrigin::Federated(_)) {
                "federated"
            } else {
                shape
            };
            let avatar = r
                .and_then(|r| r.icon.clone())
                .or_else(|| v["avatar_url"].as_str().map(str::to_owned))
                .or_else(|| cached.and_then(|c| c.avatar.clone()));
            Some(RoomView {
                id: id.into(),
                name: r
                    .map(|r| r.name.clone())
                    .filter(|n| !n.is_empty())
                    .or_else(|| v["name"].as_str().map(str::to_owned))
                    .or_else(|| {
                        cached
                            .and_then(|c| c.name.clone())
                            .filter(|n| !n.is_empty())
                    })
                    .unwrap_or_else(|| t("admin.actions.unknownRoomName").into()),
                kind,
                shape,
                parents: parents.join(", "),
                voice: r.is_some_and(|r| r.has_voice) || ty == "m.voice_channel",
                manageable: r.is_some_and(|r| r.is_space && r.membership == "join"),
                avatar,
                origin,
            })
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| {
        kind_order(a.kind)
            .cmp(&kind_order(b.kind))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Un jeton d'inscription tel que `!admin token list` le publie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TokenInfo {
    /// Valeur du jeton, sans les backticks du rendu markdown.
    pub token: String,
    /// Administrateur annoncé par « Token created by @… ».
    pub creator: Option<String>,
    /// Usages déjà consommés ; absent pour un jeton statique (config/fichier).
    pub uses: Option<u64>,
    /// Plafond « Expires after N uses » ; absent = pas de plafond.
    pub max_uses: Option<u64>,
    /// Expiration datée, texte brut du serveur (« Expires in … (…) » ou
    /// « Expired at … ») ; absent = jamais.
    pub expires: Option<String>,
}
impl TokenInfo {
    fn new(token: String) -> Self {
        Self {
            token,
            creator: None,
            uses: None,
            max_uses: None,
            expires: None,
        }
    }
    /// `Expires after 1 uses` : un seul compte peut être créé.
    #[cfg(any(debug_assertions, test))]
    fn single_use(&self) -> bool {
        self.max_uses == Some(1)
    }
}
/// Réponse du robot -> texte brut, un élément de liste par ligne. Le corps
/// matrice est du markdown (`- \`token\` --- …`) ; `formatted_body` le rend en
/// `<ul><li><code>token</code> --- …</li></ul>`. Les balises de bloc
/// deviennent des sauts de ligne pour ne pas coller deux jetons.
fn reply_text(reply: &str) -> String {
    let mut out = String::with_capacity(reply.len());
    let mut rest = reply;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let tag = &rest[start + 1..start + end];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "li" | "ul" | "ol" | "p" | "br" | "div" | "tr" | "pre" | "blockquote"
        ) {
            out.push('\n');
        } else {
            out.push(' ');
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    decode_entities(&out)
}
/// Entités HTML du `formatted_body` (les jetons de configuration peuvent
/// contenir `&`, `<`, `>`).
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(';').filter(|end| *end <= 10);
        let decoded = end.and_then(|end| {
            let entity = &tail[1..end];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" | "#x27" => Some('\''),
                "nbsp" => Some(' '),
                _ => entity
                    .strip_prefix('#')
                    .and_then(|number| {
                        if let Some(hex) = number.strip_prefix(['x', 'X']) {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            number.parse::<u32>().ok()
                        }
                    })
                    .and_then(char::from_u32),
            };
            decoded.map(|decoded| (decoded, end))
        });
        if let Some((decoded, end)) = decoded {
            out.push(decoded);
            rest = &tail[end + 1..];
        } else {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}
fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._~-+/=&%$#!".contains(c)
}
fn plausible_token(word: &str) -> bool {
    (4..=128).contains(&word.chars().count())
        && word.chars().all(token_char)
        && word.chars().any(|c| c.is_ascii_alphanumeric())
}
/// Sépare `token --- métadonnées` ; les clients rendent parfois le tiret
/// cadratin.
fn token_separator(line: &str) -> Option<usize> {
    [" --- ", " — ", " – ", " - "]
        .iter()
        .filter_map(|separator| line.find(separator))
        .min()
}
fn number_after(meta: &str, prefix: &str) -> Option<u64> {
    let at = meta.find(prefix)? + prefix.len();
    meta[at..]
        .chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()
}
/// Métadonnées d'un élément de liste. Les libellés viennent de
/// `Display for DatabaseTokenInfo` / `Display for TokenExpires`.
fn token_metadata(meta: &str) -> (Option<String>, Option<u64>, Option<u64>, Option<String>) {
    let lower = meta.to_ascii_lowercase();
    let creator = lower.find("created by ").and_then(|at| {
        let user = meta[at + "created by ".len()..]
            .split_whitespace()
            .next()?
            .trim_end_matches(['.', ',']);
        (user.starts_with('@') && user.len() > 1).then(|| user.to_owned())
    });
    let uses = number_after(&lower, "used ");
    let max_uses = number_after(&lower, "expires after ");
    let expires = ["expires in ", "expired at "]
        .iter()
        .find_map(|prefix| lower.find(prefix))
        .map(|at| meta[at..].trim().trim_end_matches('.').to_owned());
    (creator, uses, max_uses, expires)
}
/// Un élément de liste `- \`token\` --- Token created by …` ; les anciens
/// motifs (`token: X`, ligne réduite au jeton) restent acceptés en repli.
fn parse_token_item(line: &str) -> Option<TokenInfo> {
    let trimmed = line.trim();
    let (body, bulleted) = ["- ", "* ", "• ", "· ", "| "]
        .iter()
        .find_map(|marker| {
            trimmed
                .strip_prefix(marker)
                .map(|rest| (rest.trim_start(), true))
        })
        .unwrap_or((trimmed, false));
    if body.is_empty() || body.starts_with("---") {
        return None;
    }
    let separator = token_separator(body);
    let (head, meta) = match separator {
        Some(at) => (&body[..at], &body[at..]),
        None => (body, ""),
    };
    // Ancien motif A : « token: X » / « token = X ».
    let head_lower = head.trim().to_ascii_lowercase();
    let legacy = head_lower.starts_with("token:") || head_lower.starts_with("token=");
    if legacy && !head_lower.starts_with("token created") {
        let candidate = head.trim()["token".len()..]
            .trim_start_matches([':', '='])
            .trim();
        let word = candidate
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['`', '"', '\'', ',', ';']);
        if plausible_token(word) {
            return Some(TokenInfo::new(word.to_owned()));
        }
    }
    let word = head
        .trim()
        .trim_matches('`')
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(['`', '"', '\'', ',', ';']);
    if !plausible_token(word) {
        return None;
    }
    // Motif B : une ligne qui n'est qu'un jeton. Sans métadonnées, exiger un
    // chiffre évite de prendre un mot de phrase pour un jeton.
    if bulleted && separator.is_none() && !word.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    if !bulleted && separator.is_none() && !word.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let (creator, uses, max_uses, expires) = token_metadata(meta);
    Some(TokenInfo {
        token: word.to_owned(),
        creator,
        uses,
        max_uses,
        expires,
    })
}
/// Analyse `!admin token list` (texte ou HTML) en jetons complets. Le serveur
/// écrit « Found N registration tokens: » puis `- \`token\` --- source`.
fn parse_token_list(reply: &str) -> Vec<TokenInfo> {
    let text = reply_text(reply);
    let mut tokens: Vec<TokenInfo> = Vec::new();
    for line in text.split(['\r', '\n']) {
        let Some(info) = parse_token_item(line) else {
            continue;
        };
        if !tokens.iter().any(|seen| seen.token == info.token) {
            tokens.push(info);
        }
    }
    if tokens.is_empty() {
        // Repli : les deux motifs du client Tauri, sur le texte déjà nettoyé.
        for token in legacy_tokens(&text) {
            if !tokens.iter().any(|seen| seen.token == token) {
                tokens.push(TokenInfo::new(token));
            }
        }
    }
    tokens
}
/// La réponse dit explicitement qu'aucun jeton n'existe — seul cas où le
/// panneau peut annoncer une inscription ouverte.
fn token_list_reports_empty(reply: &str) -> bool {
    let lower = reply_text(reply).to_ascii_lowercase();
    lower.contains("found 0 registration tokens") || lower.contains("no registration tokens")
}
/// Ligne secondaire d'un jeton, découpée en unités insécables : la vue les
/// aligne en `nowrap` et ne peut donc couper qu'entre elles, jamais
/// « 0/illimité » au milieu d'une unité.
fn token_detail_parts(info: &TokenInfo) -> Vec<String> {
    token_detail_parts_in(crate::i18n::language(), info)
}
fn token_detail_parts_in(language: &str, info: &TokenInfo) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(creator) = &info.creator {
        parts.push(crate::i18n::args_in(
            language,
            "admin.tokens.createdBy",
            &[("user", creator.clone())],
        ));
    }
    match (info.uses, info.max_uses) {
        (Some(used), Some(1)) => parts.push(crate::i18n::args_in(
            language,
            "admin.tokens.usesSingle",
            &[("used", used.to_string())],
        )),
        (Some(used), Some(max)) => parts.push(crate::i18n::args_in(
            language,
            "admin.tokens.usesRatio",
            &[("used", used.to_string()), ("max", max.to_string())],
        )),
        (Some(used), None) => parts.push(crate::i18n::args_in(
            language,
            "admin.tokens.usesNoLimit",
            &[("used", used.to_string())],
        )),
        (None, Some(max)) => parts.push(crate::i18n::args_in(
            language,
            "admin.tokens.maxUses",
            &[("max", max.to_string())],
        )),
        (None, None) => {}
    }
    match info.expires.as_deref() {
        Some(expires) => parts.push(expiry_detail_in(language, expires)),
        None => parts.push(crate::i18n::in_language(language, "admin.tokens.noExpiry").to_owned()),
    }
    parts
}
/// « Expires in … (RFC3339) » -> « Expire le 16/11 à 16:38 » (FR) /
/// « Expires Nov 16 at 16:38 » (EN), heure locale ; le texte du serveur reste
/// le repli si la date est illisible.
fn expiry_detail_in(language: &str, detail: &str) -> String {
    let expired = detail.starts_with("Expired at ");
    let inner = detail
        .strip_prefix("Expires in ")
        .or_else(|| detail.strip_prefix("Expired at "))
        .unwrap_or(detail);
    let date = inner
        .rfind('(')
        .and_then(|at| inner[at + 1..].strip_suffix(')'))
        .unwrap_or(inner)
        .trim();
    let local = chrono::DateTime::parse_from_rfc3339(date)
        .ok()
        .map(|parsed| {
            let local = parsed.with_timezone(&chrono::Local);
            if language == "en" {
                local.format("%b %-d at %-I:%M %p").to_string()
            } else {
                local.format("%d/%m à %H:%M").to_string()
            }
        });
    match (expired, local) {
        (true, Some(date)) => {
            crate::i18n::args_in(language, "admin.tokens.expiredOn", &[("date", date)])
        }
        (false, Some(date)) => {
            crate::i18n::args_in(language, "admin.tokens.expiresOn", &[("date", date)])
        }
        _ => crate::i18n::args_in(
            language,
            "admin.tokens.expiresRaw",
            &[("detail", detail.to_owned())],
        ),
    }
}
fn legacy_tokens(clean: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut push = |token: &str| {
        if token.len() >= 4 && !tokens.iter().any(|seen| seen == token) {
            tokens.push(token.to_owned());
        }
    };
    // Motif A — « token: XYZ » ou « token = XYZ », insensible à la casse.
    let lower = clean.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut at = 0;
    while let Some(found) = lower[at..].find("token") {
        let mut i = at + found + "token".len();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b':' || bytes[i] == b'=') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let start = i;
            while i < bytes.len() && token_char(lower[i..].chars().next().unwrap_or(' ')) {
                i += lower[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            }
            let token = &clean[start..i.min(clean.len())];
            if (4..=64).contains(&token.chars().count()) {
                push(token);
            }
        }
        at = at + found + "token".len();
    }
    // Motif B — une ligne entière qui ressemble à un jeton.
    for line in clean.split(['\r', '\n']) {
        let trimmed = line.trim().trim_start_matches(['-', '*', '•', '|']).trim();
        let count = trimmed.chars().count();
        if !(6..=64).contains(&count) || !trimmed.chars().all(token_char) {
            continue;
        }
        if trimmed.chars().any(|c| c.is_ascii_alphabetic())
            && trimmed
                .chars()
                .any(|c| c.is_ascii_digit() || "._~-".contains(c))
        {
            push(trimmed);
        }
    }
    tokens
}
/// Token généré par `!admin token issue` : Continuwuity répond « New
/// registration token issued: `<token>`. … » (le HTML met le token en
/// `<code>`), jamais une valeur saisie — le serveur seul le génère.
fn extract_issued_token(reply: &str) -> Option<String> {
    let mut plain = String::with_capacity(reply.len());
    let mut tag = false;
    for c in reply.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                plain.push(' ');
            }
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    let lower = plain.to_lowercase();
    let after = lower
        .find("issued:")
        .map(|position| &plain[position + "issued:".len()..]);
    let token_char = |c: char| c.is_ascii_alphanumeric() || "._~-".contains(c);
    if let Some(after) = after {
        if let Some(word) = after.split(|c: char| !token_char(c)).find(|word| {
            (6..=64).contains(&word.chars().count())
                && word.chars().any(|c| c.is_ascii_alphabetic())
        }) {
            return Some(word.to_owned());
        }
    }
    parse_token_list(reply)
        .into_iter()
        .next()
        .map(|token| token.token)
}
fn valid_token_duration(expiry: &str) -> bool {
    (2..=16).contains(&expiry.len())
        && expiry.starts_with(|c: char| c.is_ascii_digit())
        && expiry.ends_with(|c: char| "smhdw".contains(c))
        && expiry
            .chars()
            .all(|c| c.is_ascii_digit() || "smhdw".contains(c))
}
fn parse_token_uses(uses: &str) -> std::result::Result<u64, &'static str> {
    let uses: u64 = uses.trim().parse().map_err(|_| "uses")?;
    (1..=100_000).contains(&uses).then_some(uses).ok_or("uses")
}
/// Commande d'émission d'un token. Continuwuity exige **un** mode
/// d'expiration (`--max-uses`, `--max-age`, `--once` ou `--immortal`) ; seul
/// le champ du mode choisi est lu, aucun autre ne peut primer en silence.
fn token_issue_command(
    mode: TokenMode,
    uses: &str,
    expiry: &str,
) -> std::result::Result<String, &'static str> {
    match mode {
        TokenMode::Uses => Ok(format!(
            "!admin token issue --max-uses {}",
            parse_token_uses(uses)?
        )),
        TokenMode::SingleUse => Ok("!admin token issue --once".into()),
        TokenMode::Duration => {
            let expiry = expiry.trim();
            if !valid_token_duration(expiry) {
                return Err("duration");
            }
            Ok(format!("!admin token issue --max-age {expiry}"))
        }
        TokenMode::Immortal => Ok("!admin token issue --immortal".into()),
    }
}
/// Durée simple (`30m`, `12h`, `7d`) -> unité traduite ; une durée composée
/// (`1h30m`) n'est pas découpée et reste affichée telle quelle.
fn duration_label_in(language: &str, value: &str) -> Option<String> {
    let value = value.trim();
    let unit = value.chars().last()?;
    let digits = &value[..value.len() - unit.len_utf8()];
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let count: u64 = digits.parse().ok()?;
    let key = match unit {
        's' => "admin.tokens.durationSeconds",
        'm' => "admin.tokens.durationMinutes",
        'h' => "admin.tokens.durationHours",
        'd' => "admin.tokens.durationDays",
        'w' => "admin.tokens.durationWeeks",
        _ => return None,
    };
    Some(crate::i18n::args_in(
        language,
        key,
        &[("count", count.to_string())],
    ))
}
/// Résumé du token qui sera créé, avant le bouton « Créer ». Vide tant que le
/// champ du mode choisi n'est pas valide : le résumé ne promet rien.
fn token_form_summary_in(language: &str, mode: TokenMode, uses: &str, expiry: &str) -> String {
    match mode {
        TokenMode::Uses => match parse_token_uses(uses) {
            Ok(count) => crate::i18n::args_in(
                language,
                "admin.tokens.summaryUses",
                &[("count", count.to_string())],
            ),
            Err(_) => String::new(),
        },
        TokenMode::SingleUse => {
            crate::i18n::in_language(language, "admin.tokens.summaryOnce").to_owned()
        }
        TokenMode::Duration => {
            let expiry = expiry.trim();
            if !valid_token_duration(expiry) {
                return String::new();
            }
            let duration = duration_label_in(language, expiry).unwrap_or_else(|| expiry.to_owned());
            crate::i18n::args_in(
                language,
                "admin.tokens.summaryDuration",
                &[("duration", duration)],
            )
        }
        TokenMode::Immortal => {
            crate::i18n::in_language(language, "admin.tokens.summaryImmortal").to_owned()
        }
    }
}
/// Compte Matrix annoncé par un avis d'inscription du robot, si le message
/// vient bien du robot du serveur (`admin_room_notices`).
fn notice_user(text: &str, sender: &str) -> Option<String> {
    if !(sender.starts_with("@conduit:") || sender.starts_with("@continuwuity:")) {
        return None;
    }
    let start = text.find("New user \"")? + "New user \"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let user = &rest[..end];
    let tail = &rest[end + 1..];
    if !user.starts_with('@') || !tail.trim_start().starts_with("registered on this server") {
        return None;
    }
    Some(user.to_owned())
}
fn hierarchy_entries(value: &Value, space: &str, space_name: &str) -> Vec<(String, HierarchyRoom)> {
    let mut out = Vec::new();
    for room in value["rooms"].as_array().into_iter().flatten() {
        let Some(id) = room["room_id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if id == space {
            continue;
        }
        out.push((
            id.to_owned(),
            HierarchyRoom {
                name: room["name"].as_str().map(str::to_owned),
                spaces: vec![space_name.to_owned()],
                room_type: room["room_type"].as_str().map(str::to_owned),
                avatar: room["avatar_url"].as_str().map(str::to_owned),
            },
        ));
    }
    out
}
impl SionApp {
    /// URL affichable d'un logo de salon : un `mxc` passe par le cœur, une
    /// URL http (fixture de prévisualisation) reste telle quelle.
    fn media_link(&self, url: &str) -> Option<String> {
        if url.starts_with("mxc://") {
            self.backend.media_url(url)
        } else if url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("sion-media:")
        {
            Some(url.to_owned())
        } else {
            None
        }
    }
    fn admin_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Button {
        let id = id.into();
        self.button(id.clone(), label, action, cx)
            .relative()
            .h(px(34.))
            .px(px(14.))
            .rounded(px(12.))
            .text_size(px(12.))
            .when(self.preview_mode, |b| b.child(self.record_bounds(&id)))
    }
    /// Action destructrice : `Button` peint son libellé avec la couleur de son
    /// propre thème, donc `.text_color` sur la racine ne teinte pas le texte.
    /// Ce bouton reprend l'anatomie de `.sion-gestion-serveur-supprimer`.
    fn admin_danger_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let label: SharedString = label.into();
        let p = self.palette;
        div()
            .id(id.clone())
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .h(px(34.))
            .px(px(14.))
            .rounded(px(12.))
            .text_size(px(12.))
            .text_color(p.error)
            .bg(p.error.opacity(0.09))
            .cursor_pointer()
            .hover(move |style| style.bg(p.error.opacity(0.18)))
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
            .child(label)
            .when(self.preview_mode, |d| d.child(self.record_bounds(&id)))
    }
    /// Confirmation pleine : fond d'erreur et libellé clair.
    fn admin_danger_filled(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let label: SharedString = label.into();
        let p = self.palette;
        let hover = Hsla {
            l: (p.error.l - 0.06).max(0.),
            ..p.error
        };
        div()
            .id(id.clone())
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .h(px(34.))
            .px(px(14.))
            .rounded(px(12.))
            .text_size(px(12.))
            .text_color(p.on_error)
            .bg(p.error)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
            .child(label)
            .when(self.preview_mode, |d| d.child(self.record_bounds(&id)))
    }
    pub(super) fn close_admin(&mut self) {
        self.admin.open = false;
        self.admin.dialog = None;
        self.admin.search = None;
        self.admin.search_subscription = None;
        self.admin.confirm_room = None;
        self.admin.tokens_loading = false;
        self.admin.generation += 1;
        for (id, r) in std::mem::take(&mut self.admin.requests) {
            if matches!(r, AdminRequest::Read(_)) {
                self.backend.dispatch(Action::CancelAdmin(id));
            }
            self.admin.retired.insert(id);
        }
        while self.admin.retired.len() > 256 {
            self.admin.retired.pop_first();
        }
    }
    pub(super) fn reset_admin(&mut self) {
        if let Some(id) = self.admin.live_request.take() {
            self.backend.dispatch(Action::CancelAdmin(id));
            self.admin.retired.insert(id);
        }
        self.admin.live_generation += 1;
        self.admin.live_pending = 0;
        self.admin.live_accounts.clear();
        self.admin.hierarchy.clear();
        self.admin.hierarchy_requested.clear();
        self.admin.suspensions.clear();
        self.admin.tokens.clear();
        self.admin.tokens_reply = None;
        self.admin.tokens_error = None;
        self.admin.tokens_loading = false;
        self.admin.token_form = None;
        self.admin.token_confirm = None;
        self.admin.token_copied = None;
        self.admin.token_notice = None;
        self.admin.token_form_error = None;
        self.admin.token_busy = false;
        self.admin.token_mode = TokenMode::Uses;
        self.admin.token_summary.clear();
        self.admin.form_avatar = None;
        if self.admin.open
            && self.overlay.as_ref().is_some_and(|o| {
                matches!(
                    o.kind,
                    OverlayKind::Form(
                        FormKind::AdminAccount(_) | FormKind::CreateRoom | FormKind::AdminCommand
                    )
                )
            })
        {
            self.overlay = None;
        }
        self.close_admin();
        self.admin.accounts.clear();
        self.admin.rooms.clear();
        self.admin.stats = Value::Null;
        self.admin.health = Value::Null;
        self.admin.owner.clear();
        self.admin.deleting = false;
        self.admin.errors.clear();
    }
    pub(super) fn open_admin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.server_admin() {
            return;
        }
        self.close_message_preview_if_open(window);
        self.close_image_gallery(window);
        self.close_admin();
        if self.admin.owner != self.user_id() {
            self.reset_admin();
            // `reset_admin` efface le compteur global : on relance le suivi
            // pour ce compte, sinon la pastille du bouton serveur disparaît.
            self.watch_admissions(window, cx);
        }
        self.admin.owner = self.user_id().into();
        self.admin.open = true;
        self.overlay = None;
        self.sync_admin_scope();
        for r in [AdminRead::Stats, AdminRead::Accounts, AdminRead::Health] {
            self.admin_read(r);
        }
        self.admin_tokens_read();
        let generation = self.admin.generation;
        cx.spawn_in(window, async move |view, cx| {
            let mut tick = 0u32;
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                tick += 1;
                let health = tick.is_multiple_of(4);
                if !view
                    .update(cx, |this, cx| {
                        if !this.admin.open || this.admin.generation != generation {
                            return false;
                        }
                        // Compteurs toutes les 15 s (`useAdminStore`), uptime et
                        // mémoire toutes les 60 s (`AdminStats`).
                        this.admin_read(AdminRead::Stats);
                        if health {
                            this.admin_read(AdminRead::Health);
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn sync_admin_scope(&mut self) {
        if !self.admin.open {
            return;
        }
        let scope = self
            .preferences
            .active_space
            .clone()
            .filter(|s| s != "@dm")
            .unwrap_or_default();
        if scope == self.admin.scope {
            return;
        }
        let ids: Vec<_> = self
            .admin
            .requests
            .iter()
            .filter_map(|(id, r)| {
                matches!(r, AdminRequest::Read(AdminRead::Accounts)).then_some(*id)
            })
            .collect();
        for id in ids {
            self.admin.requests.remove(&id);
            self.admin.retired.insert(id);
            self.backend.dispatch(Action::CancelAdmin(id));
        }
        self.admin.scope = scope;
        self.admin.accounts.clear();
        self.admin_read(AdminRead::Accounts);
    }
    fn admin_loading(&self, r: AdminRead) -> bool {
        self.admin
            .requests
            .values()
            .any(|v| matches!(v,AdminRequest::Read(k) if *k==r))
    }
    fn admin_read(&mut self, r: AdminRead) {
        if !self.admin.open || self.admin_loading(r) {
            return;
        }
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::Read(r));
        self.admin.errors.remove(r.key());
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if !self.admin.preview_hold {
                let data = self.admin_fixture(r);
                self.admin_result(id, Ok(data));
            }
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: r.query(),
            room: self.admin.scope.clone(),
            term: String::new(),
        });
    }
    pub(super) fn admin_event(&mut self, event: &Event) -> bool {
        match event {
            Event::Completed { id, data } => self.admin_result(*id, Ok(data.clone())),
            Event::Failed {
                id: Some(id),
                message,
            } => self.admin_result(*id, Err(message.clone())),
            Event::AdminRoomAvatar { name, bytes } => {
                self.set_form_avatar(name.clone(), bytes.clone());
                true
            }
            _ => false,
        }
    }
    fn admin_result(&mut self, id: u64, result: Result<Value, String>) -> bool {
        if self.admin.retired.remove(&id) {
            return true;
        }
        let Some(r) = self.admin.requests.remove(&id) else {
            return false;
        };
        match r {
            AdminRequest::Suspension(user) => {
                if let Ok(value) = result {
                    if let Some(suspended) = value["suspended"].as_bool() {
                        self.admin.suspensions.insert(user, suspended);
                    }
                }
                return true;
            }
            AdminRequest::Live { scope, ids } => {
                self.admin.live_request = None;
                // Un changement d'Espace entre-temps : la réponse ne compte
                // pas pour le nouvel Espace.
                if scope == self.admin_live_scope() {
                    if let Ok(value) = result {
                        let accounts = value["accounts"].as_array().cloned().unwrap_or_default();
                        if ids.is_empty() {
                            self.admin.live_accounts = accounts;
                        } else {
                            for fresh in accounts {
                                if let Some(id) = fresh["id"].as_str() {
                                    if let Some(old) = self
                                        .admin
                                        .live_accounts
                                        .iter_mut()
                                        .find(|account| account["id"] == id)
                                    {
                                        *old = fresh;
                                    }
                                }
                            }
                        }
                        self.admin.live_pending = self
                            .admin
                            .live_accounts
                            .iter()
                            .filter(|a| pending(a))
                            .count();
                    }
                }
                return true;
            }
            _ => {}
        }
        if !self.admin.open {
            return true;
        }
        match r {
            AdminRequest::Read(r) => match result {
                Err(e) => {
                    self.admin.errors.insert(r.key(), e);
                }
                Ok(v) => match r {
                    AdminRead::Accounts => {
                        self.admin.accounts = v["accounts"].as_array().cloned().unwrap_or_default();
                        if let Some(e) = v["admission_error"].as_str() {
                            self.admin.errors.insert("accounts", e.into());
                        }
                    }
                    AdminRead::Stats => self.admin.stats = v,
                    AdminRead::Health => self.admin.health = v,
                    AdminRead::Rooms => {
                        self.admin.rooms = v["rooms"].as_array().cloned().unwrap_or_default()
                    }
                },
            },
            AdminRequest::Hierarchy(space) => {
                if let Ok(value) = result {
                    let name = self
                        .rooms
                        .iter()
                        .find(|room| room.id == space)
                        .map(|room| room.name.clone())
                        .unwrap_or_default();
                    for (id, mut entry) in hierarchy_entries(&value, &space, &name) {
                        entry.avatar = entry.avatar.as_deref().and_then(|url| self.media_link(url));
                        self.admin.hierarchy.insert(id, entry);
                    }
                }
            }
            AdminRequest::Tokens => {
                self.admin.tokens_loading = false;
                match result {
                    Ok(value) => {
                        let reply = value["reply"].as_str().unwrap_or_default().to_owned();
                        self.admin.tokens = parse_token_list(&reply);
                        self.admin.tokens_unknown =
                            self.admin.tokens.is_empty() && !token_list_reports_empty(&reply);
                        self.admin.tokens_raw = false;
                        self.admin.tokens_reply = Some(reply);
                    }
                    Err(e) => {
                        self.admin.tokens_error = Some(e);
                        self.admin.tokens.clear();
                        self.admin.tokens_unknown = false;
                        self.admin.tokens_reply = None;
                    }
                }
            }
            AdminRequest::TokenCreate => {
                self.admin.token_busy = false;
                match result {
                    Ok(value) => {
                        let reply = value["reply"].as_str().unwrap_or_default();
                        let issued = extract_issued_token(reply);
                        if let Some(token) = &issued {
                            if !self.admin.tokens.iter().any(|seen| &seen.token == token) {
                                self.admin.tokens.push(TokenInfo::new(token.clone()));
                            }
                        }
                        // Le formulaire se referme sur un succès ; l'échec
                        // garde les champs pour corriger la durée.
                        self.admin.token_form = None;
                        self.admin.token_mode = TokenMode::Uses;
                        self.admin.token_summary.clear();
                        self.admin.token_form_error = None;
                        self.admin.token_notice = Some(t("admin.tokens.created").into());
                        self.admin.token_copied = issued;
                        // Le serveur reste la référence : la liste est
                        // relue, sans bloquer l'affichage du token créé.
                        #[cfg(debug_assertions)]
                        let preview = self.preview_mode;
                        #[cfg(not(debug_assertions))]
                        let preview = false;
                        if !preview && !self.admin.tokens_loading {
                            self.admin_tokens_read();
                        }
                    }
                    Err(e) => self.admin.token_form_error = Some(e),
                }
            }
            AdminRequest::TokenRevoke(token) => {
                self.admin.token_busy = false;
                match result {
                    Ok(_) => {
                        self.admin.tokens.retain(|seen| seen.token != token);
                        self.admin.tokens_unknown = false;
                        self.admin.token_confirm = None;
                        self.admin.token_notice = Some(t("admin.tokens.revoked").into());
                        // La liste du serveur fait foi après une suppression.
                        #[cfg(debug_assertions)]
                        let preview = self.preview_mode;
                        #[cfg(not(debug_assertions))]
                        let preview = false;
                        if !preview {
                            self.admin_tokens_read();
                        }
                    }
                    Err(e) => self.admin.token_form_error = Some(e),
                }
            }
            AdminRequest::Live { .. } | AdminRequest::Suspension(_) => {}
            AdminRequest::Delete(room) => {
                self.admin.deleting = false;
                match result {
                    Ok(v) => {
                        self.admin.rooms.retain(|r| r["id"] != room);
                        self.admin.confirm_room = None;
                        if v["partial_failures"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty())
                        {
                            self.admin
                                .errors
                                .insert("rooms", t("gpui.adminPartialLeave").into());
                        }
                        self.admin_read(AdminRead::Stats);
                    }
                    Err(e) => {
                        self.admin.errors.insert("rooms", e);
                    }
                }
            }
        }
        true
    }
    pub(super) fn admin_refresh(&mut self) {
        for r in [AdminRead::Stats, AdminRead::Accounts, AdminRead::Health] {
            self.admin_read(r);
        }
        self.admin_tokens_read();
        if self.admin.dialog == Some(AdminDialog::Rooms) {
            self.admin_read(AdminRead::Rooms);
        }
    }
    /// Ouvre (ou referme) le formulaire inline de création de token.
    pub(super) fn open_token_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.admin.token_form.is_some() {
            self.admin.token_form = None;
            self.admin.token_form_error = None;
            self.admin.token_mode = TokenMode::Uses;
            self.admin.token_summary.clear();
            cx.notify();
            return;
        }
        let uses = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let expiry = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("admin.tokens.maxAgePlaceholder")));
        self.admin.token_form = Some(TokenForm { uses, expiry });
        self.admin.token_mode = TokenMode::Uses;
        self.admin.token_summary =
            token_form_summary_in(crate::i18n::language(), self.admin.token_mode, "1", "");
        self.admin.token_form_error = None;
        self.admin.token_notice = None;
        cx.notify();
    }
    /// Envoie `!admin token issue …` d'après le mode choisi et son champ.
    pub(super) fn submit_token_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.admin.token_form else {
            return;
        };
        let uses = form.uses.read(cx).value().to_string();
        let expiry = form.expiry.read(cx).value().to_string();
        let command = match token_issue_command(self.admin.token_mode, &uses, &expiry) {
            Ok(command) => command,
            Err(kind) => {
                self.admin.token_form_error = Some(
                    t(if kind == "duration" {
                        "admin.tokens.invalidDuration"
                    } else {
                        "admin.tokens.invalidUses"
                    })
                    .into(),
                );
                cx.notify();
                return;
            }
        };
        self.admin_token_command(AdminRequest::TokenCreate, command);
        cx.notify();
    }
    /// Copie un token dans le presse-papiers (jamais de réseau).
    pub(super) fn copy_token(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(info) = self.admin.tokens.get(index) else {
            return;
        };
        let token = info.token.clone();
        cx.write_to_clipboard(ClipboardItem::new_string(token.clone()));
        self.admin.token_copied = Some(token);
        self.admin.token_notice = Some(t("admin.tokens.copied").into());
        cx.notify();
    }
    pub(super) fn ask_revoke_token(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(info) = self.admin.tokens.get(index) else {
            return;
        };
        let token = info.token.clone();
        self.admin.token_confirm = if self.admin.token_confirm.as_deref() == Some(token.as_str()) {
            None
        } else {
            Some(token)
        };
        self.admin.token_form_error = None;
        cx.notify();
    }
    /// `!admin token revoke <token>` — le token est validé avant d'entrer dans
    /// la commande (aucun caractère de séparation).
    pub(super) fn revoke_confirmed_token(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.admin.token_confirm.clone() else {
            return;
        };
        if !(4..=64).contains(&token.len())
            || !token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._~-".contains(c))
        {
            self.admin.token_form_error = Some(t("admin.tokens.invalidToken").into());
            cx.notify();
            return;
        }
        self.admin_token_command(
            AdminRequest::TokenRevoke(token.clone()),
            format!("!admin token revoke {token}"),
        );
        cx.notify();
    }
    fn admin_token_command(&mut self, request: AdminRequest, command: String) {
        if self.admin.token_busy {
            return;
        }
        self.admin.token_busy = true;
        self.admin.token_form_error = None;
        let id = self.next_request();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : le payload est consigné, la réponse est simulée.
            let _ = crate::config::private_write(
                &self
                    .backend
                    .directory
                    .join("preview-admin-token-action.json"),
                &serde_json::to_vec(&json!({ "command": command })).unwrap_or_default(),
            );
            let data = if matches!(request, AdminRequest::TokenCreate) {
                json!({ "reply": "New registration token issued: `previewToken42`. Never expires." })
            } else {
                json!({ "reply": "Token revoked successfully." })
            };
            self.admin.requests.insert(id, request);
            self.admin_result(id, Ok(data));
            return;
        }
        self.admin.requests.insert(id, request);
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::AdminCommand,
            room: String::new(),
            target: String::new(),
            fields: json!({ "command": command }),
        });
    }
    /// Ouvre le sélecteur d'image du salon en création. Pas d'éditeur de
    /// recadrage pour un salon, comme Tauri : l'image part telle quelle après
    /// la création (`changer_avatar_salon`).
    pub(super) fn pick_admin_avatar(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = cx;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let image = crate::image_crop::fixture(160, 160);
            let mut png = Vec::new();
            if image
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .is_ok()
            {
                let _ = crate::config::private_write(
                    &self.backend.directory.join("preview-admin-avatar.json"),
                    &serde_json::to_vec(&json!({ "name": "logo-preview.png", "bytes": png.len() }))
                        .unwrap_or_default(),
                );
                self.set_form_avatar("logo-preview.png".into(), png);
            }
            cx.notify();
            return;
        }
        let events = self.backend.events.clone();
        self.backend.runtime.spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter(t("gpui.ui.image_or_gif"), &["png", "jpg", "jpeg", "webp"])
                .pick_file()
                .await
            {
                let name = file.file_name();
                let bytes = file.read().await;
                let _ = events.send(Event::AdminRoomAvatar { name, bytes }).await;
            }
        });
    }
    pub(super) fn clear_admin_avatar(&mut self) {
        self.admin.form_avatar = None;
    }
    /// Décode l'aperçu une fois ; le téléversement réutilise les octets
    /// d'origine, plafonnés à 8 Mio.
    fn set_form_avatar(&mut self, name: String, bytes: Vec<u8>) {
        if bytes.len() > 8 * 1024 * 1024 {
            if let Some(overlay) = &mut self.overlay {
                overlay.error = Some(t("gpui.ui.media_too_large").into());
            }
            return;
        }
        let format = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => gpui::ImageFormat::Png,
            Ok(image::ImageFormat::Jpeg) => gpui::ImageFormat::Jpeg,
            Ok(image::ImageFormat::WebP) => gpui::ImageFormat::Webp,
            Ok(image::ImageFormat::Gif) => gpui::ImageFormat::Gif,
            _ => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.error = Some(t("gpui.ui.image_unreadable").into());
                }
                return;
            }
        };
        let mime = format!(
            "image/{}",
            match format {
                gpui::ImageFormat::Png => "png",
                gpui::ImageFormat::Jpeg => "jpeg",
                gpui::ImageFormat::Webp => "webp",
                _ => "gif",
            }
        );
        self.admin.form_avatar = Some(FormAvatar {
            name,
            preview: gpui::Image::from_bytes(format, bytes.clone()),
            bytes,
            mime,
        });
        if let Some(overlay) = &mut self.overlay {
            overlay.error = None;
        }
    }
    pub(super) fn admin_is_suspended(&self, user: &str) -> bool {
        self.admin.suspensions.get(user).copied().unwrap_or(false)
    }
    /// Pastille du compteur global, peinte sur le bouton serveur du rail et
    /// de l'en-tête, sans ouvrir le panneau.
    pub(super) fn admin_badge(&self, id: &str) -> Option<AnyElement> {
        let count = self.admin.live_pending;
        (count > 0).then(|| {
            div()
                .absolute()
                .top(px(1.))
                .right(px(1.))
                .min_w(px(16.))
                .h(px(16.))
                .px(px(4.))
                .rounded_full()
                .bg(self.palette.error)
                .text_color(self.palette.on_error)
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(count.to_string())
                .child(self.record_bounds(&format!("{id}-badge")))
                .into_any_element()
        })
    }
    fn admin_live_scope(&self) -> String {
        self.preferences
            .active_space
            .clone()
            .filter(|space| space != "@dm")
            .unwrap_or_default()
    }
    /// Suit les inscriptions hors panneau : découverte à la connexion,
    /// re-vérification des suspensions toutes les 2 min, découverte complète
    /// horaire. Le panneau ouvert garde ses propres requêtes.
    pub(super) fn watch_admissions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.admin.live_generation += 1;
        let generation = self.admin.live_generation;
        self.admin.live_ticks = 0;
        if !self.server_admin() {
            self.admin.live_pending = 0;
            return;
        }
        // Les avis antérieurs au suivi ne doivent pas relancer une découverte.
        self.admin.notices_since = chrono::Utc::now().timestamp_millis() - 60_000;
        self.admin.notice_refresh = false;
        self.admin_live_read(true);
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(120))
                    .await;
                let keep = view
                    .update(cx, |this, cx| {
                        if !this.server_admin() || this.admin.live_generation != generation {
                            return false;
                        }
                        this.admin.live_ticks += 1;
                        let hourly = this.admin.live_ticks % 30 == 0;
                        this.admin_live_read(hourly);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }
    fn admin_live_read(&mut self, full: bool) {
        if !self.server_admin() || self.admin.live_request.is_some() {
            return;
        }
        let scope = self.admin_live_scope();
        let ids: Vec<String> = self
            .admin
            .live_accounts
            .iter()
            .filter_map(|account| account["id"].as_str().map(str::to_owned))
            .collect();
        let full = full || ids.is_empty();
        let id = self.next_request();
        self.admin.live_request = Some(id);
        self.admin.requests.insert(
            id,
            AdminRequest::Live {
                scope: scope.clone(),
                ids: if full { Vec::new() } else { ids.clone() },
            },
        );
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let data = if full {
                self.admin_fixture(AdminRead::Accounts)
            } else {
                let recheck =
                    std::fs::read(self.backend.directory.join("preview-admin-recheck.json"))
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                recheck.unwrap_or_else(|| json!({ "accounts": self.admin.live_accounts }))
            };
            self.admin_result(id, Ok(data));
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: if full {
                Query::AdminAccounts
            } else {
                Query::AdminRecheck
            },
            room: scope,
            term: ids.join(","),
        });
    }
    /// Avis d'inscription posté par le robot dans le salon d'administration :
    /// une découverte complète, regroupée, deux secondes après le premier.
    pub(super) fn admin_notice(
        &mut self,
        timeline: &FilSalon,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.server_admin() || self.admin_room() != Some(timeline.salon.as_str()) {
            return;
        }
        let mut spotted = false;
        for message in &timeline.messages {
            if message.ts < self.admin.notices_since
                || self.admin.notices_seen.contains(&message.event_id)
            {
                continue;
            }
            if notice_user(&message.text, &message.sender_id).is_none() {
                continue;
            }
            self.admin.notices_seen.insert(message.event_id.clone());
            spotted = true;
        }
        while self.admin.notices_seen.len() > 256 {
            self.admin.notices_seen.pop_first();
        }
        if !spotted || self.admin.notice_refresh {
            return;
        }
        self.admin.notice_refresh = true;
        let generation = self.admin.live_generation;
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = view.update(cx, |this, cx| {
                this.admin.notice_refresh = false;
                if this.server_admin() && this.admin.live_generation == generation {
                    this.admin_live_read(true);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// État de suspension lu à l'ouverture du menu d'un membre, pour que
    /// « Suspendre » devienne « Réactiver ».
    pub(super) fn admin_member_suspension(&mut self, user: String) {
        if !self.server_admin() || self.admin.suspensions.contains_key(&user) {
            return;
        }
        let id = self.next_request();
        self.admin
            .requests
            .insert(id, AdminRequest::Suspension(user.clone()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.admin.requests.remove(&id);
            let suspended = std::fs::read(
                self.backend
                    .directory
                    .join("preview-admin-suspensions.json"),
            )
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value.get(user.as_str()).and_then(Value::as_bool));
            if let Some(suspended) = suspended {
                self.admin.suspensions.insert(user, suspended);
            }
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::AdminSuspension,
            room: String::new(),
            term: user,
        });
    }
    fn admin_read_hierarchy(&mut self) {
        if !self.admin.open || self.admin.dialog != Some(AdminDialog::Rooms) {
            return;
        }
        let spaces: Vec<(String, String)> = self
            .rooms
            .iter()
            .filter(|room| room.is_space && room.membership != "invite")
            .map(|room| (room.id.clone(), room.name.clone()))
            .collect();
        for (space, _) in spaces {
            if !self.admin.hierarchy_requested.insert(space.clone()) {
                continue;
            }
            let id = self.next_request();
            self.admin
                .requests
                .insert(id, AdminRequest::Hierarchy(space.clone()));
            #[cfg(debug_assertions)]
            if self.preview_mode {
                let data = std::fs::read(
                    self.backend
                        .directory
                        .join(format!("preview-admin-hierarchy-{space}.json")),
                )
                .ok()
                .or_else(|| {
                    std::fs::read(self.backend.directory.join("preview-admin-hierarchy.json")).ok()
                })
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .unwrap_or_else(|| json!({"rooms":[]}));
                self.admin_result(id, Ok(data));
                continue;
            }
            self.backend.dispatch(Action::Query {
                id,
                kind: Query::SpaceHierarchy,
                room: space,
                term: String::new(),
            });
        }
    }
    fn admin_tokens_read(&mut self) {
        if !self.admin.open || self.admin.tokens_loading {
            return;
        }
        self.admin.tokens_loading = true;
        self.admin.tokens_error = None;
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::Tokens);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let reply = std::fs::read_to_string(
                self.backend.directory.join("preview-admin-tokens.txt"),
            )
            .unwrap_or_else(|_| {
                "Found 2 registration tokens:\n- `r10tL4u3PLUsmZQd` --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.\n- `yRxjBs3nJegeaXFy` --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.\n".into()
            });
            self.admin_result(id, Ok(json!({ "reply": reply })));
            return;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::AdminCommand,
            room: String::new(),
            target: String::new(),
            fields: json!({ "command": "!admin token list" }),
        });
    }
    pub(super) fn open_admin_dialog(
        &mut self,
        d: AdminDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admin.open || !self.server_admin() {
            return;
        }
        self.admin.dialog = Some(d);
        self.admin.room_list = None;
        self.admin.room_rows.clear();
        self.admin.confirm_room = None;
        self.admin.room_filter.clear();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if d == AdminDialog::Rooms {
                t("admin.actions.searchRooms")
            } else {
                t("members.search")
            })
        });
        self.admin.search_subscription =
            Some(cx.subscribe(&search, |this, _, _: &InputEvent, cx| {
                this.admin.confirm_room = None;
                cx.notify();
            }));
        self.admin.search = Some(search);
        self.admin_read(if d == AdminDialog::Rooms {
            AdminRead::Rooms
        } else {
            AdminRead::Accounts
        });
        if d == AdminDialog::Rooms {
            self.admin_read_hierarchy();
        }
        cx.notify();
    }
    pub(super) fn open_admin_form(
        &mut self,
        k: FormKind,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.admin.open || !self.server_admin() {
            return;
        }
        let create = matches!(k, FormKind::CreateRoom);
        self.open_form(k, target, window, cx);
        if create {
            self.admin.form_avatar = None;
            if let Some(o) = &mut self.overlay {
                // Comme Tauri : le salon naît dans l'Espace actif, y est lié et
                // ses membres sont invités. Le `room` du formulaire est déjà
                // l'Espace actif (`open_form`) ; on ne l'efface donc plus.
                o.title = t("channels.createTitle").into();
                o.flags.insert("public", true);
                o.flags.insert("encrypted", false);
                o.flags.remove("library");
                if o.room.is_empty() && self.rooms.iter().any(|r| r.is_space) {
                    o.error = Some(t("gpui.adminCreateNeedsSpace").into());
                }
            }
        }
    }
    pub(super) fn admin_close_level(&mut self) -> bool {
        if !self.admin.open {
            return false;
        }
        if self.admin.deleting
            || self.overlay.as_ref().is_some_and(|o| {
                o.request.is_some()
                    && matches!(
                        o.kind,
                        OverlayKind::Form(
                            FormKind::AdminAccount(_)
                                | FormKind::CreateRoom
                                | FormKind::AdminCommand
                        )
                    )
            })
        {
            return true;
        }
        if self.overlay.is_none() {
            if self.admin.dialog.take().is_some() {
                self.admin.search = None;
                self.admin.search_subscription = None;
            } else {
                self.close_admin();
            }
            return true;
        }
        false
    }
    pub(super) fn admin_outside(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.admin.open || self.admin.dialog.is_some() || self.overlay.is_some() {
            return;
        }
        let b = self.module_bounds.borrow();
        let inside = ["admin-panel", "header-admin", "rail-admin"]
            .iter()
            .any(|k| b.get(*k).is_some_and(|b| b.contains(&pos)));
        drop(b);
        if !inside {
            self.close_admin();
            cx.notify();
        }
    }
    /// Nom du serveur local (domaine du compte), pour distinguer une salle
    /// créée ici d'une salle fédérée.
    fn admin_local_server(&self) -> String {
        self.user_id()
            .split_once(':')
            .map(|(_, domain)| domain.to_owned())
            .filter(|domain| !domain.is_empty())
            .unwrap_or_else(|| self.preferences.server.clone())
    }
    pub(super) fn confirm_admin_room(&mut self, room: String) {
        if !self.admin.open || !self.server_admin() || self.admin.deleting {
            return;
        }
        if !classify_rooms(
            &self.admin.rooms,
            &self.rooms,
            self.admin_room(),
            &self.admin.hierarchy,
            &self.admin_local_server(),
        )
        .iter()
        .any(|r| r.id == room && r.shape != "dm")
        {
            return;
        }
        let id = self.next_request();
        self.admin.deleting = true;
        self.admin.errors.remove("rooms");
        self.admin
            .requests
            .insert(id, AdminRequest::Delete(room.clone()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_admin_action("delete-room", &room, "", json!({"confirmed":true}));
            self.admin_result(id, Ok(json!({"deleted_room":room})));
            return;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::AdminDeleteRoom,
            room: String::new(),
            target: room,
            fields: json!({"confirmed":true}),
        });
    }
    #[cfg(debug_assertions)]
    fn admin_fixture(&self, r: AdminRead) -> Value {
        if let Some(v) = std::fs::read(
            self.backend
                .directory
                .join(format!("preview-admin-{}.json", r.key())),
        )
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        {
            return v;
        }
        match r {
            AdminRead::Accounts => {
                json!({"accounts":(0..self.admin.preview_count.max(8)).map(|i|json!({"id":if i==0{self.user_id().to_owned()}else{format!("@membre{i:04}:sion.test")},"admin":i<2,"inactive":false,"suspended":i==2,"isolated":i==3})).collect::<Vec<_>>()})
            }
            AdminRead::Stats => {
                json!({"version":{"name":"Continuwuity","version":"0.5.0"},"users":{"count":1512},"total_rooms":21,"errors":[]})
            }
            AdminRead::Health => json!({"uptime":"2 jours, 14 heures","ram":"128 MiB"}),
            AdminRead::Rooms => {
                json!({"rooms":self.rooms.iter().map(|r|json!({"id":r.id,"name":r.name,"room_type":if r.is_space{"m.space"}else if r.is_soundboard{"com.sion.board"}else{""}})).chain([json!({"id":"!unknown:sion.test","name":null}),json!({"id":"!library:sion.test","name":"Bibliothèque commune","room_type":"com.sion.board"})]).collect::<Vec<_>>()})
            }
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn preview_admin_action(
        &mut self,
        action: &str,
        target: &str,
        room: &str,
        fields: Value,
    ) {
        if action == "create-room" {
            if let Some(mut created) = self.rooms.first().cloned() {
                created.id = "!created:sion.test".into();
                created.name = fields["name"].as_str().unwrap_or_default().into();
                created.has_voice = fields["voice"] == true;
                created.is_dm = false;
                created.is_space = false;
                created.is_soundboard = false;
                self.rooms.push(created);
            }
        } else if let Some(a) = self.admin.accounts.iter_mut().find(|a| a["id"] == target) {
            match action {
                "promote" => a["admin"] = json!(true),
                "demote" => a["admin"] = json!(false),
                "deactivate" => a["inactive"] = json!(true),
                "approve" => {
                    a["suspended"] = json!(false);
                    a["isolated"] = json!(false);
                }
                _ => {}
            }
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-admin-accounts.json"),
                &serde_json::to_vec(&json!({"accounts":self.admin.accounts})).unwrap(),
            );
        }
        let _ = crate::config::private_write(
            &self.backend.directory.join("preview-admin-action.json"),
            &serde_json::to_vec(
                &json!({"action":action,"target":target,"room":room,"fields":fields}),
            )
            .unwrap(),
        );
    }

    fn admin_card(&self, id: &str) -> Stateful<Div> {
        div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .rounded(px(16.))
            .bg(self.palette.card)
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(self.record_bounds(id))
    }
    fn admin_label(&self, label: &str) -> Div {
        div()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.palette.muted)
            .mb(px(10.))
            .child(label.to_uppercase())
    }
    fn admin_stat(
        &self,
        id: &str,
        label: &str,
        value: String,
        action: Option<UiAction>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut d = div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .px(px(4.))
            .py(px(5.))
            .rounded(px(8.))
            .text_size(px(12.));
        if let Some(a) = action {
            d = d
                .cursor_pointer()
                .hover(|s| s.bg(self.palette.high))
                .on_click(cx.listener(move |this, _, window, cx| this.act(a.clone(), window, cx)));
        }
        d.child(
            div()
                .min_w_0()
                .text_color(self.palette.muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .max_w(px(138.))
                .text_ellipsis()
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(self.record_bounds(id))
        .into_any_element()
    }
    fn admin_scope_text(&self) -> AnyElement {
        let scope = self.admin.scope.clone();
        if let Some(name) = self
            .rooms
            .iter()
            .find(|room| room.id == scope)
            .map(|room| room.name.clone())
        {
            return div()
                .px_2()
                .text_size(px(11.))
                .text_color(self.palette.muted)
                .child(t_args("spaces.approvalScope", &[("name", name)]))
                .into_any_element();
        }
        if self.rooms.iter().any(|room| room.is_space) {
            return div()
                .px_2()
                .text_size(px(11.))
                .text_color(self.palette.error)
                .child(t("gpui.adminNoActiveSpace"))
                .into_any_element();
        }
        div().into_any_element()
    }
    pub(super) fn render_admin_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut actions = self
            .admin_card("admin-actions")
            .px(px(12.))
            .py(px(10.))
            .gap(px(6.));
        for (id, label, icon, a) in [
            (
                "admin-create",
                t("admin.actions.createRoom"),
                IconName::Plus,
                UiAction::AdminForm(FormKind::CreateRoom, String::new()),
            ),
            (
                "admin-rooms",
                t("admin.actions.manageRooms"),
                IconName::Server,
                UiAction::AdminDialog(AdminDialog::Rooms),
            ),
            (
                "admin-permissions",
                t("admin.actions.permissions"),
                IconName::Shield,
                UiAction::AdminDialog(AdminDialog::Permissions),
            ),
        ] {
            actions = actions.child(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.act(a.clone(), window, cx)),
                    )
                    .relative()
                    .w_full()
                    .h(px(40.))
                    .px(px(12.))
                    .gap(px(10.))
                    .justify_start()
                    .rounded(px(12.))
                    .bg(p.high)
                    .text_color(p.muted)
                    .text_size(px(12.))
                    .hover(|s| s.bg(p.accent_container))
                    .child(Icon::new(icon).size(px(16.)))
                    .child(label)
                    .child(self.record_bounds(id)),
            );
        }
        let indices: Vec<_> = self
            .admin
            .accounts
            .iter()
            .enumerate()
            .filter_map(|(i, a)| pending(a).then_some(i))
            .collect();
        let mut approvals = self.admin_card("admin-pending").px(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.))
                .mb(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.admin_label(t("admin.pending.title")).mb_0())
                        .when(!indices.is_empty(), |d| {
                            d.child(
                                div()
                                    .rounded(px(10.))
                                    .px(px(7.))
                                    .text_size(px(10.))
                                    .bg(p.error)
                                    .text_color(rgb(0xffffff))
                                    .child(indices.len().to_string()),
                            )
                        }),
                )
                .child(
                    self.icon_control(
                        "admin-refresh",
                        IconName::RefreshCw,
                        UiAction::AdminRefresh,
                        cx,
                    )
                    .relative()
                    .size(px(24.))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("admin.pending.refresh"))
                            .build(window, cx)
                    })
                    .child(self.record_bounds("admin-refresh")),
                ),
        );
        if let Some(e) = self.admin.errors.get("accounts") {
            approvals = approvals.child(
                div()
                    .px_2()
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        if indices.is_empty() {
            approvals = approvals.child(
                div()
                    .py(px(12.))
                    .px_2()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(if self.admin_loading(AdminRead::Accounts) {
                        t("gpui.ui.loading")
                    } else {
                        t("admin.pending.none")
                    }),
            );
        } else {
            let n = indices.len();
            let entity = cx.entity();
            approvals = approvals.child(
                uniform_list("admin-pending-list", n, move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|i| this.admin_account_row(indices[i], true, false, cx))
                            .collect::<Vec<_>>()
                    })
                })
                .h(px(n.min(6) as f32 * 52.)),
            );
        }
        let mut tokens = self.admin_card("admin-tokens").px(px(8.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(8.))
                .mb(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.admin_label(t("admin.tokens.title")).mb_0())
                        .when(!self.admin.tokens.is_empty(), |d| {
                            d.child(
                                div()
                                    .rounded(px(10.))
                                    .px(px(7.))
                                    .text_size(px(10.))
                                    .bg(p.accent_container)
                                    .text_color(p.on_accent_container)
                                    .child(self.admin.tokens.len().to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .id("admin-token-create")
                                .relative()
                                .size(px(24.))
                                .rounded(px(12.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.high))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_token_form(window, cx)
                                }))
                                .tooltip(|window, cx| {
                                    gpui_component::tooltip::Tooltip::new(t("admin.tokens.create"))
                                        .build(window, cx)
                                })
                                .child(Icon::new(IconName::Plus).size(px(14.)))
                                .child(self.record_bounds("admin-token-create")),
                        )
                        .child(
                            self.icon_control(
                                "admin-tokens-refresh",
                                IconName::RefreshCw,
                                UiAction::AdminRefresh,
                                cx,
                            )
                            .relative()
                            .size(px(24.))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(t("admin.tokens.refresh"))
                                    .build(window, cx)
                            })
                            .child(self.record_bounds("admin-tokens-refresh")),
                        ),
                ),
        );
        // Explication toujours visible : le régime d'inscription dépend de la
        // présence d'au moins un token actif.
        tokens = tokens.child(
            div()
                .relative()
                .mx(px(8.))
                .mb(px(6.))
                .text_size(px(11.))
                .text_color(p.muted)
                .child(t("admin.tokens.explanation"))
                .child(self.record_bounds("admin-token-explanation")),
        );
        if let Some(form) = &self.admin.token_form {
            let uses_value = form.uses.read(cx).value().to_string();
            let expiry_value = form.expiry.read(cx).value().to_string();
            let summary = token_form_summary_in(
                crate::i18n::language(),
                self.admin.token_mode,
                &uses_value,
                &expiry_value,
            );
            self.admin.token_summary = summary.clone();
            let mut panel = div()
                .mx(px(8.))
                .mb(px(8.))
                .p(px(8.))
                .rounded(px(10.))
                .bg(p.high)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("admin.tokens.createTitle")),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(t("admin.tokens.expiryMode")),
                );
            // Quatre modes exclusifs : le serveur n'en accepte qu'un
            // (`TokenExpires`, groupe clap `required` + `multiple = false`).
            let mut segments = div().flex().flex_wrap().gap(px(4.));
            for (mode, label) in [
                (TokenMode::Uses, t("admin.tokens.modeUses")),
                (TokenMode::SingleUse, t("admin.tokens.modeOnce")),
                (TokenMode::Duration, t("admin.tokens.modeDuration")),
                (TokenMode::Immortal, t("admin.tokens.modeImmortal")),
            ] {
                let selected = self.admin.token_mode == mode;
                let key = format!("admin-token-mode-{}", mode.key());
                segments = segments.child(
                    div()
                        .id(SharedString::from(key.clone()))
                        .relative()
                        .w(relative(0.48))
                        .h(px(24.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(10.))
                        .when(selected, |d| d.bg(p.accent).text_color(p.on_accent))
                        .when(!selected, |d| {
                            d.bg(p.card).text_color(p.muted).hover(|s| s.bg(p.highest))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.admin.token_mode = mode;
                            this.admin.token_form_error = None;
                            this.admin.token_summary = String::new();
                            cx.notify();
                        }))
                        .child(label)
                        .child(self.record_bounds(&key)),
                );
            }
            panel = panel.child(segments).child(
                div()
                    .text_size(px(10.))
                    .text_color(p.muted)
                    .child(t("admin.tokens.oneLimitHelp")),
            );
            panel = match self.admin.token_mode {
                TokenMode::Uses => panel
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("admin.tokens.uses")),
                    )
                    .child(
                        div()
                            .relative()
                            .child(Input::new(&form.uses).w_full())
                            .child(self.record_bounds("admin-token-uses")),
                    ),
                TokenMode::Duration => panel
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("admin.tokens.maxAge")),
                    )
                    .child(
                        div()
                            .relative()
                            .child(Input::new(&form.expiry).w_full())
                            .child(self.record_bounds("admin-token-expiry")),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("admin.tokens.durationHelp")),
                    ),
                TokenMode::SingleUse => panel.child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(t("admin.tokens.modeOnceHelp")),
                ),
                TokenMode::Immortal => panel.child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(t("admin.tokens.modeImmortalHelp")),
                ),
            };
            if !summary.is_empty() {
                panel = panel.child(
                    div()
                        .relative()
                        .text_size(px(10.))
                        .text_color(p.accent)
                        .child(summary)
                        .child(self.record_bounds("admin-token-summary")),
                );
            }
            if let Some(error) = &self.admin.token_form_error {
                panel = panel.child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.error)
                        .child(error.clone()),
                );
            }
            tokens = tokens.child(
                panel.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("admin-token-cancel")
                                .relative()
                                .px(px(10.))
                                .h(px(26.))
                                .rounded(px(13.))
                                .bg(p.card)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.admin.token_form = None;
                                    this.admin.token_form_error = None;
                                    this.admin.token_mode = TokenMode::Uses;
                                    this.admin.token_summary.clear();
                                    cx.notify();
                                }))
                                .child(t("auth.cancel"))
                                .child(self.record_bounds("admin-token-cancel")),
                        )
                        .child(
                            div()
                                .id("admin-token-submit")
                                .relative()
                                .px(px(10.))
                                .h(px(26.))
                                .rounded(px(13.))
                                .bg(p.accent)
                                .text_color(p.on_accent)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .text_size(px(11.))
                                .when(self.admin.token_busy, |d| d.opacity(0.5))
                                .on_click(cx.listener(|this, _, _, cx| this.submit_token_form(cx)))
                                .child(t("admin.tokens.issue"))
                                .child(self.record_bounds("admin-token-submit")),
                        ),
                ),
            );
        }
        if let Some(notice) = &self.admin.token_notice {
            tokens = tokens.child(
                div()
                    .mx(px(8.))
                    .mb(px(6.))
                    .text_size(px(11.))
                    .text_color(p.accent)
                    .child(notice.clone()),
            );
        }
        // Bandeau d'état : « ouverte » seulement si la liste a été lue et
        // qu'elle est explicitement vide ; une réponse illisible reste
        // « inconnue » et ne prétend jamais que l'inscription est ouverte.
        if let Some(error) = &self.admin.tokens_error {
            tokens = tokens.child(
                div()
                    .px_2()
                    .py(px(6.))
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(format!("{} — {error}", t("admin.tokens.error"))),
            );
        } else if self.admin.tokens_loading && self.admin.tokens_reply.is_none() {
            tokens = tokens.child(
                div()
                    .py(px(10.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("gpui.ui.loading")),
            );
        } else if !self.admin.tokens.is_empty() {
            tokens = tokens.child(
                div()
                    .relative()
                    .mx(px(8.))
                    .mb(px(8.))
                    .p(px(8.))
                    .rounded(px(10.))
                    .bg(p.accent_container)
                    .text_color(p.on_accent_container)
                    .text_size(px(11.))
                    .child(t("admin.tokens.limitedBanner"))
                    .child(self.record_bounds("admin-tokens-limit")),
            );
        } else if self.admin.tokens_unknown {
            let mut unknown = div()
                .relative()
                .mx(px(8.))
                .mb(px(8.))
                .p(px(8.))
                .rounded(px(10.))
                .bg(p.error_container)
                .text_color(p.error)
                .text_size(px(11.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(t("admin.tokens.unknownBanner"))
                .child(
                    div()
                        .id("admin-tokens-raw-toggle")
                        .relative()
                        .cursor_pointer()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.admin.tokens_raw = !this.admin.tokens_raw;
                            cx.notify();
                        }))
                        .child(t("admin.tokens.showRaw"))
                        .child(self.record_bounds("admin-tokens-raw-toggle")),
                )
                .child(self.record_bounds("admin-tokens-unknown"));
            if self.admin.tokens_raw {
                unknown = unknown.child(
                    div()
                        .relative()
                        .p(px(6.))
                        .rounded(px(8.))
                        .bg(p.card)
                        .text_color(p.text)
                        .font_family("monospace")
                        .text_size(px(10.))
                        .child(self.admin.tokens_reply.clone().unwrap_or_default())
                        .child(self.record_bounds("admin-tokens-raw-reply")),
                );
            }
            tokens = tokens.child(unknown);
        } else if self.admin.tokens_reply.is_some() {
            // Liste lue avec succès et vide : seule preuve d'une inscription
            // ouverte.
            tokens = tokens.child(
                div()
                    .relative()
                    .px_2()
                    .py(px(10.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("admin.tokens.openBanner"))
                    .child(self.record_bounds("admin-tokens-open")),
            );
        }
        for (index, token) in self.admin.tokens.iter().enumerate() {
            let parts = token_detail_parts(token);
            tokens = tokens.child(
                div()
                    .relative()
                    .mx(px(8.))
                    .mb(px(4.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(12.))
                    .bg(p.high)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family("monospace")
                                    .text_size(px(11.))
                                    .text_ellipsis()
                                    .child(token.token.clone()),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("admin-token-copy-{index}")))
                                    .relative()
                                    .size(px(22.))
                                    .rounded(px(11.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.card))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.copy_token(index, cx)
                                        }),
                                    )
                                    .tooltip(|window, cx| {
                                        gpui_component::tooltip::Tooltip::new(t(
                                            "admin.tokens.copy",
                                        ))
                                        .build(window, cx)
                                    })
                                    .child(Icon::new(IconName::Copy).size(px(12.)))
                                    .child(
                                        self.record_bounds(&format!("admin-token-copy-{index}")),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("admin-token-revoke-{index}")))
                                    .relative()
                                    .size(px(22.))
                                    .rounded(px(11.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.error_container))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ask_revoke_token(index, cx)
                                    }))
                                    .tooltip(|window, cx| {
                                        gpui_component::tooltip::Tooltip::new(t(
                                            "admin.tokens.revoke",
                                        ))
                                        .build(window, cx)
                                    })
                                    .child(Icon::new(IconName::Trash).size(px(12.)))
                                    .child(
                                        self.record_bounds(&format!("admin-token-revoke-{index}")),
                                    ),
                            ),
                    )
                    .when(!parts.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(6.))
                                .gap_y(px(2.))
                                .text_size(px(10.))
                                .text_color(p.muted)
                                .children(parts.iter().enumerate().map(|(part_index, part)| {
                                    div()
                                        .relative()
                                        .whitespace_nowrap()
                                        .child(part.clone())
                                        .child(self.record_bounds(&format!(
                                            "admin-token-{index}-detail-{part_index}"
                                        )))
                                })),
                        )
                    })
                    .child(self.record_bounds(&format!("admin-token-{index}"))),
            );
            if self.admin.token_confirm.as_deref() == Some(token.token.as_str()) {
                tokens = tokens.child(
                    div()
                        .relative()
                        .mx(px(8.))
                        .mb(px(6.))
                        .p(px(8.))
                        .rounded(px(10.))
                        .bg(p.error_container)
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .child(t("admin.tokens.confirmRevoke")),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .id("admin-token-revoke-cancel")
                                        .relative()
                                        .px(px(10.))
                                        .h(px(24.))
                                        .rounded(px(12.))
                                        .bg(p.card)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.admin.token_confirm = None;
                                            cx.notify();
                                        }))
                                        .child(t("auth.cancel"))
                                        .child(self.record_bounds("admin-token-revoke-cancel")),
                                )
                                .child(
                                    div()
                                        .id("admin-token-revoke-confirm")
                                        .relative()
                                        .px(px(10.))
                                        .h(px(24.))
                                        .rounded(px(12.))
                                        .bg(p.error)
                                        .text_color(rgb(0xffffff))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .text_size(px(11.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.revoke_confirmed_token(cx)
                                        }))
                                        .child(t("admin.tokens.revoke"))
                                        .child(self.record_bounds("admin-token-revoke-confirm")),
                                ),
                        )
                        .child(self.record_bounds("admin-token-confirmation")),
                );
            }
        }
        let stats = self.admin.stats.clone();
        let health = self.admin.health.clone();
        let loading = self.admin_loading(AdminRead::Stats);
        let count = |v: &Value| {
            v.as_u64()
                .map(|n| n.to_string())
                .unwrap_or_else(|| if loading { "…" } else { "N/A" }.into())
        };
        let users = self
            .admin_card("admin-users-card")
            .child(self.admin_label(t("admin.users.title")))
            .child(self.admin_stat(
                "admin-connected",
                t("admin.users.connected"),
                "N/A".into(),
                None,
                cx,
            ))
            .child(self.admin_stat(
                "admin-registered",
                t("admin.users.registered"),
                count(&stats["users"]["count"]),
                Some(UiAction::AdminDialog(AdminDialog::Users)),
                cx,
            ));
        let rooms = self
            .admin_card("admin-rooms-card")
            .child(self.admin_label(t("admin.rooms.title")))
            .child(
                self.admin_stat(
                    "admin-voice-count",
                    t("admin.rooms.voice"),
                    self.rooms
                        .iter()
                        .filter(|r| r.has_voice)
                        .count()
                        .to_string(),
                    None,
                    cx,
                ),
            )
            .child(
                self.admin_stat(
                    "admin-text-count",
                    t("admin.rooms.text"),
                    self.rooms
                        .iter()
                        .filter(|r| !r.has_voice)
                        .count()
                        .to_string(),
                    None,
                    cx,
                ),
            )
            .child(self.admin_stat(
                "admin-total-count",
                t("admin.rooms.total"),
                count(&stats["total_rooms"]),
                None,
                cx,
            ));
        let version = if stats["version"].is_object() {
            format!(
                "{} {}",
                stats["version"]["name"].as_str().unwrap_or_default(),
                stats["version"]["version"].as_str().unwrap_or_default()
            )
        } else {
            if loading { "…" } else { "N/A" }.into()
        };
        let mut server = self
            .admin_card("admin-server-card")
            .child(self.admin_label(t("admin.server.title")))
            .child(self.admin_stat(
                "admin-version",
                t("admin.server.version"),
                version,
                None,
                cx,
            ));
        for (id, label, key) in [
            ("admin-uptime", "admin.server.uptime", "uptime"),
            ("admin-memory", "admin.server.ram", "ram"),
        ] {
            let value = health[key]
                .as_str()
                .unwrap_or(if self.admin_loading(AdminRead::Health) {
                    "…"
                } else {
                    "N/A"
                })
                .to_owned();
            server = server.child(self.admin_stat(id, t(label), value, None, cx));
        }
        if stats["errors"].as_array().is_some_and(|a| !a.is_empty()) {
            server = server.child(
                div()
                    .mt_2()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .child(t("gpui.adminStatsPartial")),
            );
        }
        for k in ["stats", "health"] {
            if let Some(e) = self.admin.errors.get(k) {
                server = server.child(
                    div()
                        .mt_2()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
        }
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(20.))
            .px(px(20.))
            .pb(px(16.))
            .flex_shrink_0()
            .child(Icon::new(IconName::Settings).size(px(16.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("admin.title")),
            );
        if let Some(room) = self.admin_room() {
            header = header.child(
                self.icon_control(
                    "open-admin-room",
                    IconName::MessageCircle,
                    UiAction::Room(room.into()),
                    cx,
                )
                .relative()
                .size(px(20.))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("gpui.adminOpenRoom")).build(window, cx)
                })
                .child(self.record_bounds("open-admin-room")),
            );
        }
        header = header.child(
            self.icon_control("close-admin", IconName::X, UiAction::Close, cx)
                .relative()
                .size(px(20.))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("chat.close")).build(window, cx)
                })
                .child(self.record_bounds("close-admin")),
        );
        div()
            .id("admin-panel-root")
            .relative()
            .w(px(if f32::from(window.viewport_size().width) < 700. {
                f32::from(window.viewport_size().width)
            } else {
                280.
            }))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            // Le panneau est une fenêtre : la molette ne doit pas atteindre le
            // fil ou la liste derrière, seules ses propres zones défilent.
            .occlude()
            .child(self.record_bounds("admin-panel"))
            .child(header)
            .child(
                self.with_scrollbar(
                    "admin",
                    ScrollbarAxis::Vertical,
                    div()
                        .id("admin-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(12.))
                        .pb(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(actions)
                        .child(
                            div()
                                .id("admin-more-row")
                                .relative()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .child(self.admin_label(t("gpui.adminMore")).mb_0())
                                .child(self.action_menu(
                                    "admin-more",
                                    vec![(
                                        t("gpui.ui.run_an_administration_command").into(),
                                        UiAction::AdminForm(FormKind::AdminCommand, String::new()),
                                    )],
                                    cx,
                                ))
                                .child(self.record_bounds("admin-more-row")),
                        )
                        .child(self.admin_scope_text())
                        .child(approvals)
                        .child(tokens)
                        .child(users)
                        .child(rooms)
                        .child(server),
                ),
            )
            .into_any_element()
    }
    fn admin_account_row(
        &self,
        index: usize,
        admission: bool,
        permissions: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(a) = self.admin.accounts.get(index) else {
            return div()
                .h(px(if admission { 52. } else { 64. }))
                .into_any_element();
        };
        let p = self.palette;
        let id = a["id"].as_str().unwrap_or_default().to_owned();
        let mut body =
            div()
                .size_full()
                .rounded(px(12.))
                .bg(p.high)
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .text_ellipsis()
                                .child(local_name(&id).to_owned())
                                .when(a["admin"] == true, |d| {
                                    d.child(
                                        div()
                                            .relative()
                                            .ml_1()
                                            .px_1()
                                            .rounded(px(6.))
                                            .text_size(px(9.))
                                            .font_weight(FontWeight::BOLD)
                                            .bg(p.accent)
                                            .text_color(p.on_accent)
                                            .child("ADMIN")
                                            .child(self.record_bounds(&format!(
                                                "admin-admin-badge-{index}"
                                            ))),
                                    )
                                })
                                .when(admission, |d| {
                                    d.child(
                                        div()
                                            .ml_1()
                                            .px_1()
                                            .rounded(px(6.))
                                            .text_size(px(9.))
                                            .bg(if a["suspended"] == true {
                                                p.error_container
                                            } else {
                                                p.secondary_container
                                            })
                                            .child(t(if a["suspended"] == true {
                                                "admin.pending.badgeSuspended"
                                            } else {
                                                "admin.pending.badgeToken"
                                            })),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.outline)
                                .text_ellipsis()
                                .child(id.clone()),
                        ),
                );
        if id != self.user_id() && a["inactive"] != true {
            if admission {
                for (action, label) in [("approve", "✓"), ("deactivate", "×")] {
                    body = body.child(
                        self.control(
                            SharedString::from(format!("admin-{action}-{index}")),
                            UiAction::AdminForm(FormKind::AdminAccount(action), id.clone()),
                            cx,
                        )
                        .relative()
                        .w(px(32.))
                        .h(px(25.))
                        .rounded(px(14.))
                        .bg(if action == "approve" {
                            p.accent
                        } else {
                            p.error_container
                        })
                        .text_color(if action == "approve" {
                            p.on_accent
                        } else {
                            p.error
                        })
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(t(if action == "approve" {
                                "admin.pending.approve"
                            } else {
                                "admin.pending.reject"
                            }))
                            .build(window, cx)
                        })
                        .child(label)
                        .child(self.record_bounds(&format!("admin-{action}-{index}"))),
                    );
                }
            } else if permissions {
                let action = if a["admin"] == true {
                    "demote"
                } else {
                    "promote"
                };
                body = body.child(
                    self.admin_button(
                        SharedString::from(format!("admin-{action}-{index}")),
                        t(if action == "demote" {
                            "admin.actions.removeAdmin"
                        } else {
                            "admin.actions.makeAdmin"
                        }),
                        UiAction::AdminForm(FormKind::AdminAccount(action), id.clone()),
                        cx,
                    )
                    .small(),
                );
            }
        }
        div()
            .relative()
            .h(px(if admission { 52. } else { 64. }))
            .py(px(2.))
            .child(self.record_bounds(&format!(
                "admin-{}account-{index}",
                if admission { "pending-" } else { "" }
            )))
            .child(body)
            .into_any_element()
    }
    fn admin_shell(
        &self,
        title: String,
        width: f32,
        height: f32,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("admin-dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            // La molette et les clics ne traversent plus la fenêtre modale :
            // sans occlusion, le fil derrière défilait sous le curseur.
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.act(UiAction::Close, window, cx)))
            .child(
                div()
                    .id("admin-dialog")
                    .relative()
                    .w(px(width))
                    .max_w(relative(0.94))
                    .when(height > 0., |d| d.h(px(height)))
                    .max_h(relative(0.90))
                    .rounded(px(24.))
                    .bg(self.palette.card)
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(self.record_bounds("admin-dialog"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                self.icon_control(
                                    "admin-dialog-close",
                                    IconName::X,
                                    UiAction::Close,
                                    cx,
                                )
                                .relative()
                                .size(px(24.))
                                .child(self.record_bounds("admin-dialog-close")),
                            ),
                    )
                    .child(body),
            )
            .into_any_element()
    }
    pub(super) fn render_admin_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(d) = self.admin.dialog else {
            return div().into_any_element();
        };
        let p = self.palette;
        let query = self
            .admin
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let mut body = div().flex_1().min_h_0().flex().flex_col().gap(px(12.));
        let title = match d {
            AdminDialog::Rooms => t("admin.actions.manageRooms"),
            AdminDialog::Permissions => t("admin.actions.permissions"),
            AdminDialog::Users => t("admin.users.registered"),
        };
        let local_server = self.admin_local_server();
        if d == AdminDialog::Rooms {
            // Sous-titre : nom du serveur, puis description, puis recherche,
            // comme `GestionSalonsServeur` (le nom d'hôte vient du compte).
            if !local_server.is_empty() {
                body = body.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.outline)
                        .child(local_server.clone()),
                );
            }
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("admin.actions.roomsScope")),
            );
        }
        if let Some(search) = &self.admin.search {
            body = body.child(
                div()
                    .relative()
                    .child(Input::new(search).w_full())
                    .child(self.record_bounds("admin-search")),
            );
        }
        if d == AdminDialog::Rooms {
            let rooms = classify_rooms(
                &self.admin.rooms,
                &self.rooms,
                self.admin_room(),
                &self.admin.hierarchy,
                &local_server,
            );
            let mut filters = div().flex().flex_wrap().gap(px(6.));
            for kind in [
                "",
                "spaces",
                "channels",
                "dm",
                "libraries",
                "other",
                "federated",
            ] {
                let count = rooms
                    .iter()
                    .filter(|r| kind.is_empty() || r.kind == kind)
                    .count();
                filters = filters.child(
                    self.admin_button(
                        SharedString::from(format!("admin-filter-{kind}")),
                        format!(
                            "{} · {count}",
                            if kind.is_empty() {
                                t("admin.actions.allRooms")
                            } else {
                                kind_label(kind)
                            }
                        ),
                        UiAction::AdminRoomFilter(kind.into()),
                        cx,
                    )
                    .small()
                    .selected(self.admin.room_filter == kind)
                    .when(self.admin.room_filter == kind, |b| {
                        b.bg(p.accent_container).text_color(p.on_accent_container)
                    }),
                );
            }
            body = body.child(filters);
            if let Some(e) = self.admin.errors.get("rooms") {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
            let rooms: Vec<_> = rooms
                .into_iter()
                .filter(|r| {
                    (self.admin.room_filter.is_empty() || r.kind == self.admin.room_filter)
                        && format!("{} {} {}", r.id, r.name, r.parents)
                            .to_lowercase()
                            .contains(&query)
                })
                .collect();
            let n = rooms.len();
            let mut rows = Vec::new();
            let mut previous = None;
            for (i, r) in rooms.iter().enumerate() {
                if previous != Some(r.kind) {
                    rows.push(RoomRow::Header(
                        r.kind,
                        rooms.iter().filter(|v| v.kind == r.kind).count(),
                    ));
                    previous = Some(r.kind);
                }
                rows.push(RoomRow::Room(i, r.clone()));
                // La confirmation est une ligne à part : les lignes de salon
                // gardent toutes la même hauteur.
                if self.admin.confirm_room.as_deref() == Some(r.id.as_str()) {
                    rows.push(RoomRow::Confirm(r.clone()));
                }
            }
            let state = self
                .admin
                .room_list
                .get_or_insert_with(|| ListState::new(0, ListAlignment::Top, px(200.)))
                .clone();
            if rows != self.admin.room_rows {
                let scroll = state.logical_scroll_top();
                let anchor = self.admin.room_rows.get(scroll.item_ix);
                let index = anchor.and_then(|anchor| {
                    rows.iter().position(|r| match (anchor, r) {
                        (RoomRow::Room(_, a), RoomRow::Room(_, b)) => a.id == b.id,
                        (RoomRow::Header(a, _), RoomRow::Header(b, _)) => a == b,
                        _ => false,
                    })
                });
                state.reset(rows.len());
                if !self.admin.room_rows.is_empty() {
                    state.scroll_to(ListOffset {
                        item_ix: index.unwrap_or(scroll.item_ix).min(rows.len()),
                        offset_in_item: scroll.offset_in_item,
                    });
                }
                self.admin.room_rows = rows;
            }
            let entity = cx.entity();
            let scroll_state = state.clone();
            let rooms_list = list(state, move |index, _, cx| {
                entity.update(cx, |this, cx| {
                    match this.admin.room_rows.get(index).cloned() {
                        Some(RoomRow::Header(kind, count)) => {
                            let icon = match kind {
                                "spaces" => IconName::Users,
                                "libraries" => IconName::Soundboard,
                                "dm" => IconName::MessageCircle,
                                "federated" => IconName::Server,
                                "other" => IconName::Server,
                                _ => IconName::Hash,
                            };
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(32.))
                                .pt(px(8.))
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(Icon::new(icon).size(px(14.)))
                                .child(format!("{} · {count}", kind_label(kind)))
                                .child(this.record_bounds(&format!("admin-room-group-{kind}")))
                                .into_any_element()
                        }
                        Some(RoomRow::Room(i, r)) => this.admin_room_row(&r, i, cx),
                        Some(RoomRow::Confirm(r)) => this.admin_room_confirm(&r, cx),
                        None => div().into_any_element(),
                    }
                })
            })
            .with_sizing_behavior(ListSizingBehavior::Auto)
            .flex_1()
            .min_h_0();
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.record_bounds("admin-rooms-list"))
                    .child(rooms_list)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(px(8.))
                            .child(self.record_bounds("admin-rooms-scrollbar"))
                            .child(self.scrollbar_over(
                                "admin-rooms",
                                ScrollbarAxis::Vertical,
                                &scroll_state,
                            )),
                    ),
            );
            if n == 0 {
                body = body.child(self.caption(if self.admin_loading(AdminRead::Rooms) {
                    t("gpui.ui.loading")
                } else if query.is_empty() {
                    t("admin.actions.noRooms")
                } else {
                    t("admin.actions.noMatchingRooms")
                }));
            }
        } else {
            let permissions = d == AdminDialog::Permissions;
            let mut indices: Vec<_> = self
                .admin
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    a["inactive"] != true
                        && a["id"]
                            .as_str()
                            .unwrap_or_default()
                            .to_lowercase()
                            .contains(&query)
                })
                .map(|(i, _)| i)
                .collect();
            if permissions {
                indices.sort_by_key(|i| self.admin.accounts[*i]["admin"] != true);
            }
            let n = indices.len();
            let entity = cx.entity();
            let accounts = uniform_list("admin-accounts-list", n, move |range, _, cx| {
                entity.update(cx, |this, cx| {
                    range
                        .map(|i| this.admin_account_row(indices[i], false, permissions, cx))
                        .collect::<Vec<_>>()
                })
            })
            .track_scroll(&self.admin.account_scroll)
            .flex_1()
            .min_h_0();
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(accounts)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .bottom_0()
                            .w(px(8.))
                            .child(self.record_bounds("admin-accounts-scrollbar"))
                            .child(self.scrollbar_over(
                                "admin-accounts",
                                ScrollbarAxis::Vertical,
                                &self.admin.account_scroll,
                            )),
                    ),
            );
            if n == 0 {
                body = body.child(self.caption(if self.admin_loading(AdminRead::Accounts) {
                    t("gpui.ui.loading")
                } else {
                    t("admin.activeUsers.none")
                }));
            }
            if let Some(e) = self.admin.errors.get("accounts") {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(e.clone()),
                );
            }
        }
        body = body.child(
            div().flex().justify_end().child(
                self.admin_button(
                    "admin-dialog-done",
                    t(if d == AdminDialog::Permissions {
                        "auth.cancel"
                    } else {
                        "chat.close"
                    }),
                    UiAction::Close,
                    cx,
                )
                .disabled(self.admin.deleting),
            ),
        );
        self.admin_shell(
            title.into(),
            if d == AdminDialog::Rooms { 760. } else { 500. },
            (f32::from(window.viewport_size().height) * 0.8).min(700.),
            body.into_any_element(),
            cx,
        )
    }
    fn admin_room_icon(shape: &str, voice: bool) -> IconName {
        match shape {
            "spaces" => IconName::Users,
            "libraries" => IconName::Soundboard,
            "dm" => IconName::MessageCircle,
            "other" => IconName::Server,
            _ => {
                if voice {
                    IconName::Volume2
                } else {
                    IconName::Hash
                }
            }
        }
    }
    /// Logo 36 px du salon : avatar quand il existe, icône de type sinon —
    /// jamais un carré générique à la place d'un logo connu.
    fn admin_room_logo(&mut self, r: &RoomView, index: usize, dimension: f32) -> AnyElement {
        let p = self.palette;
        let icon = Self::admin_room_icon(r.shape, r.voice);
        let mut tile = div()
            .relative()
            .flex_shrink_0()
            .size(px(dimension))
            .rounded(px(10.))
            .overflow_hidden()
            .bg({
                let mut c = p.accent_container;
                c.a = 0.15;
                c
            })
            .text_color(p.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(self.record_bounds(&format!("admin-room-logo-{index}")));
        if let Some(url) = r.avatar.as_deref() {
            tile = tile.child(self.watch_image(url, 96));
            if let Some(image) = self.images.get(url) {
                return tile
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded(px(10.)),
                    )
                    .into_any_element();
            }
        }
        tile.child(Icon::new(icon).size(px(dimension * 0.55)))
            .into_any_element()
    }
    fn admin_room_row(&mut self, r: &RoomView, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // Le sous-titre dit la nature du salon puis, pour une salle fédérée
        // ou d'origine inconnue, d'où elle vient.
        let mut subtitle = if r.shape == "channels" {
            t(if r.voice {
                "channels.typeVoice"
            } else {
                "channels.typeText"
            })
            .to_owned()
        } else {
            kind_label(r.shape).to_owned()
        };
        if !r.parents.is_empty() {
            subtitle.push_str(" · ");
            subtitle.push_str(&r.parents);
        }
        match &r.origin {
            RoomOrigin::Federated(server) => {
                subtitle.push_str(" · ");
                subtitle.push_str(&t_args(
                    "gpui.ui.admin_room_origin",
                    &[("server", server.clone())],
                ));
            }
            RoomOrigin::Unknown => {
                subtitle.push_str(" · ");
                subtitle.push_str(t("gpui.ui.admin_room_origin_unknown"));
            }
            RoomOrigin::Local => {}
        }
        // Colonne d'actions de largeur fixe : le logo et le texte ne la
        // déplacent jamais, donc « Supprimer » garde le même x partout.
        let mut manage_slot = div().w(px(208.)).flex_shrink_0().flex().justify_end();
        if r.manageable {
            manage_slot = manage_slot.child(
                self.admin_button(
                    SharedString::from(format!("admin-space-{index}")),
                    t("spaces.manage"),
                    UiAction::AdminManageSpace(r.id.clone()),
                    cx,
                )
                .w(px(208.))
                .small()
                .disabled(self.admin.deleting),
            );
        }
        let mut delete_slot = div().w(px(96.)).flex_shrink_0().flex().justify_end();
        if r.shape != "dm" {
            let label = t_args("admin.actions.deleteNamedRoom", &[("name", r.name.clone())]);
            delete_slot = delete_slot.child(
                self.admin_danger_button(
                    SharedString::from(format!("admin-delete-{index}")),
                    t("admin.actions.deleteRoom"),
                    UiAction::AdminRoomReview(Some(r.id.clone())),
                    cx,
                )
                .w(px(96.))
                .tooltip({
                    let label = label.clone();
                    move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
                    }
                }),
            );
        }
        div()
            .relative()
            .w_full()
            .h(px(64.))
            .child(self.record_bounds(&format!("admin-server-room-{index}")))
            .child(
                div()
                    .w_full()
                    .h_full()
                    .px(px(10.))
                    .pr(px(14.))
                    .rounded(px(12.))
                    .bg(p.high)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(self.admin_room_logo(r, index, 36.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_ellipsis()
                                    .child(r.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .text_ellipsis()
                                    .child(subtitle),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(p.outline)
                                    .text_ellipsis()
                                    .child(r.id.clone()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(312.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(manage_slot)
                            .child(delete_slot),
                    ),
            )
            .into_any_element()
    }
    fn admin_room_confirm(&self, r: &RoomView, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let message = match &r.origin {
            RoomOrigin::Federated(server) => t_args(
                "gpui.ui.admin_confirm_delete_federated",
                &[("name", r.name.clone()), ("server", server.clone())],
            ),
            _ => t_args(
                "admin.actions.confirmDeleteNamed",
                &[("name", r.name.clone())],
            ),
        };
        div()
            .relative()
            .w_full()
            .px(px(10.))
            .py(px(4.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(p.error_container)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.record_bounds("admin-room-confirmation"))
                    .child(div().text_size(px(12.)).child(message))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                self.admin_button(
                                    "admin-room-cancel",
                                    t("auth.cancel"),
                                    UiAction::AdminRoomReview(None),
                                    cx,
                                )
                                .small()
                                .disabled(self.admin.deleting),
                            )
                            .child(self.admin_danger_filled(
                                "admin-room-confirm",
                                t("admin.actions.confirmYes"),
                                UiAction::AdminDeleteRoom(r.id.clone()),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn render_admin_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(o) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let create = matches!(o.kind, OverlayKind::Form(FormKind::CreateRoom));
        let busy = o.request.is_some();
        let mut fields = div()
            .id("admin-form-fields")
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.));
        if !create {
            // Le formulaire de création tient sans barre : pas de zone
            // défilante décorée, donc aucune barre inutile.
            fields = fields
                .max_h(px(
                    (f32::from(window.viewport_size().height) - 180.).max(80.)
                ))
                .overflow_y_scroll();
        }
        if let Some(reply) = o.data["reply"].as_str() {
            fields = fields.child(
                div()
                    .text_size(px(13.))
                    .child(crate::admin::plain_reply(reply)),
            );
            if o.data["partial_failures"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                fields = fields.child(self.caption(t("gpui.ui.some_channels_could_not_be_joined")));
            }
        } else {
            for f in &o.fields {
                fields = fields.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_size(px(12.)).text_color(p.muted).child(f.label))
                        .child(
                            div()
                                .relative()
                                // « Créer un salon » porte un sujet multiligne.
                                .child(match &f.input {
                                    components::FieldInput::Line(state) => Input::new(state)
                                        .w_full()
                                        .large()
                                        .h(px(44.))
                                        .rounded(px(16.))
                                        .bg(p.high)
                                        .disabled(busy)
                                        .into_any_element(),
                                    components::FieldInput::Area(state) => Textarea::new(state)
                                        .w_full()
                                        .large()
                                        .rounded(px(16.))
                                        .bg(p.high)
                                        .disabled(busy)
                                        .into_any_element(),
                                })
                                .child(self.record_bounds(&format!("admin-field-{}", f.key))),
                        ),
                );
            }
            if create {
                for (key, labels) in [
                    ("voice", [t("channels.typeText"), t("channels.typeVoice")]),
                    (
                        "public",
                        [t("channels.accessInvite"), t("channels.accessPublic")],
                    ),
                    (
                        "encrypted",
                        [t("gpui.adminUnencrypted"), t("gpui.adminEncrypted")],
                    ),
                ] {
                    let mut choice = div().flex().gap(px(8.));
                    let choices = if key == "public" {
                        [(true, labels[1]), (false, labels[0])]
                    } else {
                        [(false, labels[0]), (true, labels[1])]
                    };
                    for (v, label) in choices {
                        choice = choice.child(
                            self.admin_button(
                                SharedString::from(format!("admin-choice-{key}-{v}")),
                                label,
                                UiAction::AdminChoice(key, v),
                                cx,
                            )
                            .small()
                            .flex_1()
                            .min_w_0()
                            .h(px(38.))
                            .rounded(px(20.))
                            .text_size(px(13.))
                            .bg(if o.flags.get(key) == Some(&v) {
                                p.accent
                            } else {
                                p.high
                            })
                            .text_color(if o.flags.get(key) == Some(&v) {
                                p.on_accent
                            } else {
                                p.muted
                            })
                            .selected(o.flags.get(key) == Some(&v))
                            .disabled(busy),
                        );
                    }
                    fields = fields.child(choice);
                }
                if o.flags.get("encrypted") == Some(&true) {
                    fields = fields.child(
                        div()
                            .p(px(10.))
                            .rounded(px(12.))
                            .bg(p.high)
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("gpui.adminEncryptionHint")),
                    );
                }
                // Icône du salon : choisie ici, téléversée après la création
                // (`changer_avatar_salon`), sans éditeur de recadrage.
                let mut icon_row = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .flex_1()
                            .child(t("admin.roomIcon")),
                    )
                    .child(
                        div()
                            .id("admin-avatar-pick")
                            .relative()
                            .px(px(10.))
                            .h(px(30.))
                            .rounded(px(15.))
                            .bg(p.high)
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .hover(|s| s.bg(p.accent_container))
                            .on_click(cx.listener(|this, _, _, cx| this.pick_admin_avatar(cx)))
                            .child(Icon::new(IconName::Image).size(px(13.)))
                            .child(t("admin.chooseImage"))
                            .child(self.record_bounds("admin-avatar-pick")),
                    );
                if let Some(avatar) = &self.admin.form_avatar {
                    icon_row = icon_row
                        .child(
                            div().size(px(30.)).rounded(px(8.)).overflow_hidden().child(
                                gpui::img(gpui::ImageSource::Image(std::sync::Arc::new(
                                    avatar.preview.clone(),
                                )))
                                .size_full(),
                            ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(10.))
                                .text_color(p.outline)
                                .text_ellipsis()
                                .child(avatar.name.clone()),
                        )
                        .child(
                            div()
                                .id("admin-avatar-clear")
                                .relative()
                                .size(px(24.))
                                .rounded(px(12.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.error_container))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_admin_avatar();
                                    cx.notify();
                                }))
                                .tooltip(|window, cx| {
                                    gpui_component::tooltip::Tooltip::new(t("admin.removeImage"))
                                        .build(window, cx)
                                })
                                .child(Icon::new(IconName::X).size(px(12.)))
                                .child(self.record_bounds("admin-avatar-clear")),
                        );
                    icon_row = icon_row.child(self.record_bounds("admin-avatar-preview"));
                }
                fields = fields.child(icon_row);
            }
            if matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount(_))) {
                fields = fields.child(self.caption(t("gpui.adminConfirmAccount")));
            }
        }
        if let Some(e) = &o.error {
            fields = fields.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(e.clone()),
            );
        }
        let done = o.data["reply"].is_string();
        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                self.admin_button(
                    "admin-form-cancel",
                    t(if done { "chat.close" } else { "auth.cancel" }),
                    UiAction::Close,
                    cx,
                )
                .disabled(busy),
            )
            .children((!done).then(|| {
                self.admin_button(
                    "admin-form-submit",
                    t(if busy {
                        "gpui.ui.loading"
                    } else if create {
                        "admin.actions.createRoom"
                    } else {
                        "admin.actions.confirmYes"
                    }),
                    UiAction::Submit,
                    cx,
                )
                .primary()
                .text_color(p.on_accent)
                .disabled(busy)
            }));
        self.admin_shell(
            o.title.clone(),
            if create { 440. } else { 480. },
            0.,
            div()
                .min_h_0()
                .flex()
                .flex_col()
                .gap_4()
                .child(if create {
                    fields.into_any_element()
                } else {
                    self.with_scrollbar("admin-form-fields", ScrollbarAxis::Vertical, fields)
                        .into_any_element()
                })
                .child(footer)
                .into_any_element(),
            cx,
        )
    }
    pub(super) fn admin_set_filter(&mut self, kind: String) {
        if !self.admin.deleting {
            self.admin.room_filter = kind;
            self.admin.confirm_room = None;
        }
    }
    pub(super) fn admin_review_room(&mut self, room: Option<String>) {
        if !self.admin.deleting {
            self.admin.confirm_room = room;
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn admin_status(&self) -> Value {
        let mut status = json!({"open":self.admin.open,"accounts":self.admin.accounts.len(),"pending":self.admin.accounts.iter().filter(|a|pending(a)).count(),
            "live_pending":self.admin.live_pending,"live_accounts":self.admin.live_accounts.len(),"live_request":self.admin.live_request,
            "tokens":self.admin.tokens.iter().map(|token|token.token.clone()).collect::<Vec<_>>(),
            "tokens_info":self.admin.tokens.iter().map(|token|json!({"token":token.token,"creator":token.creator,"uses":token.uses,"max_uses":token.max_uses,"single_use":token.single_use(),"expires":token.expires})).collect::<Vec<_>>(),
            "tokens_state":if !self.admin.tokens.is_empty(){"limited"}else if self.admin.tokens_unknown{"unknown"}else if self.admin.tokens_reply.is_some(){"open"}else{"unknown"},
            "tokens_unknown":self.admin.tokens_unknown,"tokens_raw":self.admin.tokens_raw,"tokens_loading":self.admin.tokens_loading,"tokens_error":self.admin.tokens_error,"tokens_reply":self.admin.tokens_reply,
            "token_form":self.admin.token_form.is_some(),"token_mode":self.admin.token_mode.key(),"token_summary":self.admin.token_summary,"token_notice":self.admin.token_notice,"token_copied":self.admin.token_copied,"token_confirm":self.admin.token_confirm,"token_busy":self.admin.token_busy,"token_form_error":self.admin.token_form_error,
            "form_avatar":self.admin.form_avatar.as_ref().map(|a|a.name.clone()),
            // Preuve d'occlusion : la molette dans une fenêtre admin ne doit
            // pas déplacer le fil derrière, alors que le panneau défile seul.
            "chat_top":self.list.logical_scroll_top().item_ix,
            "admin_scroll":f32::from(self.scroll_handle("admin").offset().y),
            "rooms_top":self.admin.room_list.as_ref().map(|l|l.logical_scroll_top().item_ix),
            "suspensions":self.admin.suspensions,"hierarchy":self.admin.hierarchy.iter().map(|(id,room)|(id.clone(),json!({"name":room.name,"spaces":room.spaces,"room_type":room.room_type}))).collect::<BTreeMap<_,_>>(),
            "scope":self.admin.scope,"dialog":self.admin.dialog.map(|d|match d{AdminDialog::Rooms=>"rooms",AdminDialog::Users=>"users",AdminDialog::Permissions=>"permissions"}),"global_error":self.error,"form":self.overlay.as_ref().map(|o|json!({"flags":o.flags,"room":o.room,"error":o.error,"busy":o.request.is_some(),"done":o.data["reply"].is_string()})),
            "errors":self.admin.errors,"requests":self.admin.requests.keys().collect::<Vec<_>>(),"deleting":self.admin.deleting,"filter":self.admin.room_filter,"confirm":self.admin.confirm_room,
            "rooms_summary":self.admin_rooms_summary()});
        // Unités insécables déjà calculées pour la vue : le harnais compare le
        // texte exact et vérifie qu'aucune n'est coupée sur deux lignes.
        status["tokens_detail"] = json!(
            self.admin
                .tokens
                .iter()
                .map(token_detail_parts)
                .collect::<Vec<_>>()
        );
        status
    }
    /// Résumé du classement des salons pour le harnais : groupe, nature et
    /// serveur d'origine, sans relire les pixels pour prouver le filtre.
    #[cfg(debug_assertions)]
    fn admin_rooms_summary(&self) -> Value {
        let server = self.admin_local_server();
        let rooms = classify_rooms(
            &self.admin.rooms,
            &self.rooms,
            self.admin_room(),
            &self.admin.hierarchy,
            &server,
        );
        let federated: Vec<Value> = rooms
            .iter()
            .filter(|r| r.kind == "federated")
            .map(|r| {
                json!({
                    "id": r.id,
                    "server": match &r.origin { RoomOrigin::Federated(server) => server.clone(), _ => String::new() },
                })
            })
            .collect();
        let mut counts = BTreeMap::new();
        for kind in [
            "spaces",
            "channels",
            "dm",
            "libraries",
            "other",
            "federated",
        ] {
            counts.insert(kind, rooms.iter().filter(|r| r.kind == kind).count());
        }
        json!({
            "server": server,
            "all": rooms.len(),
            "counts": counts,
            "federated": federated,
            "unknown_origin": rooms.iter().filter(|r| matches!(r.origin, RoomOrigin::Unknown)).map(|r| r.id.clone()).collect::<Vec<_>>(),
            "confirm_federated": self.admin.confirm_room.as_ref().is_some_and(|id| rooms.iter().any(|r| &r.id == id && r.kind == "federated")),
        })
    }
    pub(super) fn admin_fixture_navigation(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.admin.preview_navigation
        }
        #[cfg(not(debug_assertions))]
        {
            false
        }
    }
    #[cfg(debug_assertions)]
    pub(super) fn preview_admin_command(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            "hold" => {
                self.admin.preview_hold = true;
                self.admin_refresh();
            }
            "release" => {
                self.admin.preview_hold = false;
                let pending: Vec<_> = self
                    .admin
                    .requests
                    .iter()
                    .filter_map(|(id, r)| {
                        if let AdminRequest::Read(k) = r {
                            Some((*id, *k))
                        } else {
                            None
                        }
                    })
                    .collect();
                for (id, k) in pending {
                    let data = self.admin_fixture(k);
                    self.admin_result(id, Ok(data));
                }
            }
            "fail-accounts" => {
                let id = self.admin.requests.iter().find_map(|(id, r)| {
                    matches!(r, AdminRequest::Read(AdminRead::Accounts)).then_some(*id)
                });
                if let Some(id) = id {
                    self.admin_result(id, Err("Erreur locale de chargement des comptes".into()));
                }
            }
            "late-error" => self.receive(
                Event::Failed {
                    id: value["request"].as_u64(),
                    message: "Réponse périmée".into(),
                },
                window,
                cx,
            ),
            "live-tick" => self.admin_live_read(value["full"] == true),
            "notice" => {
                // Avis réellement posté dans le salon d'administration simulé.
                let Some(room) = self.admin_room().map(str::to_owned) else {
                    return;
                };
                let now = chrono::Utc::now().timestamp_millis();
                let timeline = FilSalon {
                    salon: room,
                    messages: vec![Message {
                        id: format!("notice-{now}"),
                        event_id: format!("$notice-{now}"),
                        transaction_id: None,
                        sender_id: "@conduit:sion.test".into(),
                        user: "Continuwuity".into(),
                        role: "bot",
                        avatar_url: None,
                        ts: now,
                        text: format!(
                            "New user \"{}\" registered on this server from 192.0.2.10",
                            value["user"]
                                .as_str()
                                .unwrap_or("@membre-nouveau:sion.test")
                        ),
                        formatted_body: None,
                        msgtype: Some("m.notice".into()),
                        attachments: None,
                        edited: None,
                        reply_to: None,
                        reactions: None,
                        poll: None,
                    }],
                    a_plus: false,
                    epingles: Vec::new(),
                };
                self.admin_notice(&timeline, window, cx);
            }
            "no-space" => {
                self.preferences.active_space = None;
                self.persist();
                self.sync_admin_scope();
            }
            "member-menu" => {
                let user = value["user"]
                    .as_str()
                    .unwrap_or("@membre0002:sion.test")
                    .to_owned();
                let room = self.preferences.active_room.clone().unwrap_or_default();
                self.open_member_menu(
                    user,
                    "Membre".into(),
                    None,
                    room,
                    gpui::point(px(220.), px(180.)),
                    window,
                    cx,
                );
            }
            "restore-space" => {
                self.preferences.active_space = self
                    .rooms
                    .iter()
                    .find(|room| room.is_space)
                    .map(|room| room.id.clone());
                self.persist();
                self.sync_admin_scope();
            }
            "scope" => self.act(
                UiAction::Space(Some("!preview-secondary:sion.test".into())),
                window,
                cx,
            ),
            "revoke" => {
                self.admin.preview_navigation = true;
                self.receive(Event::ServerNavigation(None), window, cx);
                self.admin.preview_navigation = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HierarchyRoom, RoomOrigin, TokenInfo, TokenMode, classify_rooms, duration_label_in,
        extract_issued_token, notice_user, parse_token_list, pending, room_origin,
        token_detail_parts_in, token_form_summary_in, token_issue_command,
        token_list_reports_empty,
    };
    use serde_json::json;
    /// Texte complet réellement affiché par le robot Continuwuity 26.9.1 dans
    /// l'Admin Room (deux jetons d'un usage).
    const REAL_TOKEN_LIST: &str = "Found 2 registration tokens:\n• r10tL4u3PLUsmZQd --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.\n• yRxjBs3nJegeaXFy --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.";
    fn values(tokens: &[TokenInfo]) -> Vec<&str> {
        tokens.iter().map(|token| token.token.as_str()).collect()
    }
    #[test]
    fn unknown_status_does_not_make_every_account_pending() {
        assert!(!pending(&json!({"suspended":null,"isolated":null})));
        assert!(pending(&json!({"suspended":true})));
        assert!(pending(&json!({"isolated":true})));
        assert!(!pending(&json!({"inactive":true,"suspended":true})));
    }
    #[test]
    fn room_origin_prefers_the_creator_then_the_id_domain_and_never_guesses_federated() {
        // Version 12 : plus de domaine dans l'identifiant, le créateur décide.
        let v12 = "!78kroCmLxZ5pFBQUyo2cyo8tol7TOo35PmNufY9VLZU";
        assert_eq!(
            room_origin(v12, Some("@apercu:sion.test"), "sion.test"),
            RoomOrigin::Local
        );
        assert_eq!(
            room_origin(v12, Some("@manjaro:matrix.org"), "sion.test"),
            RoomOrigin::Federated("matrix.org".into())
        );
        // Ancien identifiant : le domaine suffit quand le créateur est inconnu.
        assert_eq!(
            room_origin("!abc:matrix.org", None, "sion.test"),
            RoomOrigin::Federated("matrix.org".into())
        );
        assert_eq!(
            room_origin("!abc:sion.test", None, "sion.test"),
            RoomOrigin::Local
        );
        // Sans créateur ni domaine : local, marqué « origine inconnue ».
        assert_eq!(
            room_origin("!sansdomaine", None, "sion.test"),
            RoomOrigin::Unknown
        );
        // Le créateur fait foi même si l'identifiant porte un autre domaine.
        assert_eq!(
            room_origin("!abc:matrix.org", Some("@apercu:sion.test"), "sion.test"),
            RoomOrigin::Local
        );
    }
    #[test]
    fn federated_rooms_leave_local_groups_and_keep_their_nature() {
        let rooms = classify_rooms(
            &[
                json!({"id":"!HPbvQlLpHJZbLdmiHm:matrix.org","name":"Manjaro Linux Community Space","room_type":"m.space","creator":"@manjaro:matrix.org"}),
                json!({"id":"!78kroCmLxZ5pFBQUyo2cyo8tol7TOo35PmNufY9VLZU","name":"Salon v12","creator":"@apercu:sion.test"}),
                json!({"id":"!sansdomaine","name":"Sans preuve"}),
            ],
            &[],
            None,
            &Default::default(),
            "sion.test",
        );
        let federated = rooms.iter().find(|r| r.id.starts_with("!HPbv")).unwrap();
        assert_eq!(federated.kind, "federated");
        assert_eq!(federated.shape, "spaces");
        assert_eq!(federated.origin, RoomOrigin::Federated("matrix.org".into()));
        let v12 = rooms.iter().find(|r| r.id.starts_with("!78kro")).unwrap();
        assert_eq!(v12.kind, "channels");
        assert_eq!(v12.origin, RoomOrigin::Local);
        let unknown = rooms.iter().find(|r| r.id == "!sansdomaine").unwrap();
        assert_eq!(unknown.kind, "channels");
        assert_eq!(unknown.origin, RoomOrigin::Unknown);
        assert!(
            rooms.iter().position(|r| r.kind == "federated")
                > rooms.iter().position(|r| r.kind == "channels")
        );
    }
    #[test]
    fn metadata_classifies_rooms_without_guessing_dms_or_exposing_the_admin_room() {
        let rooms = classify_rooms(
            &[
                json!({"id":"!space","room_type":"m.space"}),
                json!({"id":"!board","room_type":"com.sion.board"}),
                json!({"id":"!unknown"}),
                json!({"id":"!named","name":"Deux personnes"}),
                json!({"id":"!admin"}),
            ],
            &[],
            Some("!admin"),
            &Default::default(),
            "sion.test",
        );
        assert_eq!(rooms.len(), 4);
        for (id, kind) in [
            ("!space", "spaces"),
            ("!board", "libraries"),
            ("!unknown", "other"),
            ("!named", "channels"),
        ] {
            assert_eq!(rooms.iter().find(|r| r.id == id).unwrap().kind, kind);
        }
    }
    #[test]
    fn hierarchy_names_unjoined_rooms_and_their_space() {
        let mut hierarchy = std::collections::BTreeMap::new();
        hierarchy.insert(
            "!unknown".to_owned(),
            HierarchyRoom {
                name: Some("Annonces".into()),
                spaces: vec!["La communauté".into()],
                room_type: None,
                avatar: Some("sion-media://localhost/logo?avatar=1".into()),
            },
        );
        let rooms = classify_rooms(
            &[json!({"id":"!unknown"})],
            &[],
            None,
            &hierarchy,
            "sion.test",
        );
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].name, "Annonces");
        assert_eq!(rooms[0].kind, "channels");
        assert_eq!(rooms[0].parents, "La communauté");
        assert_eq!(
            rooms[0].avatar.as_deref(),
            Some("sion-media://localhost/logo?avatar=1")
        );
    }
    #[test]
    fn registration_token_list_parses_the_real_bot_reply() {
        let tokens = parse_token_list(REAL_TOKEN_LIST);
        assert_eq!(
            values(&tokens),
            vec!["r10tL4u3PLUsmZQd", "yRxjBs3nJegeaXFy"]
        );
        assert_eq!(tokens[0].creator.as_deref(), Some("@flamme:sionchat.fr"));
        assert_eq!(tokens[0].uses, Some(0));
        assert_eq!(tokens[0].max_uses, Some(1));
        assert!(tokens[0].single_use());
        assert_eq!(tokens[0].expires, None);
        assert_eq!(tokens[1].creator.as_deref(), Some("@flamme:sionchat.fr"));
        assert!(!token_list_reports_empty(REAL_TOKEN_LIST));
    }
    /// Chaque information est une unité insécable : la vue ne peut couper
    /// qu'entre elles (plus de « 0/illimité » cassé en deux).
    #[test]
    fn registration_token_detail_is_split_into_unbreakable_units() {
        let tokens = parse_token_list(REAL_TOKEN_LIST);
        assert_eq!(
            token_detail_parts_in("fr", &tokens[0]),
            vec![
                "créé par @flamme:sionchat.fr",
                "0/1 · usage unique",
                "N'expire pas",
            ]
        );
        assert_eq!(
            token_detail_parts_in("en", &tokens[0]),
            vec![
                "created by @flamme:sionchat.fr",
                "0/1 · single use",
                "Never expires",
            ]
        );
        let tokens = parse_token_list(
            "- `tokAbc123` --- Token created by @a:s.t and used 3 times. Expires in 2 days (2026-11-18T09:30:00Z).",
        );
        let parts = token_detail_parts_in("fr", &tokens[0]);
        assert_eq!(parts[0], "créé par @a:s.t");
        assert_eq!(parts[1], "Utilisations : 3 · sans limite");
        let local = chrono::DateTime::parse_from_rfc3339("2026-11-18T09:30:00Z")
            .expect("RFC3339")
            .with_timezone(&chrono::Local)
            .format("%d/%m à %H:%M")
            .to_string();
        assert_eq!(parts[2], format!("Expire le {local}"));
        let english = token_detail_parts_in("en", &tokens[0]);
        let local = chrono::DateTime::parse_from_rfc3339("2026-11-18T09:30:00Z")
            .expect("RFC3339")
            .with_timezone(&chrono::Local)
            .format("%b %-d at %-I:%M %p")
            .to_string();
        assert_eq!(english[2], format!("Expires {local}"));
        // Un plafond de N utilisations : une seule unité « Utilisations : x/y ».
        let tokens = parse_token_list(
            "- `tokCap456` --- Token created by @a:s.t and used 2 times. Never expires.",
        );
        assert_eq!(
            token_detail_parts_in("fr", &tokens[0]),
            vec![
                "créé par @a:s.t",
                "Utilisations : 2 · sans limite",
                "N'expire pas"
            ]
        );
    }
    /// Le `formatted_body` du robot : `<ul><li><code>jeton</code> --- …`.
    #[test]
    fn registration_token_list_parses_the_html_rendering() {
        let html = "<p>Found 2 registration tokens:</p>\n<ul>\n<li><code>r10tL4u3PLUsmZQd</code> --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.</li>\n<li><code>yRxjBs3nJegeaXFy</code> --- Token created by @flamme:sionchat.fr and used 0 times. Expires after 1 uses.</li>\n</ul>\n";
        let tokens = parse_token_list(html);
        assert_eq!(
            values(&tokens),
            vec!["r10tL4u3PLUsmZQd", "yRxjBs3nJegeaXFy"]
        );
        assert_eq!(tokens[0].uses, Some(0));
        assert_eq!(tokens[0].max_uses, Some(1));
        // Jeton de configuration avec une entité HTML.
        let html = "<ul><li><code>cfg&amp;Token42</code> --- Static token set in the server configuration.</li></ul>";
        let tokens = parse_token_list(html);
        assert_eq!(values(&tokens), vec!["cfg&Token42"]);
        assert_eq!(tokens[0].creator, None);
        assert_eq!(tokens[0].uses, None);
    }
    /// Variantes d'expiration de `Display for TokenExpires`, jetons statiques,
    /// listes vides et réponses illisibles.
    #[test]
    fn registration_token_expiry_and_empty_lists_are_distinguished() {
        let tokens = parse_token_list(
            "- `tokAbc123` --- Token created by @a:s.t and used 3 times. Expires in 2 days (2026-11-18T09:30:00Z).",
        );
        assert_eq!(tokens[0].uses, Some(3));
        assert_eq!(tokens[0].max_uses, None);
        assert_eq!(
            tokens[0].expires.as_deref(),
            Some("Expires in 2 days (2026-11-18T09:30:00Z)")
        );
        let tokens = parse_token_list(
            "- `tokDef456` --- Token created by @a:s.t and used 4 times. Expired at 2026-11-15T09:30:00Z.",
        );
        assert_eq!(
            tokens[0].expires.as_deref(),
            Some("Expired at 2026-11-15T09:30:00Z")
        );
        let tokens = parse_token_list(
            "- `tokGhi789` --- Token created by @a:s.t and used 0 times. Never expires.",
        );
        assert_eq!(tokens[0].uses, Some(0));
        assert_eq!(tokens[0].max_uses, None);
        assert_eq!(tokens[0].expires, None);
        let tokens = parse_token_list(
            "- `tokenFile1` --- Static token set in the registration token file.\n- `initialTok` --- Initial setup token.",
        );
        assert_eq!(values(&tokens), vec!["tokenFile1", "initialTok"]);
        assert!(tokens.iter().all(|token| token.uses.is_none()));
        // Vide explicite : seule preuve d'une inscription ouverte.
        let empty = "Found 0 registration tokens:";
        assert!(parse_token_list(empty).is_empty());
        assert!(token_list_reports_empty(empty));
        // En-tête seul / réponse hors sujet : inconnu, pas « ouverte ».
        assert!(parse_token_list("Found 2 registration tokens:\n").is_empty());
        assert!(!token_list_reports_empty("Found 2 registration tokens:\n"));
        assert!(!token_list_reports_empty("Failed to fetch the token list."));
        assert!(parse_token_list("Failed to fetch the token list.").is_empty());
    }
    /// Anciens motifs du client Tauri, conservés en repli.
    #[test]
    fn legacy_token_replies_are_still_parsed_without_duplicates() {
        let tokens = parse_token_list(
            "<p>Registration tokens:</p>\n- token: aBcD1234\n- eFgH5678ij\n- eFgH5678ij\n",
        );
        assert_eq!(values(&tokens), vec!["aBcD1234", "eFgH5678ij"]);
        assert!(tokens.iter().all(|token| token.uses.is_none()));
        assert_eq!(
            values(&parse_token_list("token = XYZ-9876")),
            vec!["XYZ-9876"]
        );
        assert!(parse_token_list("<p>No registration tokens.</p>").is_empty());
        assert!(token_list_reports_empty("<p>No registration tokens.</p>"));
    }
    /// Les commandes retenues sont celles de Continuwuity : `issue` n'accepte
    /// qu'un mode d'expiration à la fois, et c'est le mode choisi qui décide.
    #[test]
    fn registration_token_commands_match_the_server_syntax() {
        assert_eq!(
            token_issue_command(TokenMode::Uses, "5", "").as_deref(),
            Ok("!admin token issue --max-uses 5")
        );
        assert_eq!(
            token_issue_command(TokenMode::Duration, "1", "7d").as_deref(),
            Ok("!admin token issue --max-age 7d")
        );
        assert_eq!(
            token_issue_command(TokenMode::SingleUse, "1", "").as_deref(),
            Ok("!admin token issue --once")
        );
        assert_eq!(
            token_issue_command(TokenMode::Immortal, "1", "").as_deref(),
            Ok("!admin token issue --immortal")
        );
        // Aucun champ hors mode ne peut primer : une durée laissée dans le
        // formulaire n'écrase pas le nombre d'utilisations choisi.
        assert_eq!(
            token_issue_command(TokenMode::Uses, "5", "7d").as_deref(),
            Ok("!admin token issue --max-uses 5")
        );
        assert_eq!(
            token_issue_command(TokenMode::Duration, "9", "30m").as_deref(),
            Ok("!admin token issue --max-age 30m")
        );
        // Une durée invalide n'entre jamais dans la commande.
        for bad in ["7", "d7", "7 jours", "", "7d; !admin users deactivate"] {
            assert_eq!(
                token_issue_command(TokenMode::Duration, "1", bad),
                Err("duration"),
                "{bad}"
            );
        }
        for bad in ["0", "-1", "abc", "", "100001"] {
            assert_eq!(
                token_issue_command(TokenMode::Uses, bad, ""),
                Err("uses"),
                "{bad}"
            );
        }
        // Les modes sans champ n'en lisent aucun.
        for bad in ["0", "abc", "100001"] {
            assert_eq!(
                token_issue_command(TokenMode::SingleUse, bad, "n'importe quoi").as_deref(),
                Ok("!admin token issue --once")
            );
            assert_eq!(
                token_issue_command(TokenMode::Immortal, bad, "n'importe quoi").as_deref(),
                Ok("!admin token issue --immortal")
            );
        }
        // La réponse du robot donne le token généré, pas une valeur saisie.
        assert_eq!(
            extract_issued_token("New registration token issued: `aBcD1234efGh`. Never expires."),
            Some("aBcD1234efGh".into())
        );
        assert_eq!(
            extract_issued_token(
                "<p>New registration token issued: <code>zzTop9876</code>. Expires after 7 days.</p>"
            ),
            Some("zzTop9876".into())
        );
        assert_eq!(extract_issued_token("Token revoked successfully."), None);
    }
    #[test]
    fn token_form_summary_says_exactly_what_will_be_created() {
        assert_eq!(
            token_form_summary_in("fr", TokenMode::Uses, "1", ""),
            "Le token sera valable pour 1 inscription."
        );
        assert_eq!(
            token_form_summary_in("fr", TokenMode::Uses, "3", ""),
            "Le token sera valable pour 3 inscriptions."
        );
        assert_eq!(
            token_form_summary_in("en", TokenMode::Uses, "1", ""),
            "The token will be valid for 1 registration."
        );
        assert_eq!(
            token_form_summary_in("en", TokenMode::Uses, "3", ""),
            "The token will be valid for 3 registrations."
        );
        assert_eq!(
            token_form_summary_in("fr", TokenMode::SingleUse, "4", "7d"),
            "Le token sera valable pour une seule inscription."
        );
        assert_eq!(
            token_form_summary_in("fr", TokenMode::Duration, "1", "30m"),
            "Le token sera valable pendant 30 min, sans limite d'utilisations."
        );
        assert_eq!(
            token_form_summary_in("fr", TokenMode::Duration, "1", "1h"),
            "Le token sera valable pendant 1 heure, sans limite d'utilisations."
        );
        assert_eq!(
            token_form_summary_in("en", TokenMode::Duration, "1", "7d"),
            "The token will be valid for 7 days, with no limit on uses."
        );
        assert_eq!(
            token_form_summary_in("fr", TokenMode::Immortal, "1", ""),
            "Le token n'expirera jamais, sans limite d'utilisations."
        );
        // Champ invalide : aucun résumé, donc aucune promesse.
        assert!(token_form_summary_in("fr", TokenMode::Uses, "0", "").is_empty());
        assert!(token_form_summary_in("fr", TokenMode::Duration, "1", "7").is_empty());
    }
    #[test]
    fn duration_labels_cover_simple_units_only() {
        assert_eq!(duration_label_in("fr", "30m").as_deref(), Some("30 min"));
        assert_eq!(duration_label_in("fr", "1h").as_deref(), Some("1 heure"));
        assert_eq!(duration_label_in("fr", "12h").as_deref(), Some("12 heures"));
        assert_eq!(duration_label_in("fr", "7d").as_deref(), Some("7 jours"));
        assert_eq!(duration_label_in("fr", "2w").as_deref(), Some("2 semaines"));
        assert_eq!(duration_label_in("en", "7d").as_deref(), Some("7 days"));
        assert_eq!(duration_label_in("en", "1h").as_deref(), Some("1 hour"));
        // Durée composée : pas de découpage, la valeur brute reste affichée.
        assert_eq!(duration_label_in("fr", "1h30m"), None);
        assert_eq!(duration_label_in("fr", "7"), None);
    }
    #[test]
    fn only_the_server_bot_registration_notice_counts() {
        assert_eq!(
            notice_user(
                "New user \"@marie:sion.test\" registered on this server from 192.0.2.9",
                "@continuwuity:sion.test"
            )
            .as_deref(),
            Some("@marie:sion.test")
        );
        assert!(
            notice_user(
                "New user \"@marie:sion.test\" registered on this server",
                "@marie:sion.test"
            )
            .is_none()
        );
        assert!(notice_user("Bonjour", "@conduit:sion.test").is_none());
    }
}
