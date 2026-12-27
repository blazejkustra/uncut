//! A message on its way to the agent. What it points at goes in front of its words as `@name`,
//! beside a list of what the names mean.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use uncut_protocol::agent::{
    AgentImage, Area, ExportSpans, ImageType, Mention, MentionKind, MentionLabel, Message, Range,
    Span,
};
use uncut_ui::agent::{self as ui, Chip, ChipKind};

use crate::models;

pub const MOST_IMAGES: usize = 4;
pub const LARGEST_IMAGE: u64 = 5 * 1024 * 1024;

/// The prompt as the agent reads it, without the pictures.
pub fn prompt_of(text: &str, chips: &[Chip]) -> String {
    let skills = chips.iter().filter_map(|chip| match &chip.kind {
        ChipKind::Skill(id) => Some(format!("/{id}")),
        _ => None,
    });
    let names = chips.iter().filter(|chip| mention_of(chip).is_some());
    let names = names.map(|chip| format!("@{}", chip.label));
    let files = chips.iter().filter_map(|chip| match &chip.kind {
        ChipKind::File(path) if picture_type(path).is_none() => Some(path.replace(' ', "\\ ")),
        _ => None,
    });
    let words = std::iter::once(text.trim().to_string());
    let parts = skills.chain(names).chain(files).chain(words);
    let parts: Vec<String> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" ")
}

fn mention_of(chip: &Chip) -> Option<Mention> {
    let frame = chip.frame.map(|frame| frame.round() as i64);
    let at_frame = || frame.map(|frame| format!("frame:{frame}"));
    let (kind, id) = match &chip.kind {
        ChipKind::Media(id) => (MentionKind::Media, id.clone()),
        ChipKind::Item(id) => (MentionKind::Item, id.clone()),
        ChipKind::Track(id) => (MentionKind::Track, id.clone()),
        ChipKind::Effect(item, module) => (MentionKind::Effect, format!("{item}/{module}")),
        ChipKind::Transition(item) => (MentionKind::Transition, item.clone()),
        ChipKind::Marker => (MentionKind::Marker, at_frame()?),
        ChipKind::Moment => (MentionKind::Moment, at_frame()?),
        ChipKind::Range(from, to) => (MentionKind::Range, format!("range:{from}-{to}")),
        ChipKind::Area(area, until) => {
            let (x, y) = (area.x.round(), area.y.round());
            let when = match until {
                Some(until) => format!("{}-{until}", frame?),
                None => frame?.to_string(),
            };
            (MentionKind::Region, format!("region:{when}:{x},{y}"))
        }
        _ => return None,
    };
    let is_stretch = matches!(chip.kind, ChipKind::Area(_, Some(_)));
    let has_frame = matches!(kind, MentionKind::Marker | MentionKind::Moment)
        || (kind == MentionKind::Region && !is_stretch);
    Some(Mention {
        kind,
        id,
        label: chip.label.clone(),
        range: match chip.kind {
            ChipKind::Range(from, to) => Some(Range {
                start: from.floor() as i64,
                end: to.floor() as i64,
            }),
            ChipKind::Area(_, Some(until)) => frame.map(|start| Range {
                start,
                end: until.floor() as i64,
            }),
            _ => None,
        },
        frame: frame.filter(|_| has_frame),
        area: match chip.kind {
            ChipKind::Area(area, _) => Some(Area {
                x: area.x.round() as i64,
                y: area.y.round() as i64,
                w: area.w.round() as i64,
                h: area.h.round() as i64,
            }),
            _ => None,
        },
    })
}

fn picture_type(path: &str) -> Option<ImageType> {
    let ending = Path::new(path).extension()?.to_str()?.to_lowercase();
    match ending.as_str() {
        "png" => Some(ImageType::Png),
        "jpg" | "jpeg" => Some(ImageType::Jpeg),
        "gif" => Some(ImageType::Gif),
        "webp" => Some(ImageType::Webp),
        _ => None,
    }
}

fn picture_of(format: &str) -> Option<ImageType> {
    let all = [
        ImageType::Png,
        ImageType::Jpeg,
        ImageType::Gif,
        ImageType::Webp,
    ];
    all.into_iter().find(|it| it.name() == format)
}

fn checked(label: &str, bytes: &[u8], mime_type: ImageType) -> Result<AgentImage, String> {
    if bytes.len() as u64 > LARGEST_IMAGE {
        return Err(format!(
            "{label} is larger than 5 MB, the most for a picture."
        ));
    }
    Ok(AgentImage {
        name: label.to_string(),
        mime_type,
        data: STANDARD.encode(bytes),
    })
}

fn image_of(chip: &Chip) -> Option<Result<AgentImage, String>> {
    let label = &chip.label;
    match &chip.kind {
        ChipKind::Image { format, bytes } => Some(match picture_of(format) {
            Some(mime_type) => checked(label, bytes, mime_type),
            None => Err("A picture has to be PNG, JPEG, GIF or WebP.".to_string()),
        }),
        ChipKind::File(path) => {
            let mime_type = picture_type(path)?;
            let is_large = std::fs::metadata(path).is_ok_and(|it| it.len() > LARGEST_IMAGE);
            if is_large {
                return Some(Err(format!(
                    "{label} is larger than 5 MB, the most for a picture."
                )));
            }
            Some(match std::fs::read(path) {
                Ok(bytes) => checked(label, &bytes, mime_type),
                Err(_) => Err(format!("{label} can't be read any more.")),
            })
        }
        _ => None,
    }
}

fn span((from, to): (f64, f64)) -> Span {
    Span { from, to }
}

/// Reads the pictures from the disk. The error is a sentence for the user.
pub fn to_send(agent: &str, message: &ui::Message) -> Result<Message, String> {
    let images = message.chips.iter().filter_map(image_of);
    let images = images.collect::<Result<Vec<_>, _>>()?;
    if images.len() > MOST_IMAGES {
        return Err(format!("A message can carry {MOST_IMAGES} pictures."));
    }
    let mentions: Vec<Mention> = message.chips.iter().filter_map(mention_of).collect();
    let (provider, model) = models::chosen(&message.model);
    let place = &message.place;
    let ranges = ExportSpans {
        marks: place.marks.map(span),
        selection: place.selection.map(span),
    };
    let has_range = place.marks.is_some() || place.selection.is_some();
    Ok(Message {
        prompt: prompt_of(&message.text, &message.chips),
        frame: Some(place.frame.round() as i64),
        selected: place.selected.clone(),
        mentions: (!mentions.is_empty()).then_some(mentions),
        provider: Some(provider),
        model,
        effort: Some(models::effort(message.effort)),
        access: Some(models::access(message.access)),
        images: (!images.is_empty()).then_some(images),
        ranges: has_range.then_some(ranges),
        agent_id: Some(agent.to_string()),
    })
}

/// A message that waited goes out as the choices stand now. The project it was saved in chooses
/// nothing.
pub fn in_manner(message: Message, agent: &str, manner: &ui::Manner) -> Message {
    let (provider, model) = models::chosen(&manner.model);
    Message {
        provider: Some(provider),
        model,
        effort: Some(models::effort(manner.effort)),
        access: Some(models::access(manner.access)),
        agent_id: Some(agent.to_string()),
        ..message
    }
}

/// The words of a prompt and the names in front of them, as when it was sent before this start.
pub fn read_back(prompt: &str, mentions: &[MentionLabel]) -> (String, Vec<Chip>) {
    let mut rest = prompt;
    let mut chips = Vec::new();
    while let Some(mention) = mentions.iter().find(|it| starts_with(rest, &it.label)) {
        rest = rest[mention.label.len() + 1..].trim_start();
        chips.push(Chip {
            kind: ChipKind::Earlier,
            label: mention.label.clone(),
            frame: None,
            picture: None,
        });
    }
    (rest.to_string(), chips)
}

fn starts_with(text: &str, label: &str) -> bool {
    let rest = text.strip_prefix('@').and_then(|it| it.strip_prefix(label));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn chip(kind: ChipKind, label: &str, frame: Option<f64>) -> Chip {
        Chip {
            kind,
            label: label.to_string(),
            frame,
            picture: None,
        }
    }

    #[test]
    fn what_it_points_at_goes_in_front_and_comes_back() {
        let chips = [
            chip(
                ChipKind::Item("shot-4".into()),
                "The lighthouse",
                Some(315.0),
            ),
            chip(ChipKind::Moment, "0:12", Some(360.0)),
            chip(ChipKind::Skill("captions".into()), "Captions", None),
            chip(
                ChipKind::File("/tmp/my notes.txt".into()),
                "my notes.txt",
                None,
            ),
        ];
        let message = ui::Message {
            text: "Brighten it".into(),
            chips: chips.to_vec(),
            ..ui::Message::default()
        };
        let sent = to_send("ag-main", &message).unwrap();
        assert_eq!(
            sent.prompt,
            "/captions @The lighthouse @0:12 /tmp/my\\ notes.txt Brighten it"
        );
        let mentions = sent.mentions.unwrap();
        assert_eq!(
            (mentions[0].id.as_str(), mentions[0].frame),
            ("shot-4", None)
        );
        assert_eq!(
            (mentions[1].id.as_str(), mentions[1].frame),
            ("frame:360", Some(360))
        );

        let labels: Vec<_> = mentions
            .iter()
            .map(|it| MentionLabel {
                kind: it.kind,
                label: it.label.clone(),
            })
            .collect();
        let (text, chips) = read_back("@The lighthouse @0:12 Brighten it", &labels);
        assert_eq!(text, "Brighten it");
        assert_eq!(chips.len(), 2);
        let (text, chips) = read_back("Ask @0:12", &labels);
        assert_eq!((text.as_str(), chips.len()), ("Ask @0:12", 0));
    }

    #[test]
    fn pictures_that_cannot_go_are_refused_in_words() {
        let picture = |format: &str, size: usize| {
            let kind = ChipKind::Image {
                format: format.into(),
                bytes: Arc::new(vec![0; size]),
            };
            chip(kind, "Pasted picture", None)
        };
        let send = |chips: Vec<Chip>| {
            let message = ui::Message {
                chips,
                ..ui::Message::default()
            };
            to_send("ag-main", &message)
        };
        let sent = send(vec![picture("image/png", 3)]).unwrap();
        assert_eq!(sent.images.unwrap()[0].data, "AAAA");
        assert!(send(vec![picture("image/tiff", 3)]).is_err());
        assert!(send(vec![picture("image/png", 6 * 1024 * 1024)]).is_err());
        assert!(send(vec![picture("image/png", 3); 5]).is_err());
    }
}
