//! Unread badges: the core publishes no counter, the interface computes them —
//! messages received after the read marker of the room, without the user's own
//! messages and without the active room, then a sum per space. The markers live
//! in the preferences: without persistence, each restart would begin from zero
//! and no badge would appear.
use super::*;

#[derive(Default, Debug, PartialEq)]
pub(super) struct Unread {
    pub rooms: HashMap<String, usize>,
    pub spaces: HashMap<String, usize>,
    /// Sum of the unread messages of the direct messages: the badge of the DM
    /// button of the rail.
    pub dms: usize,
    /// Sum of the unread messages of the rooms outside any space: the badge of
    /// the Home button. Each room feeds only one badge of the rail.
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

/// A room feeds the badge of its space when it is really listed by the rail of
/// this space: neither a space, nor a soundboard, nor a direct message, nor an
/// invitation.
///
/// The Soundboard of a space is an `m.space.child` like any other, but it is
/// viewed through the dedicated panel and never appears in the rail. Without
/// this filter, its messages would swell the badge of the space while no
/// visible room carries a badge.
pub(super) fn compte_dans_espace(salon: &Salon) -> bool {
    !super::salon_masque(salon)
        && !salon.is_space
        && !salon.is_soundboard
        && !salon.is_dm
        && salon.membership != "invite"
}

/// The rooms stored in a joined space. A space to which the user is only
/// invited does not open from the rail: its rooms already joined go to Home,
/// otherwise they would be seen nowhere.
pub(super) fn rattaches(rooms: &[Salon]) -> HashSet<&str> {
    rooms
        .iter()
        .filter(|room| room.is_space && room.membership == "join")
        .flat_map(|space| space.space_children.iter().map(String::as_str))
        .collect()
}

/// A room of Home: a room that a space would list, but stored in no joined
/// space (joined through a link, a direct invitation…).
pub(super) fn hors_espace(salon: &Salon, rattaches: &HashSet<&str>) -> bool {
    compte_dans_espace(salon) && !rattaches.contains(salon.id.as_str())
}

/// What the threads change to the count, when the display is "Separate
/// threads".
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

/// [`compter`] following the display of the threads. In "Separate threads", a
/// thread reply is not read in the room: it counts when its thread is followed
/// and it is more recent than the marker of this thread, except "also sent to
/// the room", counted like a message of the room.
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
    // The loop goes over the published rooms, not the loaded timelines: an
    // orphan timeline (room left, identifier missing from the list) must not
    // produce a badge.
    for room in rooms {
        // A space, a soundboard or an invitation never carries a room badge.
        // The direct messages stay counted, their badge shows on the direct
        // messages line.
        if room.is_space || room.is_soundboard || room.membership == "invite" || super::salon_masque(room) {
            continue;
        }
        // The administration room never counts, neither for itself nor for its
        // space.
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
            // The answers of the command bot are not messages: a room where it
            // is the only sender stays at zero.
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
        // The direct message keeps its line badge in `rooms` and also feeds the
        // DM button.
        if room.is_dm {
            unread.dms += count;
        }
    }
    // The badge of a space is the sum of the badges of its rooms that can be
    // displayed. A child missing from the published list (room not joined,
    // left) has no timeline and does not count; a soundboard, a direct message
    // or a sub-space is not in the rail and does not count either.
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
    /// Remembers that everything is read in this room. Called when it is opened
    /// and at each message that arrives there: the marker follows the view, and
    /// it is written to the disk (the backend groups the writes).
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
    /// Marker of the rooms never opened: the last time the user read something,
    /// from one session to the next. At the very first launch it does not
    /// exist, and only what arrives after the startup is then counted rather
    /// than the whole reloaded history.
    pub(super) fn read_fallback(&self) -> i64 {
        if self.preferences.last_seen_at > 0 {
            self.preferences.last_seen_at
        } else {
            self.started_at
        }
    }
    /// Read marker of a room (its own marker, otherwise the shared one).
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
    // No `use super::*`: the GPUI prelude exports a `test` attribute.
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
            membership: "join".into(),
            ..Salon::default()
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

    /// The house carries the sum of the rooms stored in no joined space:
    /// neither those of the space, nor the direct messages, nor the
    /// administration room. A space that is only an invitation stores nothing.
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

    /// Only what arrived after the marker is kept, without the user's messages,
    /// and it is summed per space.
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
        // Room never opened: only counted since the launch.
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

        // The active room does not count for itself; the space follows.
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
                    // Thread started by the user: followed, counted after its
                    // marker.
                    reponse(3_000, "@alex:sion.test", "$suivi"),
                    reponse(4_000, "@alex:sion.test", "$suivi"),
                    // Thread not followed: never counted.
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
        // Following the other thread by hand makes its reply count.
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

    /// A marker persisted by a previous session must make the messages that
    /// arrived in the meantime unread, without the room being opened again.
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

    /// The administration room is set aside before any computation and the
    /// answers of the bot do not count: no badge on the room, nothing carried
    /// to the space nor to the total, and the direct message with the bot only
    /// keeps the human messages.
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
        // Direct message with the bot: the election does not designate it, but
        // its answers do not count while the human message does.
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
        // The space contains the admin room and the direct message: the latter
        // does not count in the badge of the space but keeps its own on the DM
        // line.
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
        // The direct message of the bot is the badge of the DM line: one human,
        // one.
        assert_eq!(unread.room("!bot-dm"), 1);
        assert_eq!(unread.space("!espace"), 0);

        // Before the navigation elected the room (startup), the sender filter
        // already holds: only the humans of the admin room are left.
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

    /// The badge of the DM button is the sum of the unread messages of the
    /// direct messages: each one also keeps its line badge, but a direct
    /// message is never listed by the rail and so does not feed the badge of a
    /// space.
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

    /// Exclusions: the active direct message, the user's own messages and an
    /// invitation carry no badge on the DM button.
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

    /// The aggregation rule is that of the rail: a room only feeds the badge of
    /// the space when it is really listed there.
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

    /// A space showed 4 while no visible room had a badge and the user had just
    /// written in the active room. The 4 came from the Soundboard
    /// (`#soundboard:`, an `m.space.child` hidden from the rail): videos
    /// received after the marker. The badge of a space must be the sum of the
    /// visible badges.
    #[test]
    fn a_hidden_soundboard_child_does_not_feed_the_space_badge() {
        let mut timelines = HashMap::new();
        // Active room: the user's last two messages, so the last sender is the
        // user, and the marker equals their timestamp.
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
        // Soundboard: four messages received after 1_430, no marker of its own.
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
        // A real visible room carries two unread messages: this is the only sum
        // expected on the space.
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
        // Orphan timeline (room left/missing from the list): never a badge.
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
        // An ordinary room always counts.
        assert_eq!(unread.room("!general"), 0); // no loaded timeline
        assert!(super::compte_dans_espace(&salon("!general")));
    }
}
