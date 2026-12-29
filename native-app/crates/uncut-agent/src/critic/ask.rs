//! What the critic is shown: the film as frames and facts, and nothing of the agent's own words but
//! the fixes it claims.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uncut_compat::number::{to_fixed, to_text};
use uncut_model::Canvas;
use uncut_protocol::agent::{
    AgentPlan, ApprovedBy, Brief, IntendedFinding, Review, Storyboard, Weight,
};

use super::{Claim, Measured, Shown};
use crate::plan::{CATEGORIES, Rubric, sound_words};

pub struct Asked<'a> {
    pub round: usize,
    pub canvas: &'a Canvas,
    /// The first frame of what is judged and the one after its end.
    pub frames: (i64, i64),
    pub plan: &'a AgentPlan,
    pub request: &'a str,
    pub kit: String,
    pub skills: Vec<(String, Vec<String>)>,
    pub rubric: &'a Rubric,
    pub previous: Option<&'a Review>,
    pub claims: &'a [Claim],
    pub measured: &'a [Measured],
    pub sound: Vec<String>,
    pub motion: Vec<String>,
    /// About words that are too small to read.
    pub sizes: Vec<String>,
    /// About the prompt that the film shows being typed.
    pub typed: Option<String>,
    /// What is true about the making of the film.
    pub making: String,
    pub shown: &'a [Shown],
}

/// As Claude Code reads a message of the user.
pub fn message(asked: &Asked) -> Value {
    let mut content = vec![json!({ "type": "text", "text": text(asked) })];
    for shown in asked.shown {
        let data = STANDARD.encode(&shown.picture.bytes);
        let source = json!({ "type": "base64", "media_type": shown.picture.kind, "data": data });
        content.push(json!({ "type": "text", "text": shown.label }));
        content.push(json!({ "type": "image", "source": source }));
    }
    json!({ "type": "user", "message": { "role": "user", "content": content } })
}

fn text(asked: &Asked) -> String {
    let AgentPlan {
        brief,
        storyboard,
        intended,
        ..
    } = asked.plan;
    let no_brief = || "<brief>None written: judge it as a short video.</brief>".to_string();
    let parts = [
        Some(about(asked)),
        Some(brief.as_ref().map_or_else(no_brief, of_brief)),
        section("request", &[data(asked.request)]),
        section("brand", std::slice::from_ref(&asked.kit)),
        storyboard.as_ref().map(of_storyboard),
        section("skill-checklists", &checklists(&asked.skills)),
        section("sound", &with_checks(asked, "sound", &asked.sound)),
        Some(of_rubric(asked.rubric)),
        section(
            "intended",
            &of_intended(intended.as_deref().unwrap_or_default()),
        ),
        asked.previous.map(last_round),
        section("claimed-fixes", &of_claims(asked.claims)),
        section("motion", &with_checks(asked, "motion", &asked.motion)),
        section("sizes", &asked.sizes),
        section("typed-prompt", asked.typed.as_slice()),
        section("making", std::slice::from_ref(&asked.making)),
        section("layout-checks", &with_checks(asked, "layout", &[])),
        Some(of_pictures(asked.shown)),
        Some("Answer with the JSON object only.".to_string()),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n")
}

/// None when there is nothing in it.
fn section(name: &str, lines: &[String]) -> Option<String> {
    let lines: Vec<_> = lines.iter().filter(|line| !line.is_empty()).collect();
    let lines = lines.iter().map(|line| line.as_str()).collect::<Vec<_>>();
    (!lines.is_empty()).then(|| format!("<{name}>\n{}\n</{name}>", lines.join("\n")))
}

/// Words of the user or of a file can't close a part of the message.
fn data(text: &str) -> String {
    text.trim().replace('<', "‹").replace('>', "›")
}

fn about(asked: &Asked) -> String {
    let Canvas {
        width, height, fps, ..
    } = asked.canvas;
    let (start, end) = asked.frames;
    let count = end - start;
    let seconds = to_fixed(count as f64 / fps, 1);
    let part = match start {
        0 => String::new(),
        _ => format!(
            " It is a part of a longer timeline, f {start} to f {end}: judge only this part, and give its times on the timeline."
        ),
    };
    format!(
        "Round {}. The video: {}×{} at {} fps, {seconds} s ({count} frames). Frame n is at n / {} s.{part}",
        asked.round,
        to_text(*width),
        to_text(*height),
        to_text(*fps),
        to_text(*fps)
    )
}

fn of_brief(brief: &Brief) -> String {
    let lines = [
        ("film", brief.film.clone()),
        ("type", brief.kind.clone().unwrap_or_default()),
        ("audience", brief.audience.clone()),
        ("duration", brief.duration.clone()),
        ("formats", brief.formats.join("; ")),
        ("assets", brief.assets.join("; ")),
        ("visual", brief.visual.clone()),
        ("hard lines", brief.hard_lines.join("; ")),
        ("notes", brief.notes.clone().unwrap_or_default()),
    ];
    let lines = lines.iter().filter(|(_, words)| !words.is_empty());
    let lines: Vec<_> = lines
        .map(|(name, words)| format!("{name}: {}", data(words)))
        .collect();
    format!("<brief>\n{}\n</brief>", lines.join("\n"))
}

fn of_storyboard(storyboard: &Storyboard) -> String {
    let beats = storyboard.beats.iter().enumerate().map(|(number, beat)| {
        let assets = match beat.assets.is_empty() {
            true => String::new(),
            false => format!(", real assets: {}", data(&beat.assets.join(", "))),
        };
        let sound = beat.sound.as_deref().filter(|sound| !sound.is_empty());
        let sound = sound.map(|sound| format!(", on {}", data(sound)));
        format!(
            "{}. {} to {} s {}: {} to {} ({}){assets}{}",
            number + 1,
            to_text(beat.start),
            to_text(beat.end),
            data(&beat.title),
            data(&beat.entry),
            data(&beat.exit),
            data(&beat.purpose),
            sound.unwrap_or_default()
        )
    });
    let is_users = storyboard.approved_by == Some(ApprovedBy::User);
    let whose = match is_users {
        true => "The maker's plan, as the user changed it: the film has to follow it.",
        false => "The maker's own plan for the film.",
    };
    let note = storyboard.note.as_deref().filter(|note| !note.is_empty());
    let note = note.map(|note| format!("\nThe user said about it: {}", data(note)));
    format!(
        "<storyboard>\n{whose}{}\n{}\n{}\n</storyboard>",
        note.unwrap_or_default(),
        data(&storyboard.summary),
        beats.collect::<Vec<_>>().join("\n")
    )
}

fn checklists(skills: &[(String, Vec<String>)]) -> Vec<String> {
    let skills = skills.iter().filter(|(_, lines)| !lines.is_empty());
    let told = skills.map(|(name, lines)| {
        let lines: Vec<_> = lines
            .iter()
            .map(|line| format!("- {}", data(line)))
            .collect();
        format!("{name}:\n{}", lines.join("\n"))
    });
    told.collect()
}

fn part_of(measured: &Measured) -> &'static str {
    match measured.rule.split(':').next() {
        Some("sound") => "sound",
        Some("motion") => "motion",
        _ => "layout",
    }
}

fn with_checks(asked: &Asked, part: &str, lines: &[String]) -> Vec<String> {
    let found = asked.measured.iter().filter(|it| part_of(it) == part);
    let found = found.map(|it| {
        let weight = if it.is_hard { "fails" } else { "check" };
        let at = it.at.map(|at| format!(" at {} s", to_text(at)));
        format!("{weight}{}: {}", at.unwrap_or_default(), data(&it.what))
    });
    lines.iter().cloned().chain(found).collect()
}

fn meaning(category: &str) -> &'static str {
    match category {
        "hook" => {
            "the first 2 s make a stranger stop scrolling (motion or a claim on frame 0, no slow fade from black)"
        }
        "readability" => {
            "every word meant to be read (titles, captions, headlines, the storyboard's quoted words) can be read at 360 px wide on a phone, in the time it's on screen; nothing clipped, overflowing or off-centre"
        }
        "motion" => {
            "moves have intent and settle, nothing jitters; changes land on the music's beats, no pops or flashes of a few frames, no hold over 1 s where something should move"
        }
        "variety" => {
            "shots change often enough for this kind of video, no two scenes look the same, no empty or held frames that say nothing"
        }
        "sound" => {
            "from the <sound> sheet, you can't hear it, judged against what the user asked for: music whose tempo fits the cutting, big moments on its beats, each effect on something that changes on screen, the voice never masked"
        }
        _ => {
            "the kit's colours, fonts and logo files exactly, real footage and copy where the brief planned them, nothing invented"
        }
    }
}

fn of_rubric(rubric: &Rubric) -> String {
    let rows = CATEGORIES.map(|category| {
        let Some(bar) = rubric.bar(category) else {
            return format!("- {category}: not applicable to this video, don't score it");
        };
        let level = match rubric.weight(category) {
            Weight::Required => "required",
            _ => "optional",
        };
        let sound = match category {
            "sound" => format!("; sound profile {}", sound_words(rubric.sound)),
            _ => String::new(),
        };
        format!(
            "- {category}: {level}, pass at {}: {}{sound}",
            to_text(bar),
            meaning(category)
        )
    });
    let hard = rubric.hard.iter();
    let hard = hard.filter(|kind| !["unverified-fix", "other"].contains(kind));
    let hard: Vec<_> = hard.copied().collect();
    let kind = rubric.kind.as_deref().map(|kind| format!(" {kind}"));
    format!(
        "<rubric{}>\n{}\nBlockers for this video: {}. Anything else is a defect.\nPass: no blockers, every scored category at its bar, every claimed fix verified.\n</rubric>",
        kind.unwrap_or_default(),
        rows.join("\n"),
        hard.join(", ")
    )
}

fn of_intended(marked: &[IntendedFinding]) -> Vec<String> {
    if marked.is_empty() {
        return Vec::new();
    }
    let lines = marked.iter().map(|it| {
        let from = it.from.map(|from| format!(" at {} s", to_text(from)));
        format!(
            "{}{}: {}",
            it.kind,
            from.unwrap_or_default(),
            data(&it.what)
        )
    });
    let head = "The user marked these as intended: don't raise them again.".to_string();
    std::iter::once(head).chain(lines).collect()
}

fn last_round(review: &Review) -> String {
    let id = |id: &Option<String>| id.clone().unwrap_or_else(|| "?".to_string());
    let blockers = review.blockers.iter().flatten().map(|it| {
        let at = it.at.map(|at| format!(" at {} s", to_text(at)));
        let at = at.unwrap_or_default();
        format!(
            "{} (blocker, {}){at}: {}",
            id(&it.id),
            it.kind,
            data(&it.what)
        )
    });
    let defects = review.defects.iter().map(|it| {
        let at = to_text(it.at);
        format!("{} at {at} s: {}", id(&it.id), data(&it.what))
    });
    let lines: Vec<_> = blockers.chain(defects).collect();
    format!("<last-round>\n{}\n</last-round>", lines.join("\n"))
}

fn of_claims(claims: &[Claim]) -> Vec<String> {
    if claims.is_empty() {
        return Vec::new();
    }
    let lines = claims.iter().map(|claim| {
        let at = claim.at.map(|at| format!(" (at {} s)", to_text(at)));
        format!(
            "{}{}, was: {}; the editor: {}",
            claim.defect,
            at.unwrap_or_default(),
            data(&claim.was),
            data(&claim.what)
        )
    });
    let head = "The editor says it fixed these. Check each on the new frames.".to_string();
    std::iter::once(head).chain(lines).collect()
}

fn of_pictures(shown: &[Shown]) -> String {
    let lines = shown.iter().enumerate();
    let lines = lines.map(|(number, it)| format!("Image {}: {}", number + 1, it.label));
    let lines = lines.collect::<Vec<_>>().join("\n");
    format!("<images>\n{lines}\n</images>")
}
