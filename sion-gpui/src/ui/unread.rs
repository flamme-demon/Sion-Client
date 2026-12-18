//! Pastilles de non-lus : le cœur ne publie aucun compteur, l'interface les
//! calcule comme le client Tauri — messages reçus après le repère de lecture
//! du salon, hors messages propres et hors salon actif, puis somme par espace.
//! Les repères vivent dans les préférences : sans persistance, chaque
//! relancement repartirait de zéro et aucune pastille n'apparaîtrait.
use super::*;

#[derive(Default, Debug, PartialEq)]
pub(super) struct Unread {
    pub rooms: HashMap<String, usize>,
    pub spaces: HashMap<String, usize>,
    /// Somme des non-lus des conversations privées : la pastille du bouton MP
    /// du rail, `unreadDMs` côté Tauri.
    pub dms: usize,
    /// Somme des non-lus des salons hors Espace : la pastille du bouton
    /// Accueil. Chaque salon n'alimente qu'une pastille du rail.
    pub home: usize,
}

impl Unread {
    pub(super) fn room(&self, id: &str) -> usize {
        self.rooms.get(id).copied().unwrap_or(0)
    }
    pub(super) fn space(&self, id: &str) -> usize {
        self.spaces.get(id).copied().unwrap_or(0)
    }
}

/// Un salon alimente la pastille de son espace s'il est réellement listé par
/// le rail de cet espace. C'est la règle de `useNonLusNavigation` côté Tauri
/// (`salonsDansEspace`) : ni espace, ni tableau sonore, ni MP, ni invitation.
///
/// Le Soundboard d'un espace est un `m.space.child` comme un autre, mais il se
/// consulte par le panneau dédié et n'apparaît jamais dans le rail : Tauri
/// l'écarte avant de compter. Sans ce filtre, ses messages gonflent la
/// pastille de l'espace alors qu'aucun salon visible ne porte de pastille.
pub(super) fn compte_dans_espace(salon: &Salon) -> bool {
    !super::salon_masque(salon)
        && !salon.is_space
        && !salon.is_soundboard
        && !salon.is_dm
        && salon.membership != "invite"
}

/// Les salons rangés dans un Espace rejoint. Un Espace où l'on n'est
/// qu'invité ne s'ouvre pas depuis le rail : ses salons déjà rejoints vont à
/// l'Accueil, sinon on ne les verrait nulle part.
pub(super) fn rattaches(rooms: &[Salon]) -> HashSet<&str> {
    rooms
        .iter()
        .filter(|room| room.is_space && room.membership == "join")
        .flat_map(|space| space.space_children.iter().map(String::as_str))
        .collect()
}

/// Un salon de l'Accueil : un salon que listerait un Espace, mais rangé dans
/// aucun Espace rejoint (rejoint par un lien, une invitation directe…).
pub(super) fn hors_espace(salon: &Salon, rattaches: &HashSet<&str>) -> bool {
    compte_dans_espace(salon) && !rattaches.contains(salon.id.as_str())
}

/// Ce que les fils changent au compte, quand l'affichage est « Fils à part ».
pub(super) struct ThreadPrefs<'a> {
    pub separate: bool,
    pub markers: &'a BTreeMap<String, i64>,
    pub follow: &'a BTreeMap<String, bool>,
}

static NO_THREAD_MARKERS: BTreeMap<String, i64> = BTreeMap::new();
static NO_THREAD_FOLLOW: BTreeMap<String, bool> = BTreeMap::new();

impl Default for ThreadPrefs<'static> {
    fn default() -> Self {
        Self {
            separate: false,
            markers: &NO_THREAD_MARKERS,
            follow: &NO_THREAD_FOLLOW,
        }
    }
}

#[cfg(test)]
pub(super) fn compter(
    timelines: &HashMap<String, FilSalon>,
    markers: &BTreeMap<String, i64>,
    fallback: i64,
    me: &str,
    active: Option<&str>,
    rooms: &[Salon],
    admin: Option<&str>,
) -> Unread {
    compter_fils(timelines, markers, fallback, me, active, rooms, admin, &ThreadPrefs::default())
}

/// [`compter`] selon l'affichage des fils. En « Fils à part », une réponse de
/// fil ne se lit pas dans le salon : elle compte si son fil est suivi et
/// qu'elle est plus récente que le repère de ce fil, sauf « envoyée aussi
/// dans le salon », comptée comme un message du salon.
#[allow(clippy::too_many_arguments)]
pub(super) fn compter_fils(
    timelines: &HashMap<String, FilSalon>,
    markers: &BTreeMap<String, i64>,
    fallback: i64,
    me: &str,
    active: Option<&str>,
    rooms: &[Salon],
    admin: Option<&str>,
    threads: &ThreadPrefs<'_>,
) -> Unread {
    let mut unread = Unread::default();
    // On boucle sur les salons publiés, pas sur les fils chargés : Tauri ne
    // compte que les `channels` qu'il connaît, et un fil orphelin (salon
    // quitté, identifiant absent de la liste) ne doit pas produire de pastille.
    for room in rooms {
        // Même filtre d'entrée que Tauri : un espace, un tableau sonore ou une
        // invitation ne porte jamais de pastille de salon. Les MP restent
        // comptés, leur pastille s'affiche sur la ligne des messages privés.
        if room.is_space || room.is_soundboard || room.membership == "invite" || super::salon_masque(room) {
            continue;
        }
        // Le salon d'administration ne compte jamais, ni pour lui-même ni
        // reporté sur son espace : `useNonLusNavigation` l'écarte de la boucle
        // avant tout calcul (`ch.id === adminRoom`).
        if active == Some(room.id.as_str()) || admin == Some(room.id.as_str()) {
            continue;
        }
        let Some(timeline) = timelines.get(&room.id) else {
            continue;
        };
        let marker = markers.get(&room.id).copied().unwrap_or(fallback);
        let reads = super::threads::ThreadReads {
            me,
            markers: threads.markers,
            follow: threads.follow,
            room_marker: marker,
            separate: true,
        };
        let mut followed: HashMap<&str, bool> = HashMap::new();
        let mut count = 0;
        for message in &timeline.messages {
            // Les réponses du robot de commandes ne sont pas des messages :
            // une salle où il est le seul expéditeur reste à zéro.
            if message.sender_id == me || crate::notifications::is_admin_bot(&message.sender_id) {
                continue;
            }
            match message.thread.as_ref().filter(|_| threads.separate) {
                Some(thread) => {
                    let root = thread.root_id.as_str();
                    let suivi = *followed.entry(root).or_insert_with(|| {
                        super::threads::thread_activity(&timeline.messages, root, &reads).followed
                    });
                    let repere = threads.markers.get(root).copied().unwrap_or(marker);
                    if suivi && message.ts > repere {
                        count += 1;
                    }
                }
                None if message.ts > marker => count += 1,
                None => {}
            }
        }
        if count > 0 {
            unread.rooms.insert(room.id.clone(), count);
        }
        // Tauri calcule `unreadDMs` en sommant les salons `isDM` : le MP garde
        // sa pastille de ligne dans `rooms` et alimente en plus le bouton MP.
        if room.is_dm {
            unread.dms += count;
        }
    }
    // La pastille d'un espace est la somme des pastilles de ses salons
    // affichables. Un enfant absent de la liste publiée (salon non rejoint,
    // quitté) n'a pas de fil et ne compte pas ; un tableau sonore, un MP ou un
    // sous-espace n'est pas dans le rail et ne compte pas non plus.
    let par_id: HashMap<&str, &Salon> = rooms.iter().map(|room| (room.id.as_str(), room)).collect();
    for space in rooms.iter().filter(|room| room.is_space) {
        let total: usize = space
            .space_children
            .iter()
            .filter_map(|id| par_id.get(id.as_str()).copied())
            .filter(|room| compte_dans_espace(room))
            .map(|room| unread.room(&room.id))
            .sum();
        if total > 0 {
            unread.spaces.insert(space.id.clone(), total);
        }
    }
    let rattaches = rattaches(rooms);
    unread.home = rooms
        .iter()
        .filter(|room| hors_espace(room, &rattaches))
        .map(|room| unread.room(&room.id))
        .sum();
    unread
}

impl SionApp {
    /// Retient que tout est lu dans ce salon. Appelé quand on l'ouvre et à
    /// chaque message qui y arrive : le repère suit la vue, et il est écrit
    /// sur disque (le backend regroupe les écritures).
    pub(super) fn mark_room_read(&mut self, room: &str) {
        let Some(newest) = self
            .timelines
            .get(room)
            .and_then(|timeline| timeline.messages.last())
            .map(|message| message.ts)
        else {
            return;
        };
        let seen = self.preferences.last_seen_at;
        let marker = self
            .preferences
            .read_markers
            .entry(room.to_owned())
            .or_insert(newest);
        if *marker >= newest && seen >= newest {
            return;
        }
        *marker = (*marker).max(newest);
        self.preferences.last_seen_at = seen.max(newest);
        self.persist();
    }
    /// Repère des salons jamais ouverts : le dernier instant où l'utilisateur
    /// a lu quelque chose, d'une session à l'autre. Au tout premier
    /// lancement il n'existe pas, et on ne compte alors que ce qui arrive
    /// après le démarrage plutôt que tout l'historique rechargé.
    pub(super) fn read_fallback(&self) -> i64 {
        if self.preferences.last_seen_at > 0 {
            self.preferences.last_seen_at
        } else {
            self.started_at
        }
    }
    /// Repère de lecture d'un salon (son repère, sinon le repère commun).
    pub(super) fn room_marker(&self, room: &str) -> i64 {
        self.preferences
            .read_markers
            .get(room)
            .copied()
            .unwrap_or_else(|| self.read_fallback())
    }
    pub(super) fn unread(&self) -> Unread {
        compter_fils(
            &self.timelines,
            &self.preferences.read_markers,
            self.read_fallback(),
            self.user_id(),
            self.preferences.active_room.as_deref(),
            &self.rooms,
            self.admin_salon(),
            &ThreadPrefs {
                separate: self.threads_separate(),
                markers: &self.preferences.thread_read_markers,
                follow: &self.preferences.thread_follow,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : le prélude de GPUI exporte un attribut `test`.
    use super::{Unread, compter};
    use sion_matrix::{FilSalon, Message, Salon};
    use std::collections::{BTreeMap, HashMap};

    fn message(room: &str, sender: &str, ts: i64) -> Message {
        Message {
            id: format!("{room}-{ts}"),
            event_id: format!("$evt-{room}-{ts}"),
            transaction_id: None,
            sender_id: sender.into(),
            user: sender.into(),
            role: "user",
            avatar_url: None,
            ts,
            text: "coucou".into(),
            formatted_body: None,
            msgtype: Some("m.text".into()),
            attachments: None,
            edited: None,
            reply_to: None,
            reactions: None,
            poll: None,
            thread: None,
            thread_summary: None,
        }
    }

    fn timeline(room: &str, messages: Vec<Message>) -> FilSalon {
        FilSalon {
            salon: room.into(),
            messages,
            a_plus: false,
            epingles: vec![],
        }
    }

    fn salon(id: &str) -> Salon {
        Salon {
            id: id.into(),
            name: id.trim_start_matches('!').into(),
            topic: None,
            icon: None,
            has_voice: false,
            voice_users: vec![],
            created_at: 0,
            last_activity: 0,
            is_dm: false,
            dm_user_id: None,
            dm_avatar_url: None,
            is_soundboard: false,
            is_space: false,
            space_children: vec![],
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        }
    }

    fn espace(id: &str, children: &[&str]) -> Salon {
        Salon {
            is_space: true,
            space_children: children.iter().map(|c| c.to_string()).collect(),
            ..salon(id)
        }
    }

    fn mp(id: &str) -> Salon {
        Salon {
            is_dm: true,
            ..salon(id)
        }
    }

    /// La maison porte la somme des salons rangés dans aucun Espace rejoint :
    /// ni ceux de l'Espace, ni les MP, ni le salon d'administration. Un
    /// Espace seulement invité ne range rien.
    #[test]
    fn la_pastille_de_l_accueil_somme_les_salons_hors_espace() {
        let mut timelines = HashMap::new();
        for (room, count) in [("!range", 1), ("!libre", 2), ("!tournoi", 3), ("!mp", 4), ("!admin", 5)] {
            let messages = (0..count).map(|i| message(room, "@bob:hs", 10 + i)).collect();
            timelines.insert(room.to_string(), timeline(room, messages));
        }
        let invite = Salon {
            membership: "invite".into(),
            ..espace("!invite", &["!tournoi"])
        };
        let rooms = vec![
            espace("!espace", &["!range"]),
            invite,
            salon("!range"),
            salon("!libre"),
            salon("!tournoi"),
            mp("!mp"),
            salon("!admin"),
        ];
        let unread = compter(&timelines, &BTreeMap::new(), 0, "@moi:hs", None, &rooms, Some("!admin"));
        assert_eq!(unread.home, 2 + 3);
        assert_eq!(unread.space("!espace"), 1);
        assert_eq!(unread.dms, 4);
    }

    /// On ne retient que ce qui est arrivé après le repère, hors messages de
    /// l'utilisateur, et on l'agrège par espace.
    #[test]
    fn counts_only_newer_incoming_messages_and_sums_spaces() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!a".to_string(),
            timeline(
                "!a",
                vec![
                    message("!a", "@moi:sion.test", 1_500),
                    message("!a", "@autre:sion.test", 1_900),
                    message("!a", "@autre:sion.test", 2_100),
                    message("!a", "@autre:sion.test", 2_200),
                    message("!a", "@moi:sion.test", 2_300),
                ],
            ),
        );
        // Salon jamais ouvert : on ne compte que depuis le lancement.
        timelines.insert(
            "!b".to_string(),
            timeline(
                "!b",
                vec![
                    message("!b", "@autre:sion.test", 500),
                    message("!b", "@autre:sion.test", 1_200),
                ],
            ),
        );
        let mut markers = BTreeMap::new();
        markers.insert("!a".to_string(), 2_000);
        let rooms = vec![salon("!a"), salon("!b"), espace("!espace", &["!a", "!b"])];

        let unread = compter(
            &timelines,
            &markers,
            1_000,
            "@moi:sion.test",
            None,
            &rooms,
            None,
        );
        assert_eq!(unread.room("!a"), 2);
        assert_eq!(unread.room("!b"), 1);
        assert_eq!(unread.space("!espace"), 3);

        // Le salon actif ne compte pas pour lui-même ; l'espace suit.
        let unread = compter(
            &timelines,
            &markers,
            1_000,
            "@moi:sion.test",
            Some("!a"),
            &rooms,
            None,
        );
        assert_eq!(unread.room("!a"), 0);
        assert_eq!(unread.space("!espace"), 1);
    }

    #[test]
    fn fils_a_part_ne_compte_que_les_fils_suivis() {
        let moi = "@moi:sion.test";
        let reponse = |ts: i64, sender: &str, racine: &str| {
            let mut m = message("!a", sender, ts);
            m.thread = Some(sion_matrix::DansFil {
                root_id: racine.into(),
                root_sender_id: None,
                root_user: None,
                root_text: None,
                falling_back: true,
            });
            m
        };
        let mut racine = message("!a", moi, 1_000);
        racine.event_id = "$suivi".into();
        let mut autre = message("!a", "@lou:sion.test", 1_100);
        autre.event_id = "$autre".into();
        let mut timelines = HashMap::new();
        timelines.insert(
            "!a".to_string(),
            timeline(
                "!a",
                vec![
                    racine,
                    autre,
                    // Fil lancé par moi : suivi, compté après son repère.
                    reponse(3_000, "@alex:sion.test", "$suivi"),
                    reponse(4_000, "@alex:sion.test", "$suivi"),
                    // Fil non suivi : jamais compté.
                    reponse(5_000, "@alex:sion.test", "$autre"),
                    reponse(6_000, "@alex:sion.test", "$autre"),
                ],
            ),
        );
        let markers = BTreeMap::from([("!a".to_string(), 2_000)]);
        let fils = BTreeMap::from([("$suivi".to_string(), 3_500)]);
        let suivi = BTreeMap::new();
        let rooms = vec![salon("!a")];
        let conversation = compter(&timelines, &markers, 0, moi, None, &rooms, None);
        assert_eq!(conversation.room("!a"), 4);
        let separe = super::compter_fils(
            &timelines,
            &markers,
            0,
            moi,
            None,
            &rooms,
            None,
            &super::ThreadPrefs { separate: true, markers: &fils, follow: &suivi },
        );
        assert_eq!(separe.room("!a"), 1);
        // Suivre l'autre fil à la main fait compter sa réponse.
        let suivi = BTreeMap::from([("$autre".to_string(), true)]);
        let separe = super::compter_fils(
            &timelines,
            &markers,
            0,
            moi,
            None,
            &rooms,
            None,
            &super::ThreadPrefs { separate: true, markers: &fils, follow: &suivi },
        );
        assert_eq!(separe.room("!a"), 3);
    }

    #[test]
    fn a_room_without_marker_ignores_history_older_than_the_last_seen_time() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!a".to_string(),
            timeline("!a", vec![message("!a", "@autre:sion.test", 900)]),
        );
        let unread = compter(
            &timelines,
            &BTreeMap::new(),
            1_000,
            "@moi:sion.test",
            None,
            &[salon("!a")],
            None,
        );
        assert_eq!(unread, Unread::default());
    }

    /// Un repère persisté d'une session précédente doit rendre non lus les
    /// messages arrivés entre-temps, sans avoir rouvert le salon.
    #[test]
    fn a_persisted_marker_counts_messages_received_while_away() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!a".to_string(),
            timeline(
                "!a",
                vec![
                    message("!a", "@autre:sion.test", 1_000),
                    message("!a", "@autre:sion.test", 4_000),
                ],
            ),
        );
        let mut markers = BTreeMap::new();
        markers.insert("!a".to_string(), 2_000);
        let unread = compter(
            &timelines,
            &markers,
            2_000,
            "@moi:sion.test",
            None,
            &[salon("!a")],
            None,
        );
        assert_eq!(unread.room("!a"), 1);
    }

    /// Tauri écarte le salon d'administration avant tout calcul
    /// (`useNonLusNavigation` : `ch.id === adminRoom`) et ne compte pas les
    /// réponses du robot : aucune pastille sur la salle, aucun report sur
    /// l'espace ni sur le total, et le MP avec le robot ne garde que les
    /// messages humains.
    #[test]
    fn the_admin_room_and_the_bot_never_count_as_unread() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!admin".to_string(),
            timeline(
                "!admin",
                vec![
                    message("!admin", "@greg:sion.test", 1_100),
                    message("!admin", "@conduit:sion.test", 1_200),
                    message("!admin", "@greg:sion.test", 1_300),
                ],
            ),
        );
        // MP avec le robot : l'élection ne le désigne pas, mais ses réponses
        // ne comptent pas et le message humain, si.
        timelines.insert(
            "!bot-dm".to_string(),
            timeline(
                "!bot-dm",
                vec![
                    message("!bot-dm", "@continuwuity:sion.test", 1_100),
                    message("!bot-dm", "@camille:sion.test", 1_200),
                ],
            ),
        );
        // L'espace contient le salon admin et le MP, comme l'agrégat Tauri :
        // le MP est un salon privé, il ne compte pas dans la pastille d'espace
        // (`salonsDansEspace` l'écarte) mais garde la sienne sur la ligne MP.
        let mut mp = salon("!bot-dm");
        mp.is_dm = true;
        let rooms = vec![
            salon("!admin"),
            mp,
            espace("!espace", &["!admin", "!bot-dm"]),
        ];

        let unread = compter(
            &timelines,
            &BTreeMap::new(),
            1_000,
            "@moi:sion.test",
            None,
            &rooms,
            Some("!admin"),
        );
        assert_eq!(unread.room("!admin"), 0);
        // Le MP du robot est la pastille de la ligne de MP : un humain, un.
        assert_eq!(unread.room("!bot-dm"), 1);
        assert_eq!(unread.space("!espace"), 0);

        // Avant que la navigation n'ait élu le salon (démarrage), le filtre
        // d'expéditeur tient déjà : seuls les humains du salon admin restent.
        let unread = compter(
            &timelines,
            &BTreeMap::new(),
            1_000,
            "@moi:sion.test",
            None,
            &rooms,
            None,
        );
        assert_eq!(unread.room("!admin"), 2);
    }

    /// La pastille du bouton MP est la somme des non-lus des conversations
    /// privées (`unreadDMs` côté Tauri) : chaque MP garde aussi sa pastille de
    /// ligne, mais un MP n'est jamais listé par le rail et n'alimente donc pas
    /// la pastille d'un espace.
    #[test]
    fn direct_messages_sum_on_the_dm_button_and_never_feed_a_space() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!mp-a".to_string(),
            timeline(
                "!mp-a",
                vec![
                    message("!mp-a", "@autre:sion.test", 1_200),
                    message("!mp-a", "@autre:sion.test", 1_300),
                    message("!mp-a", "@moi:sion.test", 1_350),
                ],
            ),
        );
        timelines.insert(
            "!mp-b".to_string(),
            timeline(
                "!mp-b",
                vec![message("!mp-b", "@autre:sion.test", 1_400)],
            ),
        );
        let mut markers = BTreeMap::new();
        markers.insert("!mp-a".to_string(), 1_100);
        markers.insert("!mp-b".to_string(), 1_100);
        let rooms = vec![
            mp("!mp-a"),
            mp("!mp-b"),
            espace("!espace", &["!mp-a", "!mp-b"]),
        ];

        let unread = compter(
            &timelines,
            &markers,
            1_000,
            "@moi:sion.test",
            None,
            &rooms,
            None,
        );
        assert_eq!(unread.room("!mp-a"), 2, "pastille de la ligne MP");
        assert_eq!(unread.room("!mp-b"), 1, "pastille de la ligne MP");
        assert_eq!(unread.dms, 3, "somme des MP sur le bouton MP");
        assert_eq!(
            unread.space("!espace"),
            0,
            "un MP n'est pas listé par le rail, il n'alimente pas la pastille d'espace"
        );
    }

    /// Les exclusions de `unreadDMs` : le MP actif, ses propres messages et une
    /// invitation ne portent aucune pastille sur le bouton MP.
    #[test]
    fn active_own_and_invited_direct_messages_do_not_count() {
        let mut timelines = HashMap::new();
        timelines.insert(
            "!actif".to_string(),
            timeline(
                "!actif",
                vec![message("!actif", "@autre:sion.test", 1_500)],
            ),
        );
        timelines.insert(
            "!moi".to_string(),
            timeline("!moi", vec![message("!moi", "@moi:sion.test", 1_500)]),
        );
        timelines.insert(
            "!invite".to_string(),
            timeline(
                "!invite",
                vec![message("!invite", "@autre:sion.test", 1_500)],
            ),
        );
        let mut invitation = mp("!invite");
        invitation.membership = "invite".into();
        let rooms = vec![mp("!actif"), mp("!moi"), invitation];

        let unread = compter(
            &timelines,
            &BTreeMap::new(),
            1_000,
            "@moi:sion.test",
            Some("!actif"),
            &rooms,
            None,
        );
        assert_eq!(unread.dms, 0);
        assert_eq!(unread, Unread::default());
    }

    /// La règle d'agrégation est celle du rail : un salon n'alimente la
    /// pastille de l'espace que s'il y est réellement listé.
    #[test]
    fn only_the_rooms_listed_by_the_rail_feed_the_space_badge() {
        use super::compte_dans_espace;

        assert!(compte_dans_espace(&salon("!general")));

        let mut tableau = salon("!soundboard");
        tableau.is_soundboard = true;
        assert!(!compte_dans_espace(&tableau));

        let mut mp = salon("!mp");
        mp.is_dm = true;
        assert!(!compte_dans_espace(&mp));

        assert!(!compte_dans_espace(&espace("!sub", &[])));

        let mut invitation = salon("!invite");
        invitation.membership = "invite".into();
        assert!(!compte_dans_espace(&invitation));
    }

    /// Capture du 17/11 : « Le Noobistant » affichait 4 alors qu'aucun salon
    /// visible n'avait de pastille et que l'utilisateur venait d'écrire dans le
    /// salon actif. Les 4 venaient du Soundboard (`#soundboard:`, un
    /// `m.space.child` caché du rail) : quatre vidéos reçues après le repère.
    /// La pastille d'espace doit être la somme des pastilles visibles.
    #[test]
    fn a_hidden_soundboard_child_does_not_feed_the_space_badge() {
        let mut timelines = HashMap::new();
        // Salon actif : mes deux derniers messages, donc dernier expéditeur =
        // moi, et le repère vaut leur horodatage.
        timelines.insert(
            "!chihuahua".to_string(),
            timeline(
                "!chihuahua",
                vec![
                    message("!chihuahua", "@autre:sion.test", 1_400),
                    message("!chihuahua", "@moi:sion.test", 1_425),
                    message("!chihuahua", "@moi:sion.test", 1_430),
                ],
            ),
        );
        // Soundboard : quatre messages reçus après 1_430, aucun repère propre.
        timelines.insert(
            "!soundboard".to_string(),
            timeline(
                "!soundboard",
                vec![
                    message("!soundboard", "@picsou:sion.test", 1_443),
                    message("!soundboard", "@picsou:sion.test", 1_444),
                    message("!soundboard", "@picsou:sion.test", 1_445),
                    message("!soundboard", "@picsou:sion.test", 1_448),
                ],
            ),
        );
        // Un vrai salon visible porte deux non-lus : c'est le seul report
        // attendu sur l'espace.
        timelines.insert(
            "!general".to_string(),
            timeline(
                "!general",
                vec![
                    message("!general", "@autre:sion.test", 2_100),
                    message("!general", "@autre:sion.test", 2_200),
                ],
            ),
        );
        // Fil orphelin (salon quitté/absent de la liste) : jamais de pastille.
        timelines.insert(
            "!ghost".to_string(),
            timeline(
                "!ghost",
                vec![
                    message("!ghost", "@autre:sion.test", 1_500),
                    message("!ghost", "@autre:sion.test", 1_600),
                ],
            ),
        );
        let mut markers = BTreeMap::new();
        markers.insert("!chihuahua".to_string(), 1_430);
        markers.insert("!general".to_string(), 2_000);

        let mut soundboard = salon("!soundboard");
        soundboard.is_soundboard = true;
        let sub = espace("!sub", &[]);
        let rooms = vec![
            salon("!chihuahua"),
            salon("!general"),
            soundboard,
            sub,
            espace(
                "!noobistant",
                &["!chihuahua", "!soundboard", "!general", "!ghost", "!sub"],
            ),
        ];

        let unread = compter(
            &timelines,
            &markers,
            1_430,
            "@moi:sion.test",
            Some("!chihuahua"),
            &rooms,
            None,
        );
        assert_eq!(unread.room("!chihuahua"), 0, "salon actif");
        assert_eq!(unread.room("!soundboard"), 0, "tableau sonore masqué");
        assert_eq!(unread.room("!ghost"), 0, "fil orphelin sans salon publié");
        assert_eq!(unread.room("!general"), 2);
        assert_eq!(
            unread.space("!noobistant"),
            2,
            "la pastille d'espace est la somme des pastilles visibles, pas celle du Soundboard"
        );
    }

    #[test]
    fn une_session_de_transcription_ne_compte_aucun_non_lu() {
        let mut session = salon("!session");
        session.is_transcript = true;
        session.transcript_parent = Some("!vocal".into());
        let mut timelines = HashMap::new();
        timelines.insert(
            "!session".to_string(),
            timeline(
                "!session",
                vec![message("!session", "@autre:sion.test", 2_000)],
            ),
        );
        let rooms = vec![salon("!general"), session.clone(), espace("!espace", &["!session"])];
        let unread = compter(
            &timelines,
            &BTreeMap::new(),
            0,
            "@moi:sion.test",
            None,
            &rooms,
            None,
        );
        assert_eq!(unread.room("!session"), 0, "salon de session masqué");
        assert_eq!(unread.space("!espace"), 0, "aucune pastille reportée");
        assert!(!super::compte_dans_espace(&session));
        // Un salon ordinaire, lui, compte toujours.
        assert_eq!(unread.room("!general"), 0); // pas de fil chargé
        assert!(super::compte_dans_espace(&salon("!general")));
    }
}
