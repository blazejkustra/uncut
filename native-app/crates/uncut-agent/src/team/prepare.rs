//! What a message needs from the disk and from other programs before its turn begins.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use uncut_protocol::agent::{AgentImage, AgentPlan, AgentProvider, ListedFolder};
use uncut_protocol::{BrandGet, Nothing, ProjectSkillsAsk, Refusal, call};
use uncut_store::new_file_in_project;

use super::Shared;
use super::send::Accepted;
use crate::claude_skills::{self, ClaudeSkill, InstalledPlugin, Places};
use crate::hosts::InstalledSkill;
use crate::js::head;
use crate::message::brand::Brand;
use crate::message::folders;
use crate::permissions::{NamedFolder, RealDisk, named_folders};
use crate::{plan, refusals};

const MOST_IMAGES: usize = 4;
const LARGEST_IMAGE: usize = 5 << 20;
const PLUGINS_STAY: Duration = Duration::from_secs(60);
const NO_CLAUDE: &str =
    "Claude Code isn't installed. Install it, sign in once with `claude`, then try again.";
const NO_CODEX: &str = "Codex isn't installed. Install it (`npm install -g @openai/codex`), sign in once with `codex login`, then try again.";

#[derive(Debug, Default)]
pub(super) struct Prepared {
    pub program: PathBuf,
    pub claude_skills: Vec<ClaudeSkill>,
    pub installed_skills: Vec<InstalledSkill>,
    pub brand: Brand,
    pub plan: AgentPlan,
    pub named: Vec<NamedFolder>,
    pub folders: Vec<ListedFolder>,
    /// About those folders, for the agent.
    pub folder_block: String,
    /// Where the pictures of the message are kept, for the chat and for the tools.
    pub pictures: Vec<PathBuf>,
}

pub(super) async fn prepare(shared: Arc<Shared>, accepted: Accepted) -> Result<Prepared, Refusal> {
    let pictures = pictures_of(accepted.message.images.as_deref().unwrap_or_default())?;
    let environment = &shared.options.environment;
    environment.ready().await;
    let provider = accepted.message.provider.unwrap_or_default();
    let program = shared.program(provider)?;
    let claude_skills = match provider {
        AgentProvider::Claude => shared.claude_skills(&program, &accepted.folder).await,
        AgentProvider::Codex => Vec::new(),
    };
    if accepted.is_compact {
        return Ok(Prepared {
            program,
            claude_skills,
            installed_skills: shared.installed_skills().await,
            brand: shared.brand().await,
            ..Prepared::default()
        });
    }
    let installed_skills = shared.installed_skills().await;
    let brand = shared.brand().await;
    let home = environment.home().display().to_string();
    let read = shared.runtime.spawn_blocking(move || {
        let folder = accepted.folder.display().to_string();
        let named = named_folders(&accepted.message.prompt, &folder, &home, &RealDisk);
        let (folders, folder_block) = folders::block(&named, &folder, &home);
        let pictures = keep_pictures(&accepted.folder, &accepted.turn, pictures);
        Prepared {
            program,
            claude_skills,
            installed_skills,
            brand,
            plan: plan::load(&accepted.folder),
            named,
            folders,
            folder_block,
            pictures: pictures.unwrap_or_else(|error| {
                tracing::error!("the pictures of a message can't be kept: {error}");
                Vec::new()
            }),
        }
    });
    read.await
        .map_err(|_| refusals::failed("Uncut couldn't read the project's folder."))
}

impl Shared {
    pub(super) fn program(&self, provider: AgentProvider) -> Result<PathBuf, Refusal> {
        let (variable, name, missing) = match provider {
            AgentProvider::Claude => ("UNCUT_CLAUDE", "claude", NO_CLAUDE),
            AgentProvider::Codex => ("UNCUT_CODEX", "codex", NO_CODEX),
        };
        let environment = &self.options.environment;
        let set = environment
            .own()
            .get(variable)
            .filter(|program| !program.is_empty());
        let found = set
            .map(PathBuf::from)
            .or_else(|| environment.find_program(name));
        found.ok_or_else(|| refusals::not_installed(missing))
    }

    /// The user's own Claude Code skills, those of the project only when the user trusts them.
    async fn claude_skills(&self, program: &Path, project: &Path) -> Vec<ClaudeSkill> {
        let plugins = self.plugins(program).await;
        self.skills_with(plugins, Some(project)).await.0
    }

    pub(super) async fn skills_with(
        &self,
        plugins: Vec<InstalledPlugin>,
        project: Option<&Path>,
    ) -> (Vec<ClaudeSkill>, Option<ProjectSkillsAsk>) {
        let environment = &self.options.environment;
        let (home, claude) = (environment.home(), environment.claude_folder());
        let is_claude_moved = claude != home.join(".claude");
        let home = home.canonicalize().unwrap_or(home);
        let data_folder = self.options.data_folder.clone();
        let project = project.unwrap_or(&home);
        let project = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        let found = self.runtime.spawn_blocking(move || {
            let places = Places {
                project: &project,
                home: &home,
                claude: &claude,
                is_claude_moved,
            };
            let all = claude_skills::find(&places, &plugins);
            claude_skills::trusted(all, &data_folder, &project)
        });
        found.await.unwrap_or_default()
    }

    /// The plugins as Claude Code listed them last. It is asked again behind the back of the caller.
    pub(super) fn plugins_known(self: &Arc<Self>) -> Vec<InstalledPlugin> {
        let known = self.plugins.try_lock().ok();
        let known = known.and_then(|known| known.as_ref().map(|(_, _, plugins)| plugins.clone()));
        let shared = Arc::clone(self);
        self.runtime.spawn(async move {
            shared.options.environment.ready().await;
            if let Ok(program) = shared.program(AgentProvider::Claude) {
                shared.plugins(&program).await;
            }
        });
        known.unwrap_or_default()
    }

    async fn plugins(&self, program: &Path) -> Vec<InstalledPlugin> {
        let mut known = self.plugins.lock().await;
        if let Some((at, of, plugins)) = &*known
            && at.elapsed() < PLUGINS_STAY
            && of == program
        {
            return plugins.clone();
        }
        let environment = self.options.environment.of_claude();
        let plugins = claude_skills::enabled_plugins(program, &environment).await;
        *known = Some((Instant::now(), program.to_path_buf(), plugins.clone()));
        plugins
    }

    async fn installed_skills(&self) -> Vec<InstalledSkill> {
        let Some(skills) = &self.hosts.skills else {
            return Vec::new();
        };
        skills.installed().await.unwrap_or_else(|refusal| {
            tracing::debug!("the plugins' skills can't be read: {}", refusal.message);
            Vec::new()
        })
    }

    pub(super) async fn brand(&self) -> Brand {
        let brand = call::<BrandGet>(&self.hosts.client, Nothing {}).await;
        let brand = brand.map_err(|refusal| refusal.message);
        let read = brand.and_then(|brand| {
            let brand = serde_json::to_value(brand).and_then(serde_json::from_value);
            brand.map_err(|error| error.to_string())
        });
        read.unwrap_or_else(|error| {
            tracing::debug!("the brand kits can't be read: {error}");
            Brand::default()
        })
    }
}

/// A picture of a message as a file.
struct Picture {
    extension: &'static str,
    bytes: Vec<u8>,
}

fn pictures_of(images: &[AgentImage]) -> Result<Vec<Picture>, Refusal> {
    if images.len() > MOST_IMAGES {
        let message = format!("Attach at most {MOST_IMAGES} images to a message.");
        return Err(refusals::failed(message));
    }
    let pictures = images.iter().map(|image| {
        let bytes = STANDARD.decode(&image.data).unwrap_or_default();
        let problem = match bytes.len() {
            0 => "empty",
            1..=LARGEST_IMAGE => {
                return Ok(Picture {
                    extension: image.mime_type.extension(),
                    bytes,
                });
            }
            _ => "over 5 MB",
        };
        let name = head(&image.name, 80);
        Err(refusals::failed(format!(
            "{name} is {problem}; attach a smaller image."
        )))
    });
    pictures.collect()
}

fn keep_pictures(project: &Path, turn: &str, pictures: Vec<Picture>) -> io::Result<Vec<PathBuf>> {
    let kept = pictures.iter().enumerate().map(|(index, picture)| {
        let name = format!("{turn}-{index}.{}", picture.extension);
        new_file_in_project(
            project,
            format!(".cache/agent-images/{name}"),
            &picture.bytes,
        )
    });
    kept.collect()
}
