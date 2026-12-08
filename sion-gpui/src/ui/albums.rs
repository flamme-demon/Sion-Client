//! Visual grouping only: Matrix messages, their IDs and reactions stay intact.
use sion_matrix::Message;
use std::ops::Range;

fn eligible(message: &Message) -> bool {
    !message.sender_id.is_empty()
        && !message.event_id.is_empty()
        // La citation de repli d'une réponse de fil (pour les clients sans
        // fils) n'est pas une vraie réponse : l'image reste groupable.
        && (message.reply_to.is_none() || message.thread.as_ref().is_some_and(|thread| thread.falling_back))
        && message.poll.is_none()
        && message.edited != Some(true)
        && message
            .attachments
            .as_ref()
            .is_some_and(|a| a.len() == 1 && a[0].mime_type.starts_with("image/"))
}

fn local_day(ts: i64) -> Option<chrono::NaiveDate> {
    chrono::DateTime::from_timestamp_millis(ts)
        .map(|date| date.with_timezone(&chrono::Local).date_naive())
}

/// One minute between neighbours and three minutes overall; unlike Tauri there
/// is no image-count cap, so a pasted batch stays one mosaic instead of leaving
/// a lone 11th image in its own bubble. A caption starts an album; a second
/// caption, reply, edit, day or author always starts a separate row.
pub(super) fn groups(messages: &[Message]) -> Vec<Range<usize>> {
    let mut groups: Vec<Range<usize>> = vec![];
    for (index, message) in messages.iter().enumerate() {
        let extend = groups.last().is_some_and(|group| {
            let first = &messages[group.start];
            let previous = &messages[group.end - 1];
            eligible(previous)
                && eligible(message)
                && message.text.trim().is_empty()
                && message.formatted_body.as_ref().is_none_or(|s| s.is_empty())
                && message.sender_id == first.sender_id
                // Jamais un album à cheval entre un fil et le salon.
                && message.thread.as_ref().map(|t| &t.root_id) == first.thread.as_ref().map(|t| &t.root_id)
                && message.ts >= previous.ts
                && message.ts.saturating_sub(previous.ts) <= 60_000
                && message.ts.saturating_sub(first.ts) <= 180_000
                && local_day(first.ts).is_some_and(|day| Some(day) == local_day(message.ts))
        });
        if extend {
            groups.last_mut().unwrap().end += 1;
        } else {
            groups.push(index..index + 1);
        }
    }
    groups
}

pub(super) fn row_for_message(groups: &[Range<usize>], index: usize) -> Option<usize> {
    let row = groups.partition_point(|group| group.end <= index);
    groups
        .get(row)
        .filter(|group| group.contains(&index))
        .map(|_| row)
}

pub(super) fn ratio(message: &Message) -> f32 {
    message
        .attachments
        .as_ref()
        .and_then(|a| a.first())
        .and_then(|a| a.width.zip(a.height))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .map(|(w, h)| (w as f32 / h as f32).clamp(0.5, 2.))
        .unwrap_or(1.)
}

/// Joint rows of one to three images, minimizing the same aspect-ratio cost
/// as lignesMosaique. Work depends on the album length, never the history.
pub(super) fn lines(messages: &[Message]) -> Vec<Range<usize>> {
    let count = messages.len();
    let mut costs = vec![0.; count + 1];
    let mut lengths = vec![0; count];
    for start in (0..count).rev() {
        costs[start] = f32::INFINITY;
        let mut sum = 0.;
        for length in 1..=3.min(count - start) {
            sum += ratio(&messages[start + length - 1]);
            let cost = (1. / sum - 1. / 3.25_f32).powi(2)
                + if length == 1 && count > 1 { 0.12 } else { 0. }
                + costs[start + length];
            if cost < costs[start] {
                costs[start] = cost;
                lengths[start] = length;
            }
        }
    }
    let mut result = vec![];
    let mut start = 0;
    while start < count {
        let end = start + lengths[start];
        result.push(start..end);
        start = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{groups, lines, ratio, row_for_message};
    use sion_matrix::{Message, PieceJointe};

    fn photo(index: usize) -> Message {
        Message {
            id: format!("image-{index}"),
            event_id: format!("$image-{index}"),
            transaction_id: None,
            sender_id: "@alice:test".into(),
            user: "Alice".into(),
            role: "user",
            avatar_url: None,
            ts: 1_790_000_000_000 + index as i64 * 1000,
            text: String::new(),
            formatted_body: None,
            msgtype: Some("m.image".into()),
            edited: None,
            reply_to: None,
            reactions: None,
            poll: None,
            thread: None,
            thread_summary: None,
            attachments: Some(vec![PieceJointe {
                id: format!("a-{index}"),
                name: "photo.png".into(),
                size: 100,
                mime_type: "image/png".into(),
                url: format!("mxc://test/{index}"),
                thumbnail_url: None,
                width: Some(1000),
                height: Some(1000),
            }]),
        }
    }

    #[test]
    fn captions_context_authors_and_time_boundaries_preserve_events() {
        let mut images: Vec<_> = (0..4).map(photo).collect();
        images[0].text = "Une seule légende pour l'album".into();
        assert_eq!(groups(&images), vec![0..4]);
        for field in 0..5 {
            let mut changed = images.clone();
            match field {
                0 => changed[2].text = "Nouvelle légende".into(),
                1 => changed[2].formatted_body = Some("<b>Contexte</b>".into()),
                2 => changed[2].edited = Some(true),
                3 => changed[2].sender_id = "@bob:test".into(),
                _ => changed[2].attachments = None,
            }
            let rows = groups(&changed);
            assert!(rows.iter().any(|row| row.start == 2));
            assert_eq!(
                rows.iter().flat_map(|r| r.clone()).collect::<Vec<_>>(),
                (0..4).collect::<Vec<_>>()
            );
        }
        images[2].ts = images[1].ts + 60_001;
        images[3].ts = images[2].ts + 1;
        assert_eq!(groups(&images), vec![0..2, 2..4]);
        images[2].ts = images[1].ts - 1;
        assert_eq!(groups(&images)[0], 0..2);
    }

    #[test]
    fn day_span_count_and_edited_boundaries_never_make_unbounded_albums() {
        use chrono::{TimeZone, Timelike};
        let mut images: Vec<_> = (0..1500).map(photo).collect();
        assert_eq!(groups(&images[..11]), vec![0..11]);
        let rows = groups(&images);
        assert_eq!(rows.len(), 9);
        assert!(rows[..8].iter().all(|r| r.len() == 181));
        assert_eq!(rows[8].len(), 52);
        for (index, image) in images[..5].iter_mut().enumerate() {
            image.ts = images_base() + index as i64 * 60_000;
        }
        assert_eq!(groups(&images[..5]), vec![0..4, 4..5]);
        let now = chrono::Local
            .timestamp_millis_opt(images_base())
            .single()
            .unwrap();
        let midnight = now
            .with_hour(23)
            .unwrap()
            .with_minute(59)
            .unwrap()
            .with_second(59)
            .unwrap();
        images[0].ts = midnight.timestamp_millis();
        images[1].ts = images[0].ts + 2000;
        assert_eq!(groups(&images[..2]), vec![0..1, 1..2]);
    }
    #[test]
    fn thread_images_group_despite_their_fallback_quote_but_never_with_the_room() {
        let in_thread = |mut message: Message, falling_back: bool| {
            message.thread = Some(sion_matrix::DansFil {
                root_id: "$root".into(),
                root_sender_id: None,
                root_user: None,
                root_text: None,
                falling_back,
            });
            message.reply_to = Some(sion_matrix::Reponse {
                event_id: "$root".into(),
                sender_id: None,
                user: None,
                text: None,
                msgtype: None,
                attachment_name: None,
            });
            message
        };
        // Deux images envoyées au fil : citation de repli, même album.
        let images = vec![in_thread(photo(0), true), in_thread(photo(1), true)];
        assert_eq!(groups(&images), vec![0..2]);
        // Une vraie réponse citée reste à part.
        let quoted = vec![in_thread(photo(0), true), in_thread(photo(1), false)];
        assert_eq!(groups(&quoted), vec![0..1, 1..2]);
        // Une image du fil puis une image du salon : deux lignes.
        let mixed = vec![in_thread(photo(0), true), photo(1)];
        assert_eq!(groups(&mixed), vec![0..1, 1..2]);
    }

    fn images_base() -> i64 {
        1_790_000_000_000
    }

    #[test]
    fn row_identity_and_mosaic_coverage_survive_prepend_remove_and_invalid_sizes() {
        let images: Vec<_> = (0..10).map(photo).collect();
        for count in 1..=10 {
            let rows = lines(&images[..count]);
            assert_eq!(
                rows.iter().flat_map(|r| r.clone()).collect::<Vec<_>>(),
                (0..count).collect::<Vec<_>>()
            );
            assert!(rows.iter().all(|r| (1..=3).contains(&r.len())));
        }
        assert_eq!(lines(&images[..2]), vec![0..2]);
        let mut invalid = images[0].clone();
        invalid.attachments.as_mut().unwrap()[0].width = Some(-5);
        assert_eq!(ratio(&invalid), 1.);
        invalid.attachments.as_mut().unwrap()[0].width = Some(i64::MAX);
        assert_eq!(ratio(&invalid), 2.);
        let mut split = images.clone();
        split[5].text = "Nouvel album".into();
        let rows = groups(&split);
        assert_eq!(row_for_message(&rows, 7), Some(1));
        assert_eq!(row_for_message(&rows, 10), None);
        let old: Vec<_> = rows.iter().map(|r| &split[r.clone()]).collect();
        let mut prepended = vec![photo(20)];
        prepended[0].attachments = None;
        prepended.extend(split.clone());
        let new_ranges = groups(&prepended);
        let new: Vec<_> = new_ranges.iter().map(|r| &prepended[r.clone()]).collect();
        assert_eq!(
            super::super::chat::changed_rows(&old, &new),
            Some((0..1, 2))
        );
    }
}
