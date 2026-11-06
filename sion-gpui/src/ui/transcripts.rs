use super::*;

fn session_id(event: &sion_matrix::EvenementSion) -> &str {
    event.content["session"].as_str().unwrap_or("")
}

fn meetings(events: &[sion_matrix::EvenementSion]) -> Vec<(String, i64)> {
    let mut sessions = BTreeMap::<String, i64>::new();
    for event in events
        .iter()
        .filter(|event| event.type_ == "com.sion.transcript")
    {
        sessions
            .entry(session_id(event).into())
            .and_modify(|ts| *ts = (*ts).min(event.ts))
            .or_insert(event.ts);
    }
    let mut sessions: Vec<_> = sessions.into_iter().collect();
    sessions.sort_by_key(|(_, ts)| *ts);
    sessions
}

impl SionApp {
    pub(super) fn transcript_meetings(&self) -> Vec<(String, i64)> {
        self.preferences
            .active_room
            .as_ref()
            .and_then(|room| self.transcripts.get(room))
            .map(|events| meetings(events))
            .unwrap_or_default()
    }

    pub(super) fn selected_transcript(&self) -> Vec<sion_matrix::EvenementSion> {
        let Some(room) = &self.preferences.active_room else {
            return vec![];
        };
        let Some(events) = self.transcripts.get(room) else {
            return vec![];
        };
        let meetings = meetings(events);
        let chosen = self
            .transcript_sessions
            .get(room)
            .filter(|id| meetings.iter().any(|(known, _)| known == *id))
            .or_else(|| meetings.last().map(|(id, _)| id));
        events
            .iter()
            .filter(|event| {
                event.type_ == "com.sion.transcript"
                    && chosen.is_some_and(|id| id == session_id(event))
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{meetings, session_id};
    use serde_json::{Value, json};
    #[test]
    fn distinct_meetings_and_legacy_segments_stay_separate() {
        let event = |session: Value, ts| sion_matrix::EvenementSion {
            salon: "!test".into(),
            event_id: format!("${ts}"),
            type_: "com.sion.transcript".into(),
            sender: "@test:sion.test".into(),
            ts,
            content: json!({"text": "Une phrase", "session": session}),
        };
        let events = vec![
            event(json!("réunion-b"), 30),
            event(Value::Null, 5),
            event(json!("réunion-a"), 10),
            event(json!("réunion-b"), 20),
        ];
        assert_eq!(
            meetings(&events),
            vec![
                ("".into(), 5),
                ("réunion-a".into(), 10),
                ("réunion-b".into(), 20)
            ]
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| session_id(event) == "réunion-b")
                .count(),
            2
        );
    }
}
