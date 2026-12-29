//! The programs that are no agents. None of them gets a key.

use uncut_agent::environment::Environment;
use uncut_media::tools::Tools;
use uncut_protocol::{ARGENT_INSTALL, SetupCheck, SetupFix, SetupStatus};

use super::probe::version;
use super::{Known, fix};
use crate::capture::find_argent;

const ARGENT: Known = Known {
    id: "argent",
    name: "Argent",
    is_optional: true,
};
const FFMPEG: Known = Known {
    id: "ffmpeg",
    name: "ffmpeg",
    is_optional: false,
};
const WHISPER: Known = Known {
    id: "whisper",
    name: "whisper.cpp",
    is_optional: true,
};

pub async fn argent(environment: &Environment) -> SetupCheck {
    let Some(program) = find_argent(environment) else {
        return ARGENT.missing(
            "Not installed. Optional: records simulators, emulators and apps for you.",
            fix("Set it up with:", ARGENT_INSTALL),
        );
    };
    match version(&program, &["--version"], &environment.of_plugins()).await {
        Ok(version) => ARGENT.found(
            &program,
            version,
            SetupStatus::Ready,
            "Ready to record apps.",
        ),
        Err(problem) => ARGENT.failed(&program, problem),
    }
}

pub async fn ffmpeg(environment: &Environment, tools: &Tools) -> SetupCheck {
    let (program, prober) = (tools.ffmpeg(), tools.ffprobe());
    let (Ok(program), Ok(_)) = (&program, &prober) else {
        let missing = match (&program, &prober) {
            (Ok(_), _) => "ffprobe",
            (_, Ok(_)) => "ffmpeg",
            _ => "ffmpeg and ffprobe",
        };
        return SetupCheck {
            path: program.or(prober).ok().map(|it| it.display().to_string()),
            ..FFMPEG.missing(
                format!("{missing} not found. Thumbnails, waveforms and export need both."),
                install_ffmpeg(),
            )
        };
    };
    match version(program, &["-version"], &environment.of_plugins()).await {
        Ok(version) => FFMPEG.found(
            program,
            version,
            SetupStatus::Ready,
            "ffmpeg and ffprobe found.",
        ),
        Err(problem) => FFMPEG.failed(program, problem),
    }
}

fn install_ffmpeg() -> Option<SetupFix> {
    if cfg!(target_os = "macos") {
        return fix("Install with Homebrew:", "brew install ffmpeg");
    }
    fix("Install on Debian or Ubuntu:", "sudo apt install ffmpeg")
}

/// The speech models are shown and downloaded elsewhere.
pub async fn whisper(environment: &Environment, tools: &Tools) -> SetupCheck {
    let Some(program) = tools.find(uncut_analysis::transcript::WHISPER_PROGRAM) else {
        if cfg!(target_os = "macos") {
            return WHISPER.missing(
                "Not installed. Optional: transcribes speech on this Mac, so the agent can cut by what's said.",
                fix("Install with Homebrew:", "brew install whisper-cpp"),
            );
        }
        return WHISPER.missing(
            "Not installed. Optional: transcribes speech on this server, so the agent can cut by what's said. Uncut's archive and container for Linux have it.",
            None,
        );
    };
    match version(&program, &["--version"], &environment.of_plugins()).await {
        Ok(version) => WHISPER.found(
            &program,
            version,
            SetupStatus::Ready,
            if cfg!(target_os = "macos") {
                "Transcribes speech on this Mac."
            } else {
                "Transcribes speech on this server."
            },
        ),
        Err(problem) => WHISPER.failed(&program, problem),
    }
}
