//! What Uncut needs on this Mac, looked at for real: the agents' programs and how they are signed
//! in, FFmpeg, whisper.cpp and Argent once it is added. Looking changes nothing.

mod agents;
mod probe;
mod tools;

use std::path::Path;
use std::sync::Arc;

use uncut_protocol::{Answer, Refusal, SetupAsked, SetupCheck, SetupDone, SetupFix, SetupStatus};
use uncut_store::Settings;

use crate::refusals;
use crate::service::Core;

struct Known {
    id: &'static str,
    name: &'static str,
    is_optional: bool,
}

impl Known {
    fn row(&self, status: SetupStatus, detail: impl Into<String>) -> SetupCheck {
        SetupCheck {
            id: self.id.to_string(),
            name: self.name.to_string(),
            status,
            optional: self.is_optional,
            version: None,
            path: None,
            detail: detail.into(),
            fix: None,
        }
    }

    fn missing(&self, detail: impl Into<String>, fix: Option<SetupFix>) -> SetupCheck {
        SetupCheck {
            fix,
            ..self.row(SetupStatus::Missing, detail)
        }
    }

    fn failed(&self, program: &Path, detail: String) -> SetupCheck {
        self.found(program, None, SetupStatus::Error, detail)
    }

    fn found(
        &self,
        program: &Path,
        version: Option<String>,
        status: SetupStatus,
        detail: impl Into<String>,
    ) -> SetupCheck {
        SetupCheck {
            version,
            path: Some(program.display().to_string()),
            ..self.row(status, detail)
        }
    }
}

fn fix(text: &str, command: &str) -> Option<SetupFix> {
    Some(SetupFix {
        text: text.to_string(),
        command: Some(command.to_string()),
    })
}

async fn when(is_asked: bool, look: impl Future<Output = SetupCheck>) -> Option<SetupCheck> {
    match is_asked {
        true => Some(look.await),
        false => None,
    }
}

/// The answer comes when the slowest of them has answered, so a window asks for each on its own.
pub(crate) fn check(core: &Arc<Core>, asked: SetupAsked) -> Answer<Vec<SetupCheck>> {
    let looking = Arc::clone(core);
    let rows = core.runtime.spawn(async move {
        let environment = looking.programs.environment().await;
        let tools = &looking.tools;
        tools.look_in_too(environment.path());
        let is_asked = |id: &str| match &asked.only {
            Some(only) => only.iter().any(|it| it == id),
            None => true,
        };
        let has_argent = crate::capture::is_added(&looking.plugins).await;
        let rows = tokio::join!(
            when(is_asked("claude"), agents::claude(environment)),
            when(is_asked("codex"), agents::codex(environment)),
            when(has_argent && is_asked("argent"), tools::argent(environment)),
            when(is_asked("ffmpeg"), tools::ffmpeg(environment, tools)),
            when(is_asked("whisper"), tools::whisper(environment, tools)),
        );
        let rows = [rows.0, rows.1, rows.2, rows.3, rows.4];
        rows.into_iter().flatten().collect()
    });
    Box::pin(async move { rows.await.map_err(|_| refusals::closing()) })
}

pub(crate) fn state(core: &Arc<Core>) -> Answer<SetupDone> {
    let settings = Settings::in_folder(&core.data_folder);
    core.off_the_loop(move || {
        Ok(SetupDone {
            onboarded: settings.is_onboarded(),
        })
    })
}

pub(crate) fn complete(core: &Arc<Core>) -> Answer<SetupDone> {
    let settings = Settings::in_folder(&core.data_folder);
    core.off_the_loop(move || {
        let kept = settings.set_onboarded();
        kept.map_err(|error| Refusal::new("disk", error.sentence()))?;
        Ok(SetupDone { onboarded: true })
    })
}
