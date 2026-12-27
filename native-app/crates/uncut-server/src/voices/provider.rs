//! Does the work of the bundled plugin `reverb.tts`.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_media::Cancel;
use uncut_plugins::{Call, Content, PluginResult, Provider, Step};
use uncut_protocol::GeneratorChoice;

use super::catalogue::{LANGUAGES, USUAL_VOICE};
use super::order::{Order, follow_order};
use super::{NoVoice, Voices, on_a_thread};

const MODEL_NAME: &str = "reverb-int4";
const NAMES_SHOWN: usize = 12;

pub(super) struct ReverbTools(pub Arc<Voices>);

impl Provider for ReverbTools {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = PluginResult> + Send>> {
        let voices = Arc::clone(&self.0);
        Box::pin(async move {
            let (arguments, progress) = (call.arguments, call.progress);
            let mut status = move |message: String| {
                if let Some(progress) = &progress {
                    progress(Step {
                        done: 0.0,
                        total: None,
                        message: Some(message),
                    });
                }
            };
            let read = on_a_thread(call.cancel, Cancel::default(), move |cancel| {
                voices.read_aloud(&arguments, cancel, &mut status)
            });
            match read.await {
                Ok(seconds) => PluginResult {
                    content: vec![Content::Text(format!("Read the script ({seconds:.2} s)."))],
                    structured: Some(json!({ "model": MODEL_NAME, "seconds": seconds })),
                    ..PluginResult::default()
                },
                Err(NoVoice::Cancelled) => PluginResult::error("Cancelled."),
                Err(NoVoice::Failed(why) | NoVoice::Refused(why)) => PluginResult::error(why),
            }
        })
    }

    fn choices(&self, option: &str) -> Option<Vec<GeneratorChoice>> {
        let voices = (option == "voice").then(|| self.0.store.list())?;
        let choices = voices.into_iter().map(|voice| GeneratorChoice {
            label: if voice.preset {
                voice.name
            } else {
                format!("{} (yours)", voice.name)
            },
            value: voice.id,
        });
        Some(choices.collect())
    }
}

impl Voices {
    fn read_aloud(
        &self,
        arguments: &Value,
        cancel: &Cancel,
        status: &mut dyn FnMut(String),
    ) -> Result<f64, NoVoice> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let (Some(script), Some(out)) = (text(&arguments["prompt"]), text(&arguments["out"]))
        else {
            return Err(NoVoice::Refused("There is no script to read.".into()));
        };
        let options = &arguments["options"];
        let wanted = text(&options["voice"]).filter(|voice| !voice.trim().is_empty());
        let wanted = wanted.unwrap_or_else(|| USUAL_VOICE.to_owned());
        let voice = self
            .store
            .find(&wanted)
            .ok_or_else(|| self.no_voice(&wanted))?;
        let language = text(&options["language"]).filter(|language| language != "auto");
        let language = language.unwrap_or(voice.language);
        if !LANGUAGES.contains(&language.as_str()) {
            let languages = LANGUAGES.join(", ");
            return Err(NoVoice::Refused(format!("language is one of {languages}.")));
        }
        let files = self.files.ensure(cancel, status)?;
        let path = if voice.preset {
            self.files.preset(&voice.id)
        } else {
            self.store.path(&voice.id)
        };
        let order = Order::Speak {
            files,
            voice: path,
            text: script,
            language,
            out: PathBuf::from(out),
        };
        follow_order((&self.tools, &self.worker), &order, cancel, status)
    }

    fn no_voice(&self, wanted: &str) -> NoVoice {
        let wanted: String = wanted.chars().take(60).collect();
        let voices = self.store.list().into_iter().map(|voice| voice.name);
        let some = voices.take(NAMES_SHOWN).collect::<Vec<_>>().join(", ");
        NoVoice::Refused(format!(
            "There's no voice \"{wanted}\". Some of them: {some}."
        ))
    }
}
