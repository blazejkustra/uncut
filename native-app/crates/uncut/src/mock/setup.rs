//! A Mac with Claude Code, some keys and a few plugins.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use uncut_ui::environments::Environments;
use uncut_ui::setup::{
    Adds, OutsideAgents, Plugin, PluginState, Problem, Program, ProgramState, ServiceKey, Setup,
    SetupOrder, SetupState, Terms, Usage,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Condition {
    #[default]
    Ready,
    SignedOut,
    /// No agent's program and no FFmpeg.
    Bare,
    /// The same, and nobody has been through the first start.
    First,
}

impl Condition {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "ready" => Some(Self::Ready),
            "signed-out" => Some(Self::SignedOut),
            "bare" => Some(Self::Bare),
            "first" => Some(Self::First),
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
    let is_bare = matches!(condition, Condition::Bare | Condition::First);
    let state = |id: &str| match id {
        "claude" if condition == Condition::SignedOut => ProgramState::SignedOut,
        "codex" | "argent" => ProgramState::Missing,
        _ if is_bare => ProgramState::Missing,
        _ => ready(id),
    };
    let mut programs = Program::all();
    for program in &mut programs {
        program.state = state(program.id);
    }
    programs
}

fn ready(id: &str) -> ProgramState {
    let how = match id {
        "claude" => "Signed in with a Claude account, Max plan",
        "codex" => "Signed in with ChatGPT, Plus plan",
        "ffmpeg" => "Version 8.0",
        _ => "Version 1.9.5",
    };
    ProgramState::Ready(how.to_string())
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
        icon: None,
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

fn adds(plugins: &mut [Plugin], id: &str, kind: Adds, names: &[&str]) {
    let names = names.iter().map(|it| it.to_string()).collect();
    if let Some(plugin) = plugins.iter_mut().find(|it| it.id == id) {
        plugin.terms.adds.push((kind, names));
    }
}

fn plugins() -> Vec<Plugin> {
    use PluginState::{Broken, BuiltIn, Off, Offered, On};
    let runs = "Runs a program on this Mac.";
    let mut all = vec![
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
            "Four effects that run on the graphics processor.",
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
    ];
    let effects = ["Ripple", "Split colours", "Printed dots", "Old TV"];
    adds(&mut all, "typegpu-effects", Adds::Effects, &effects);
    let checks = ["A proper ending", "No empty marketing words"];
    adds(&mut all, "taste-extra", Adds::Checks, &checks);
    all
}

impl Mac {
    pub fn new(condition: Condition) -> Self {
        let mac = Self::default();
        *mac.lock() = SetupState {
            programs: programs(condition),
            keys: keys(),
            environments: Environments::default(),
            usage: Usage {
                is_sent: false,
                are_crashes_sent: false,
                locked: Some("This build has nowhere to send it to.".to_string()),
            },
            outside: Some(OutsideAgents {
                are_let_in: false,
                url: "http://127.0.0.1:47310/mcp".to_string(),
                token: "sample-token-one".to_string(),
            }),
            plugins: plugins(),
            made_plugin: None,
            problem: None,
            is_first_start: condition == Condition::First,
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

    fn run_in_terminal(&self, id: &'static str) {
        let change = move |state: &mut SetupState, is_there: bool| {
            if let Some(program) = state.programs.iter_mut().find(|it| it.id == id) {
                program.is_in_terminal = !is_there;
                if is_there {
                    program.state = ready(id);
                }
            }
        };
        self.change(|state| change(state, false));
        self.later(move |state| change(state, true));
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
            SetupOrder::RunInTerminal(id) => self.run_in_terminal(id),
            SetupOrder::FinishFirstStart => self.change(|state| state.is_first_start = false),
            SetupOrder::StoreKey { service, .. } => {
                self.change(|state| store_key(state, service, true));
            }
            SetupOrder::ForgetKey(service) => {
                self.change(|state| store_key(state, service, false));
            }
            SetupOrder::SendUsage(on) => self.change(|state| state.usage.is_sent = on),
            SetupOrder::SendCrashes(on) => self.change(|state| state.usage.are_crashes_sent = on),
            SetupOrder::LetIn(on) => self.change(|state| {
                if let Some(outside) = &mut state.outside {
                    outside.are_let_in = on;
                }
            }),
            SetupOrder::Environment(_) => {}
            SetupOrder::NewToken => self.change(|state| {
                if let Some(outside) = &mut state.outside {
                    outside.token = "sample-token-two".to_string();
                }
            }),
            SetupOrder::GetPlugin(id) => self.get(id),
            SetupOrder::InstallPlugin { source, .. } => self.change(|state| {
                state.problem = Some(Problem::new(format!("There is no plugin at {source}.")));
            }),
            SetupOrder::MakePlugin { into, .. } => self.change(|state| {
                state.made_plugin = Some(into.join("you-titles"));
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
