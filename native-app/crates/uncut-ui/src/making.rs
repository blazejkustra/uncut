//! What makes sounds and pictures for the project: the generators, their choices and the jobs.

use std::collections::HashMap;

use gpui::{Context, Entity, Window};
use tokio::sync::mpsc;
use uncut_protocol::{
    GenerateAt, GenerateCancel, GenerateChoices, GenerateJob, GenerateJobs, GenerateKind,
    GenerateList, GenerateOptions, GeneratePhase, GenerateRequest, GenerateStart, GeneratorChoice,
    GeneratorInfo, GeneratorOptionKind, KeyProvider, Nothing, OptionValue, PriceUnit, Subscription,
    WhichChoices, call, subscribe,
};

use crate::session::Session;
use crate::setup::machine;

/// The generator of drawings, which works with the user's Claude Code.
pub const DRAWING: &str = "generate.svg";

pub struct Making {
    session: Entity<Session>,
    is_asked: bool,
    generators: Option<Vec<GeneratorInfo>>,
    jobs: Vec<GenerateJob>,
    choices: HashMap<(String, String), Choices>,
    /// Why the last request didn't start, or why there are no generators.
    refused: Option<String>,
    _updates: Subscription,
}

pub enum Choices {
    Asked,
    Here(Vec<GeneratorChoice>),
    Refused(String),
}

pub fn runs(job: &GenerateJob) -> bool {
    matches!(job.phase, GeneratePhase::Running | GeneratePhase::Importing)
}

impl Making {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<GenerateJobs>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = receive.recv().await {
                let Ok(jobs) = update else { break };
                let taken = this.update(cx, |this, cx| {
                    if this.jobs != jobs {
                        this.jobs = jobs;
                        cx.notify();
                    }
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&machine(cx), |this, _, cx| {
            if this.generators.is_some() {
                this.read(cx);
            }
        })
        .detach();
        Self {
            session: session.clone(),
            is_asked: false,
            generators: None,
            jobs: Vec::new(),
            choices: HashMap::new(),
            refused: None,
            _updates: updates,
        }
    }

    pub fn read_once(&mut self, cx: &mut Context<Self>) {
        if !self.is_asked {
            self.read(cx);
        }
    }

    /// Reads which generators there are and which of them can work.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.is_asked = true;
        let asked = call::<GenerateList>(&self.session.read(cx).client, Nothing {});
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                match answer {
                    Ok(generators) if this.generators.as_ref() == Some(&generators) => return,
                    Ok(generators) => {
                        this.choices
                            .retain(|_, choices| matches!(choices, Choices::Here(_)));
                        this.generators = Some(generators);
                    }
                    Err(refusal) => {
                        this.generators.get_or_insert_default();
                        this.refused = Some(refusal.message);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn is_read(&self) -> bool {
        self.generators.is_some()
    }

    /// Those that make one kind. The ones without a key come first.
    pub fn of_kind(&self, kind: GenerateKind) -> Vec<&GeneratorInfo> {
        let all = self.generators.iter().flatten();
        let mut all: Vec<_> = all.filter(|it| it.kinds.contains(&kind)).collect();
        all.sort_by_key(|it| it.provider.is_some());
        all
    }

    pub fn refused(&self) -> Option<&String> {
        self.refused.as_ref()
    }

    /// The jobs of the open project, oldest first.
    pub fn jobs(&self, cx: &gpui::App) -> Vec<&GenerateJob> {
        let session = self.session.read(cx);
        let Some(open) = session.open() else {
            return Vec::new();
        };
        let jobs = self.jobs.iter();
        jobs.filter(|job| job.project_dir == open.snapshot.dir)
            .collect()
    }

    /// The choices of an option that only its service knows. Asked for when they are first needed.
    pub fn choices(&mut self, generator: &str, option: &str, cx: &mut Context<Self>) -> &Choices {
        let key = (generator.to_string(), option.to_string());
        if !self.choices.contains_key(&key) {
            self.ask_choices(key.clone(), cx);
        }
        self.choices.entry(key).or_insert(Choices::Asked)
    }

    /// They are asked for again when they are needed.
    pub fn forget_choices(&mut self, option: &str, cx: &mut Context<Self>) {
        let generators = self.choices.keys().filter(|(_, it)| it == option);
        let generators: Vec<_> = generators.cloned().collect();
        for key in generators {
            self.ask_choices(key, cx);
        }
    }

    fn ask_choices(&self, key: (String, String), cx: &Context<Self>) {
        let which = WhichChoices {
            generator: key.0.clone(),
            option: key.1.clone(),
        };
        let asked = call::<GenerateChoices>(&self.session.read(cx).client, which);
        cx.spawn(async move |this, cx| {
            let choices = match asked.await {
                Ok(choices) => Choices::Here(choices),
                Err(refusal) => Choices::Refused(refusal.message),
            };
            this.update(cx, |this, cx| {
                this.choices.insert(key, choices);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn start(&mut self, request: GenerateRequest, cx: &mut Context<Self>) {
        self.refused = None;
        let asked = call::<GenerateStart>(&self.session.read(cx).client, request);
        cx.spawn(async move |this, cx| {
            if let Err(refusal) = asked.await {
                this.update(cx, |this, cx| {
                    this.refused = Some(refusal.message);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub fn cancel(&self, job: &GenerateJob, cx: &Context<Self>) {
        let job_id = job.id.clone();
        let asked = call::<GenerateCancel>(&self.session.read(cx).client, GenerateAt { job_id });
        cx.background_executor().spawn(asked).detach();
    }
}

/// The same work once more.
pub fn again(job: &GenerateJob) -> GenerateRequest {
    GenerateRequest {
        generator: job.generator.clone(),
        prompt: job.prompt.clone(),
        kind: Some(job.kind),
        size: job.size.clone(),
        seconds: job.seconds,
        name: None,
        options: job.options.clone(),
        place_at: job.place_at,
    }
}

/// Whether a job does what is asked for, apart from where it goes.
pub fn is_same(job: &GenerateJob, request: &GenerateRequest) -> bool {
    let options = |options: &Option<GenerateOptions>| options.clone().unwrap_or_default();
    job.generator == request.generator
        && job.prompt == request.prompt
        && Some(job.kind) == request.kind
        && job.size == request.size
        && job.seconds == request.seconds
        && options(&job.options) == options(&request.options)
}

pub fn service_name(provider: KeyProvider) -> &'static str {
    match provider {
        KeyProvider::OpenAi => "OpenAI",
        KeyProvider::Google => "Google",
        KeyProvider::ElevenLabs => "ElevenLabs",
        KeyProvider::Freesound => "Freesound",
    }
}

/// What a generator is called for one kind of thing.
pub fn name_of(generator: &GeneratorInfo, kind: GenerateKind) -> String {
    match (generator.id.as_str(), kind) {
        (DRAWING, GenerateKind::Image) => "SVG drawing".to_string(),
        (DRAWING, GenerateKind::Video) => "Vector animation".to_string(),
        _ => generator.name.clone(),
    }
}

/// What it costs and whose key it needs, in one line.
pub fn about(generator: &GeneratorInfo) -> String {
    if generator.local == Some(true) {
        return "Runs on this Mac, no key".to_string();
    }
    let Some(provider) = generator.provider else {
        return "Uses your Claude Code".to_string();
    };
    let price = price_of(generator);
    match generator.ready {
        true => format!("{price}, your {} key", service_name(provider)),
        false => format!("{price}, needs your {} key", service_name(provider)),
    }
}

fn price_of(generator: &GeneratorInfo) -> String {
    match (&generator.price, generator.id.as_str()) {
        (Some(price), _) => match price.unit {
            PriceUnit::Character => format!("${:.2} per 1,000 characters", price.usd * 1000.0),
            PriceUnit::Second => format!("${:.2} a minute", price.usd * 60.0),
        },
        (None, "generate.veo") => "$0.40 a second".to_string(),
        (None, "generate.sound") => "$0.01 a second".to_string(),
        (None, "generate.gpt-image") => "$0.05 each".to_string(),
        (None, _) => generator.billing.clone(),
    }
}

/// About what a request costs, in dollars. Nothing without a key of a service.
pub fn estimate(generator: &GeneratorInfo, request: &GenerateRequest) -> Option<f64> {
    generator.provider?;
    let seconds = request.seconds;
    if let Some(price) = &generator.price {
        let chosen =
            price
                .by
                .as_ref()
                .and_then(|by| match request.options.as_ref()?.get(&by.option)? {
                    OptionValue::Choice(value) => by.usd.get(value).copied(),
                    OptionValue::Toggle(_) => None,
                });
        let units = match price.unit {
            PriceUnit::Character => request.prompt.encode_utf16().count() as f64,
            PriceUnit::Second => {
                let first = generator.seconds.as_ref().and_then(|it| it.first());
                seconds.or(first.copied()).unwrap_or_default()
            }
        };
        return Some(chosen.unwrap_or(price.usd) * units);
    }
    let known = match generator.id.as_str() {
        "generate.veo" => seconds.unwrap_or(4.0) * 0.4,
        "generate.sound" => seconds.unwrap_or(5.0) * 0.01,
        "generate.gpt-image" if request.size.as_deref() == Some("1024x1024") => 0.032,
        "generate.gpt-image" => 0.048,
        _ if request.kind == Some(GenerateKind::Video) => 1.0,
        _ => 0.05,
    };
    Some(known)
}

/// The sentence under the button: what pressing it spends.
pub fn cost(generator: &GeneratorInfo, request: &GenerateRequest) -> String {
    let (Some(dollars), Some(provider)) = (estimate(generator, request), generator.provider) else {
        return match generator.local {
            Some(true) => generator.billing.clone(),
            _ => "Uses your Claude Code".to_string(),
        };
    };
    let amount = match dollars {
        dollars if dollars > 0.0 && dollars < 0.005 => "Under $0.01".to_string(),
        dollars => format!("About ${dollars:.2}"),
    };
    format!("{amount}, billed to your {} key", service_name(provider))
}

/// The picked options, with the default of each that wasn't picked.
pub fn options_of(generator: &GeneratorInfo, picked: &GenerateOptions) -> GenerateOptions {
    let options = generator.options.iter().flatten();
    let options = options.filter_map(|option| {
        let picked = picked.get(&option.id);
        let value = match (option.kind, picked, &option.default) {
            (GeneratorOptionKind::Toggle, Some(OptionValue::Toggle(on)), _)
            | (GeneratorOptionKind::Toggle, _, Some(OptionValue::Toggle(on))) => {
                OptionValue::Toggle(*on)
            }
            (GeneratorOptionKind::Toggle, ..) => OptionValue::Toggle(false),
            (GeneratorOptionKind::Choice, Some(OptionValue::Choice(value)), _)
            | (GeneratorOptionKind::Choice, _, Some(OptionValue::Choice(value))) => {
                OptionValue::Choice(value.clone())
            }
            (GeneratorOptionKind::Choice, ..) => {
                let first = option.choices.as_ref()?.first()?;
                OptionValue::Choice(first.value.clone())
            }
        };
        Some((option.id.clone(), value))
    });
    options.collect()
}

pub fn size_name(size: &str) -> String {
    match size {
        "canvas" => "Project canvas".to_string(),
        "1536x1024" => "Landscape, 1536 × 1024".to_string(),
        "1024x1024" => "Square, 1024 × 1024".to_string(),
        "1024x1536" => "Portrait, 1024 × 1536".to_string(),
        "16:9" => "Landscape, 16:9".to_string(),
        "9:16" => "Portrait, 9:16".to_string(),
        other => other.replace('x', " × "),
    }
}

/// "30 s", "1 min", "1.5 min".
pub fn length_name(seconds: f64) -> String {
    match seconds {
        seconds if seconds >= 60.0 => {
            let minutes = (seconds / 6.0).round() / 10.0;
            format!("{minutes} min")
        }
        seconds => format!("{seconds} s"),
    }
}

/// The length that is chosen before the user chooses one.
pub fn first_length(generator: &GeneratorInfo) -> Option<f64> {
    let lengths = generator.seconds.as_ref()?;
    let usual = (generator.id == "generate.sound").then_some(5.0);
    let usual = usual.filter(|it| lengths.contains(it));
    usual.or(lengths.first().copied())
}

pub fn is_voiceover(generator: &str) -> bool {
    generator.ends_with(".voiceover")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn generator(more: serde_json::Value) -> GeneratorInfo {
        let mut all = json!({
            "id": "generate.x", "name": "X", "kinds": ["audio"], "ready": true, "sizes": [],
            "billing": "Your key", "provider": "elevenlabs",
        });
        let all_fields = all.as_object_mut().unwrap();
        all_fields.extend(more.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    }

    fn request(prompt: &str) -> GenerateRequest {
        GenerateRequest {
            prompt: prompt.to_string(),
            kind: Some(GenerateKind::Audio),
            ..GenerateRequest::default()
        }
    }

    #[test]
    fn a_price_by_an_option_counts_for_its_value() {
        let voice = generator(json!({
            "price": { "unit": "character", "usd": 0.0001,
                "by": { "option": "model", "usd": { "fast": 0.00005 } } },
            "options": [{ "id": "model", "label": "Model", "type": "choice",
                "choices": [{ "value": "best", "label": "Best" }, { "value": "fast", "label": "Fast" }] }],
        }));
        let mut asked = request(&"a".repeat(1000));
        asked.options = Some(options_of(&voice, &GenerateOptions::new()));
        assert_eq!(
            cost(&voice, &asked),
            "About $0.10, billed to your ElevenLabs key"
        );
        let fast = OptionValue::Choice("fast".to_string());
        let picked = [("model".to_string(), fast)].into_iter().collect();
        asked.options = Some(options_of(&voice, &picked));
        assert_eq!(
            cost(&voice, &asked),
            "About $0.05, billed to your ElevenLabs key"
        );
        asked.prompt = "Hello".to_string();
        assert_eq!(
            cost(&voice, &asked),
            "Under $0.01, billed to your ElevenLabs key"
        );
        assert_eq!(
            about(&voice),
            "$0.10 per 1,000 characters, your ElevenLabs key"
        );
    }

    #[test]
    fn a_generator_without_a_service_costs_nothing() {
        let drawing = generator(json!({ "id": "generate.svg", "provider": null }));
        assert_eq!(estimate(&drawing, &request("A phone")), None);
        assert_eq!(cost(&drawing, &request("A phone")), "Uses your Claude Code");
        assert_eq!(name_of(&drawing, GenerateKind::Video), "Vector animation");
    }

    #[test]
    fn a_toggle_without_a_default_is_off() {
        let music = generator(json!({
            "options": [{ "id": "instrumental", "label": "Instrumental only", "type": "toggle" }],
        }));
        let options = options_of(&music, &GenerateOptions::new());
        assert_eq!(
            options.get("instrumental"),
            Some(&OptionValue::Toggle(false))
        );
    }

    #[test]
    fn lengths_read_as_seconds_and_minutes() {
        assert_eq!(length_name(8.0), "8 s");
        assert_eq!(length_name(60.0), "1 min");
        assert_eq!(length_name(90.0), "1.5 min");
        let sound = generator(json!({ "id": "generate.sound", "seconds": [2, 5, 10] }));
        assert_eq!(first_length(&sound), Some(5.0));
    }

    #[test]
    fn the_same_request_is_known_whatever_its_place() {
        let asked = request("Rain");
        let job: GenerateJob = serde_json::from_value(json!({
            "id": "j", "projectDir": "/p", "generator": "", "kind": "audio", "prompt": "Rain",
            "phase": "failed", "startedAt": "", "placeAt": 12.0,
        }))
        .unwrap();
        assert!(is_same(&job, &asked));
        assert!(!is_same(&job, &request("Wind")));
        assert_eq!(again(&job).place_at, Some(12.0));
    }
}
