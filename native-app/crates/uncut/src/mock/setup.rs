//! A Mac with Claude Code, some keys and a few plugins.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use uncut_ui::setup::{
    Commands, OutsideAgents, Plugin, PluginState, Problem, Program, ProgramKind, ProgramState,
    ServiceKey, Setup, SetupOrder, SetupState, Terms, Usage,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Condition {
    #[default]
    Ready,
    SignedOut,
    /// No agent's program and no FFmpeg.
    Bare,
}

impl Condition {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "ready" => Some(Self::Ready),
            "signed-out" => Some(Self::SignedOut),
            "bare" => Some(Self::Bare),
            _ => None,
        }
    }
}

type Tell = Box<dyn Fn(Arc<SetupState>) + Send + Sync>;

#[derive(Default)]
struct Shared {
    state: Mutex<SetupState>,
    tell: Mutex<Option<Tell>>,
}

#[derive(Clone, Default)]
pub struct Mac(Arc<Shared>);

const TAKES: Duration = Duration::from_millis(400);

fn programs(condition: Condition) -> Vec<Program> {
    let program = |id, name, kind, state, page| Program {
        id,
        name,
        kind,
        state,
        page,
        commands: match id {
            "claude" => Some(Commands {
                install: "curl -fsSL https://claude.ai/install.sh | bash",
                sign_in: "claude auth login",
            }),
            "codex" => Some(Commands {
                install: "npm install -g @openai/codex",
                sign_in: "codex login",
            }),
            _ => None,
        },
    };
    let is_bare = condition == Condition::Bare;
    let has = |words: &str| match is_bare {
        true => ProgramState::Missing,
        false => ProgramState::Ready(words.to_string()),
    };
    let claude = match condition {
        Condition::SignedOut => ProgramState::SignedOut,
        _ => has("2.4.1, signed in"),
    };
    vec![
        program(
            "claude",
            "Claude Code",
            ProgramKind::Agent,
            claude,
            "https://claude.com/claude-code",
        ),
        program(
            "codex",
            "Codex",
            ProgramKind::Agent,
            ProgramState::Missing,
            "https://developers.openai.com/codex",
        ),
        program(
            "ffmpeg",
            "FFmpeg",
            ProgramKind::Tool,
            has("8.0"),
            "https://ffmpeg.org/download.html",
        ),
        program(
            "speech",
            "Speech model",
            ProgramKind::Tool,
            has("Whisper large v3 turbo"),
            "https://github.com/ggml-org/whisper.cpp",
        ),
    ]
}

fn keys() -> Vec<ServiceKey> {
    let key = |id, name, gives, is_stored| ServiceKey {
        id,
        name,
        gives,
        is_stored,
        is_only_kept_open: false,
        note: None,
    };
    vec![
        key("openai", "OpenAI", "Pictures", true),
        key("google", "Google", "Pictures", false),
        key(
            "elevenlabs",
            "ElevenLabs",
            "Voices, music and sound effects",
            false,
        ),
        key("freesound", "Freesound", "Recorded sounds", false),
    ]
}

fn plugin(id: &str, name: &str, about: &str, asks: &[&str], state: PluginState) -> Plugin {
    Plugin {
        id: id.to_string(),
        name: name.to_string(),
        author: "Uncut".to_string(),
        version: "1.0.0".to_string(),
        about: about.to_string(),
        state,
        terms: Terms {
            asks: asks.iter().map(|it| it.to_string()).collect(),
            command: vec!["node".to_string(), "server.mjs".to_string()],
            capabilities: vec!["tools".to_string()],
            folder: format!("~/Library/Application Support/Uncut/plugins/{id}"),
            fingerprint: Some(format!("{id}-1")),
            ..Terms::default()
        },
    }
}

fn plugins() -> Vec<Plugin> {
    use PluginState::{Broken, BuiltIn, Off, Offered, On};
    let runs = "Runs a program on this Mac.";
    vec![
        plugin(
            "apple-vision",
            "Apple Vision",
            "Follows faces and cuts people out of their background.",
            &[runs],
            BuiltIn,
        ),
        plugin(
            "whisper",
            "Whisper",
            "Writes down what is said, on this Mac.",
            &[runs],
            BuiltIn,
        ),
        plugin(
            "elevenlabs",
            "ElevenLabs",
            "Voices, music and sound effects.",
            &["Sends text to api.elevenlabs.io with your key."],
            Off,
        ),
        plugin("reverb", "Reverb", "A room for any sound.", &[runs], On),
        plugin(
            "old-looks",
            "Old looks",
            "Six looks from tape and film.",
            &[],
            Broken("It was made for another version of Uncut.".to_string()),
        ),
        plugin(
            "typegpu-effects",
            "TypeGPU effects",
            "Eight effects that run on the graphics processor.",
            &["Runs shaders on the graphics processor."],
            Offered,
        ),
        plugin(
            "taste-extra",
            "Taste extra",
            "More checks for pace, repetition and framing.",
            &["Reads the project when an agent finishes."],
            Offered,
        ),
    ]
}

impl Mac {
    pub fn new(condition: Condition) -> Self {
        let mac = Self::default();
        *mac.lock() = SetupState {
            programs: programs(condition),
            keys: keys(),
            usage: Usage {
                is_sent: false,
                locked: Some("This build has nowhere to send it to.".to_string()),
            },
            outside: Some(OutsideAgents {
                are_let_in: false,
                url: "http://127.0.0.1:47310/mcp".to_string(),
                token: "sample-token-one".to_string(),
            }),
            plugins: plugins(),
            problem: None,
        };
        mac
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SetupState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut SetupState)) {
        let state = {
            let mut state = self.lock();
            state.problem = None;
            change(&mut state);
            Arc::new(state.clone())
        };
        let tell = self.0.tell.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = &*tell {
            tell(state);
        }
    }

    /// Finishes something a moment later, as it would with a slow program.
    fn later(&self, change: impl FnOnce(&mut SetupState) + Send + 'static) {
        let mac = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(TAKES);
            mac.change(change);
        });
    }

    fn check(&self) {
        let found = self.lock().programs.clone();
        self.change(|state| {
            for program in &mut state.programs {
                program.state = ProgramState::Checking;
            }
        });
        self.later(|state| state.programs = found);
    }

    fn get(&self, id: String) {
        self.change(|state| set_plugin(state, &id, PluginState::Installing));
        self.later(move |state| set_plugin(state, &id, PluginState::Off));
    }
}

fn set_plugin(state: &mut SetupState, id: &str, to: PluginState) {
    if let Some(plugin) = state.plugins.iter_mut().find(|it| it.id == id) {
        plugin.state = to;
    }
}

fn store_key(state: &mut SetupState, service: &str, is_stored: bool) {
    if let Some(key) = state.keys.iter_mut().find(|it| it.id == service) {
        key.is_stored = is_stored;
    }
}

impl Setup for Mac {
    fn watch(&self, tell: Tell) {
        tell(Arc::new(self.lock().clone()));
        *self.0.tell.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell);
    }

    fn order(&self, order: SetupOrder) {
        match order {
            SetupOrder::CheckPrograms => self.check(),
            SetupOrder::StoreKey { service, .. } => {
                self.change(|state| store_key(state, service, true));
            }
            SetupOrder::ForgetKey(service) => {
                self.change(|state| store_key(state, service, false));
            }
            SetupOrder::SendUsage(on) => self.change(|state| state.usage.is_sent = on),
            SetupOrder::LetIn(on) => self.change(|state| {
                if let Some(outside) = &mut state.outside {
                    outside.are_let_in = on;
                }
            }),
            SetupOrder::NewToken => self.change(|state| {
                if let Some(outside) = &mut state.outside {
                    outside.token = "sample-token-two".to_string();
                }
            }),
            SetupOrder::GetPlugin(id) => self.get(id),
            SetupOrder::InstallPlugin { source, .. } => self.change(|state| {
                state.problem = Some(Problem::new(format!("There is no plugin at {source}.")));
            }),
            SetupOrder::AllowPlugin { id, .. } => {
                self.change(|state| set_plugin(state, &id, PluginState::On));
            }
            SetupOrder::StopPlugin(id) => {
                self.change(|state| set_plugin(state, &id, PluginState::Off));
            }
            SetupOrder::RemovePlugin(id) => {
                self.change(|state| set_plugin(state, &id, PluginState::Offered));
            }
        }
    }
}
