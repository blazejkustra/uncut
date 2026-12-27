//! `review_submit`: a round of Uncut's critic over the film as it is now.

use serde_json::{Value, json};
use uncut_compat::number::{round, to_text};
use uncut_model::Frame;
use uncut_protocol::agent::{
    AgentPlan, CardKind, CriticRun, CriticStatus, ItemCard, Review, ReviewRange, Weight,
};
use uncut_store::iso_now;

use super::arguments::words;
use super::frames::{FIX_GRAPHIC, size_of};
use super::outline::end_of;
use super::review_evidence::{Gathered, Wanted};
use super::timeline_range::{TimelineRange, asked};
use super::{Call, ToolAnswer, stills};
use crate::critic::{
    Asked, Claim, Intent, Judging, Measured, Outlook, ROUNDS, Said, TURN_ROUNDS, judge, message,
    next_steps, outlook, read, run, score_of,
};
use crate::hosts::{Broken, Edit, FramesAsked};
use crate::js::{cut, head};
use crate::message::brand::Brand;
use crate::message::nudge::is_a_fix;
use crate::plan::{Rubric, save_review};
use crate::team::{Reviewed, Rounds};

const MOST_CLAIMS: usize = 10;
const MOST_STILLS: usize = 6;
const STILL: f64 = 480.0;

pub async fn submit(call: Call) -> ToolAnswer {
    submitted(&call).await.unwrap_or_else(ToolAnswer::refused)
}

/// What a round is about.
struct Task {
    key: String,
    range: Option<TimelineRange>,
    rounds: Rounds,
    /// The rounds that may still follow this one.
    left: usize,
    plan: AgentPlan,
    brand: Brand,
    request: String,
    /// What the user wrote in the chat, the newest last.
    messages: Vec<String>,
    rubric: Rubric,
    previous: Option<Review>,
    claims: Vec<Claim>,
}

async fn submitted(call: &Call) -> Result<ToolAnswer, String> {
    let task = prepared(call).await?;
    let number = task.rounds.of_part.len() + 1;
    let row = Row {
        call,
        number,
        started_at: iso_now(),
    };
    row.show(CriticStatus::Running, "Draws the film as it is now", None)
        .await;
    let review = match judged(call, &task, &row).await {
        Ok(review) => review,
        Err(why) => {
            let why = head(&why, 300);
            let line = format!("The critic couldn't judge the film: {why}");
            row.show(CriticStatus::Error, &line, None).await;
            return Err(format!(
                "Uncut's critic couldn't review it: {why}. This round doesn't count and nothing passed; try review_submit once more, else tell the user the review couldn't run."
            ));
        }
    };
    let next = outlook(&review, task.previous.as_ref(), &task.rubric, task.left);
    let saved = saved(call, &review).await?;
    let reviewed = Reviewed {
        review: review.clone(),
        revision: call.view.revision,
        graphic_writes: task.rounds.graphic_writes,
    };
    call.caller.count_round(task.key.clone(), reviewed).await;
    let status = match next {
        Outlook::Passed => CriticStatus::Passed,
        Outlook::Unresolved => CriticStatus::Unresolved,
        _ => CriticStatus::Failed,
    };
    row.show(status, next.line(&review), Some(&review)).await;
    let fps = call.view.project.canvas.fps;
    let steps = next_steps(&review, &next, &task.rubric, fps);
    Ok(ToolAnswer::value(&told(&review, &saved, &steps)))
}

async fn prepared(call: &Call) -> Result<Task, String> {
    let project = &call.view.project;
    let end = end_of(project);
    if end <= 0.0 {
        return Err("The timeline is empty: build the video first.".to_string());
    }
    let range = asked(project, &call.arguments)?;
    let key = TimelineRange::key_of(range.as_ref());
    let rounds = call.caller.rounds(key.clone()).await;
    let folder = call.view.folder.clone();
    let plan = tokio::task::spawn_blocking(move || crate::plan::load(&folder)).await;
    let plan = plan.map_err(|error| error.to_string())?;
    let turns = call.caller.renew_plan(plan.clone()).await;
    let request = call.caller.request_in(&turns);
    let messages = turns.iter().map(|turn| turn.prompt.clone()).collect();
    let brand = call.caller.brand().await;
    let skills = &brand.active.skills;
    let rubric = Rubric::of(
        plan.brief.as_ref(),
        skills,
        brand.active.kit.is_some(),
        &request,
    );
    let most = match is_a_fix(&call.caller.prompt().await) {
        true => 1,
        false => ROUNDS,
    };
    check_rounds(call, &rounds, most, &rubric)?;
    let last = rounds.of_part.last().map(|round| round.review.clone());
    let previous = last.or_else(|| {
        let mut newest_first = plan.reviews.iter().rev();
        newest_first
            .find(|it| is_about(it, range.as_ref()))
            .cloned()
    });
    let left = most - rounds.of_part.len() - 1;
    Ok(Task {
        claims: claims(call, previous.as_ref())?,
        left: left.min(TURN_ROUNDS - rounds.in_all - 1),
        key,
        range,
        rounds,
        plan,
        brand,
        request,
        messages,
        rubric,
        previous,
    })
}

fn check_rounds(call: &Call, rounds: &Rounds, most: usize, rubric: &Rubric) -> Result<(), String> {
    let Some(last) = rounds.of_part.last() else {
        return match rounds.in_all >= TURN_ROUNDS {
            true => Err(over(None)),
            false => Ok(()),
        };
    };
    let is_same =
        last.revision == call.view.revision && last.graphic_writes == rounds.graphic_writes;
    let done = rounds.of_part.len();
    if done >= most || rounds.in_all >= TURN_ROUNDS {
        return Err(over(Some(&last.review)));
    }
    let before = rounds.of_part.iter().rev().nth(1).map(|it| &it.review);
    let next = outlook(&last.review, before, rubric, most - done);
    if !last.review.passed && !next.may_go_on() {
        return Err(over(Some(&last.review)));
    }
    match is_same {
        true => Err(format!(
            "Nothing changed since round {done}: fix what the critic found (timeline_edit, graphic_write), look at the fixed moments, then review_submit again."
        )),
        false => Ok(()),
    }
}

fn over(last: Option<&Review>) -> String {
    let blockers = last
        .and_then(|last| last.blockers.as_deref())
        .unwrap_or_default();
    let open: Vec<_> = blockers.iter().map(|it| it.what.as_str()).collect();
    match last {
        Some(last) if last.passed => "No more review rounds in this turn: the critic passed it, so tell the user that in your final reply.".to_string(),
        _ => format!("No more review rounds in this turn: stop fixing and tell the user in your final reply what the critic still found. {}", open.join(" ")),
    }
}

fn is_about(review: &Review, range: Option<&TimelineRange>) -> bool {
    match (&review.range, range) {
        (None, None) => true,
        (Some(was), Some(is)) => match (&was.marker, &is.marker) {
            (Some(was), Some(is)) => was.to_lowercase() == is.to_lowercase(),
            (None, None) => (was.from, was.to) == (is.from, is.to),
            _ => false,
        },
        _ => false,
    }
}

/// What the agent says it fixed, with the findings behind the ids.
fn claims(call: &Call, previous: Option<&Review>) -> Result<Vec<Claim>, String> {
    let given = call.arguments.get("fixes").and_then(Value::as_array);
    let given = given.into_iter().flatten().take(MOST_CLAIMS);
    let mut claims: Vec<Claim> = Vec::new();
    for fix in given.filter_map(Value::as_object) {
        let (Some(defect), Some(what)) = (words(fix, "defect"), words(fix, "what")) else {
            return Err(
                "Each fix is {\"defect\":\"d1\",\"what\":\"what you changed\"}.".to_string(),
            );
        };
        let Some((at, was, fix)) = previous.and_then(|it| found(it, defect)) else {
            return Err(format!(
                "The last round has no finding {defect}: claim fixes by its ids (plan_read shows them)."
            ));
        };
        if claims.iter().all(|claim| claim.defect != defect) {
            claims.push(Claim {
                defect: defect.to_string(),
                what: head(what, 300),
                at,
                was,
                fix,
            });
        }
    }
    Ok(claims)
}

type Found = (Option<f64>, String, Option<String>);

fn found(review: &Review, id: &str) -> Option<Found> {
    let is_it = |known: &Option<String>| known.as_deref() == Some(id);
    let blocker = review.blockers.iter().flatten().find(|it| is_it(&it.id));
    if let Some(it) = blocker {
        return Some((it.at, it.what.clone(), it.fix.clone()));
    }
    let defect = review.defects.iter().find(|it| is_it(&it.id))?;
    Some((Some(defect.at), defect.what.clone(), defect.fix.clone()))
}

async fn judged(call: &Call, task: &Task, row: &Row<'_>) -> Result<Review, String> {
    let project = &call.view.project;
    let range = task.range.as_ref();
    let part = match range {
        Some(range) => range.from as i64..range.to as i64,
        None => 0..end_of(project) as i64,
    };
    let program = call.caller.critic().await?;
    let skills = &task.brand.active.skills;
    let wanted = Wanted {
        call,
        part: part.clone(),
        plan: &task.plan,
        rubric: &task.rubric,
        claims: &task.claims,
        intent: Intent::of(
            task.plan.brief.as_ref(),
            skills,
            &task.request,
            task.rubric.weight("hook") == Weight::Required,
        ),
        request: &task.request,
        messages: &task.messages,
    };
    if let Some(broken) = wanted.broken().await? {
        return Ok(broken_film(call, task, row.number, &broken));
    }
    let mut gathered = Gathered::default();
    wanted.pictures(&mut gathered).await?;
    row.show(
        CriticStatus::Running,
        "Looks for flashes, holds and empty frames",
        None,
    )
    .await;
    wanted.measured(&mut gathered).await?;
    let pictures = gathered.shown.len();
    let line = format!("Looks at {pictures} pictures of the film");
    row.show(CriticStatus::Running, &line, None).await;
    let asked = message(&Asked {
        round: row.number,
        canvas: &project.canvas,
        frames: (part.start, part.end),
        plan: &task.plan,
        request: &task.request,
        kit: task.brand.kit_text(),
        skills: task.brand.checklists(),
        rubric: &task.rubric,
        previous: task.previous.as_ref(),
        claims: &task.claims,
        measured: &gathered.measured,
        sound: gathered.sound,
        motion: gathered.motion,
        sizes: gathered.sizes,
        typed: gathered.typed,
        making: of_making(task, row.number),
        shown: &gathered.shown,
    });
    let (answer, usage) = run(program, &asked).await?;
    tracing::info!("critic round {}: {usage:?}", row.number);
    let said = read(&answer, &task.rubric)?;
    let judging = Judging {
        claims: &task.claims,
        measured: &gathered.measured,
        ..judging(call, task, row.number)
    };
    let mut review = judge(&said, &judging);
    review.usage = Some(usage);
    add_stills(call, &mut review, task.rounds.in_all + 1).await;
    Ok(review)
}

fn judging<'a>(call: &'a Call, task: &'a Task, round: usize) -> Judging<'a> {
    let range = task.range.as_ref();
    Judging {
        rubric: &task.rubric,
        claims: &[],
        measured: &[],
        intended: task.plan.intended.as_deref().unwrap_or_default(),
        previous: task.previous.as_ref(),
        round,
        revision: call.view.revision,
        turn: call.caller.turn(),
        range: range.map(|range| ReviewRange {
            from: range.from,
            to: range.to,
            marker: range.marker.clone(),
        }),
    }
}

/// The round over a film that can't be exported. Nobody has to look at it for that.
fn broken_film(call: &Call, task: &Task, round_of_part: usize, broken: &Broken) -> Review {
    let Broken { frame, why } = broken;
    let at = *frame as f64 / call.view.project.canvas.fps;
    let measured = [Measured {
        kind: "blank".to_string(),
        rule: "motion:export".to_string(),
        what: format!("{why} (frame {frame}). {FIX_GRAPHIC}"),
        at: Some(round(at * 100.0) / 100.0),
        is_hard: true,
        is_finding: true,
        ..Measured::default()
    }];
    let said = Said {
        summary: "The critic looks at the film once it can be exported.".to_string(),
        ..Said::default()
    };
    let judging = Judging {
        measured: &measured,
        intended: &[],
        ..judging(call, task, round_of_part)
    };
    let mut review = judge(&said, &judging);
    let blockers = review.blockers.iter_mut().flatten();
    blockers.for_each(|blocker| blocker.frame = Some(*frame as Frame));
    review
}

/// What is true about the making of the film, for one that shows it.
fn of_making(task: &Task, round_of_part: usize) -> String {
    let beats = task.plan.storyboard.as_ref().map(|it| it.beats.len());
    let board = match beats {
        Some(1) => "the storyboard has 1 shot".to_string(),
        Some(count) => format!("the storyboard has {count} shots"),
        None => "there is no storyboard".to_string(),
    };
    let before = task.rounds.of_part.iter().map(|round| {
        let review = &round.review;
        let result = if review.passed {
            "passed"
        } else {
            "not passed"
        };
        let count = review.blockers.as_ref().map_or(0, Vec::len);
        let scores = task.rubric.scored();
        let scores = scores.filter_map(|name| {
            let score = score_of(&review.scores, name)?;
            Some(format!("{name} {}", to_text(score)))
        });
        let scores: Vec<_> = scores.collect();
        format!(
            "round {}: {result}, blockers: {count}, scores: {}",
            to_text(review.round),
            scores.join(", ")
        )
    });
    let before: Vec<_> = before.collect();
    let before = match before.is_empty() {
        true => ", the first".to_string(),
        false => format!(" (before it, {})", before.join("; ")),
    };
    format!(
        "What is true about the making of this film, in case it shows it: {board}; this is review round {round_of_part}{before}, and nobody knows its result yet. A count, score, result or round on screen that says something else is invented. So are the scores of a round that didn't pass when its result isn't shown with them. When the brief asks for such a number, say what the brief asks for and what is true."
    )
}

/// A picture of the moment for the worst findings. A finding is as good without one.
async fn add_stills(call: &Call, review: &mut Review, round_of_turn: usize) {
    let Some(host) = call.caller.hosts().frames.clone() else {
        return;
    };
    let canvas = &call.view.project.canvas;
    let last = end_of(&call.view.project) - 1.0;
    let frame_of = |at: f64| round(at * canvas.fps).clamp(0.0, last);
    let blockers = review.blockers.iter_mut().flatten();
    let blockers = blockers.filter_map(|it| Some((it.at?, &mut it.frame, &mut it.still)));
    let defects = review.defects.iter_mut();
    let defects = defects.map(|it| (it.at, &mut it.frame, &mut it.still));
    for (at, frame, still) in blockers.chain(defects).take(MOST_STILLS) {
        let shown: Frame = frame_of(at);
        *frame = Some(shown);
        let drawn = host.draw(FramesAsked {
            edit: Edit::of(&call.view),
            frames: vec![shown],
            size: size_of(canvas, canvas.width.min(STILL)),
            sheet: None,
            is_look: false,
            is_run: false,
            is_blurred: false,
        });
        let picture = drawn.await.ok().and_then(|mut drawn| drawn.pictures.pop());
        let name = format!("{}-c{round_of_turn}-{shown}.jpg", call.caller.turn());
        if let Some(picture) = picture {
            match stills::keep(call, &name, picture).await {
                Ok(()) => *still = Some(name),
                Err(why) => tracing::warn!("{why}"),
            }
        }
    }
}

async fn saved(call: &Call, review: &Review) -> Result<String, String> {
    let (folder, review) = (call.view.folder.clone(), review.clone());
    let saved = tokio::task::spawn_blocking(move || {
        let name = save_review(&folder, &review)?;
        Ok::<_, std::io::Error>((name, crate::plan::load(&folder)))
    });
    let saved = saved.await.map_err(|error| error.to_string())?;
    let (name, plan) = saved.map_err(|error| format!("Couldn't save the review: {error}"))?;
    call.caller.renew_plan(plan).await;
    Ok(name)
}

/// The round as the agent reads it.
fn told(review: &Review, file: &str, next: &str) -> Value {
    let mut told = json!({
        "round": review.round,
        "passed": review.passed,
        "scores": review.scores,
        "blockers": review.blockers,
        "defects": review.defects,
        "saved": file,
    });
    for list in ["blockers", "defects"] {
        for finding in told[list].as_array_mut().into_iter().flatten() {
            if let Some(finding) = finding.as_object_mut() {
                finding.remove("still");
                let what = finding["what"].as_str().unwrap_or_default();
                let what = cut(what, 240);
                finding.insert("what".to_string(), what.into());
            }
        }
    }
    if let Some(fixes) = &review.fixes {
        told["fixes"] = serde_json::to_value(fixes).unwrap_or_default();
    }
    if let Some(notes) = &review.notes {
        told["summary"] = notes.as_str().into();
    }
    if let Some(intended) = review.intended {
        told["leftOutAsIntended"] = intended.into();
    }
    told["next"] = next.into();
    told
}

/// The critic in the chat, from its start to what it found.
struct Row<'a> {
    call: &'a Call,
    number: usize,
    started_at: String,
}

impl Row<'_> {
    async fn show(&self, status: CriticStatus, line: &str, review: Option<&Review>) {
        let mut card = ItemCard::new(CardKind::Review);
        card.critic = Some(CriticRun {
            round: self.number as f64,
            status,
            line: line.to_string(),
            started_at: self.started_at.clone(),
            ended_at: (status != CriticStatus::Running).then(iso_now),
        });
        card.review = review.cloned();
        self.call.caller.show_round(card).await;
    }
}
