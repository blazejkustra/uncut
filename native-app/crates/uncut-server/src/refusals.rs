//! The errors of the service layer in the shape of the TypeScript app.

use serde_json::{Map, Value, json};
use uncut_model::Problem;
use uncut_plugins::PluginError;
use uncut_plugins::generators::GenerateError;
use uncut_protocol::Refusal;
use uncut_store::session::{EditRefusal, SessionError};
use uncut_store::{ProjectError, Reason, explain};

pub(crate) fn no_project() -> Refusal {
    project_refusal(
        "no-project",
        "No project is open",
        json!({ "dir": null, "details": [] }),
    )
}

/// The imports of the TypeScript app name no folder.
pub(crate) fn no_project_to_import_into() -> Refusal {
    project_refusal("no-project", "No project is open", json!({ "details": [] }))
}

pub(crate) fn project_was_closed() -> Refusal {
    project_refusal(
        "no-project",
        "The project was closed before this finished.",
        json!({ "dir": null, "details": [] }),
    )
}

pub(crate) fn busy_elsewhere() -> Refusal {
    project_refusal(
        "open-elsewhere",
        "This project is busy in another Uncut window.",
        json!({ "dir": null, "details": [] }),
    )
}

pub(crate) fn worked_on() -> Refusal {
    project_refusal(
        "worked-on",
        "Someone else has changed this copy since it was made, so it stays.",
        json!({ "dir": null, "details": [] }),
    )
}

pub(crate) fn of_project(error: ProjectError) -> Refusal {
    let why = explain(&error);
    let folder = error.folder.map(|folder| folder.display().to_string());
    let mut fields = json!({ "dir": folder, "details": problems(&error.details) });
    if let Some(holder) = error.holder {
        fields["holderPid"] = holder.into();
    }
    let message = match error.reason {
        Reason::Invalid if !error.details.is_empty() => why,
        _ => error.message,
    };
    project_refusal(error.reason.as_str(), &message, fields)
}

pub(crate) fn of_session(error: SessionError) -> Refusal {
    match error {
        SessionError::Project(error) => of_project(error),
        SessionError::Refused(EditRefusal {
            message, problems, ..
        }) => Refusal {
            reason: "EditRefused".to_string(),
            message,
            details: json!({ "_tag": "EditRefused", "details": self::problems(&problems) }),
        },
    }
}

pub(crate) fn of_export(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("ExportError", reason, message)
}

pub(crate) fn of_brand(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("BrandError", reason, message)
}

pub(crate) fn of_template(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("TemplateError", reason, message)
}

pub(crate) fn of_vision(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("VisionError", reason, message)
}

pub(crate) fn of_plugin(error: PluginError) -> Refusal {
    tagged("PluginError", error.reason.as_str(), error.message)
}

pub(crate) fn of_generate(error: GenerateError) -> Refusal {
    tagged("GenerateError", error.reason.as_str(), error.message)
}

pub(crate) fn of_voice(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("VoiceError", reason, message)
}

pub(crate) fn of_library(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("LibraryError", reason, message)
}

pub(crate) fn of_capture(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("CaptureError", reason, message)
}

pub(crate) fn of_link(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("LinkError", reason, message)
}

pub(crate) fn of_files(reason: &str, message: impl Into<String>) -> Refusal {
    tagged("FilesError", reason, message)
}

pub(crate) fn no_recent_media() -> Refusal {
    let message = "That file isn't in the media index any more.";
    project_refusal("missing", message, json!({ "details": [] }))
}

/// A media that was brought from another project didn't come in.
pub(crate) fn not_brought(message: &str) -> Refusal {
    project_refusal("io", message, json!({ "details": [] }))
}

pub(crate) fn invalid_request(method: &str, problem: impl std::fmt::Display) -> Refusal {
    tagged(
        "InvalidRequest",
        "invalid-request",
        format!("{method} was called with something it doesn't take: {problem}"),
    )
}

pub(crate) fn busy() -> Refusal {
    let message = "Uncut is still working on what it was asked before. Try again in a moment.";
    tagged("Unavailable", "busy", message)
}

pub(crate) fn closing() -> Refusal {
    tagged("Unavailable", "closing", "Uncut is closing.")
}

pub(crate) fn import_ended() -> Refusal {
    tagged(
        "Unavailable",
        "cancelled",
        "It was stopped, so nothing was added.",
    )
}

pub(crate) fn stopped() -> Refusal {
    let message = "Uncut had to stop working on the project after an error of its own. What was \
                   saved is safe: open the project again.";
    tagged("Unavailable", "internal", message)
}

fn tagged(tag: &str, reason: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        details: json!({ "_tag": tag }),
        ..Refusal::new(reason, message)
    }
}

fn project_refusal(reason: &str, message: &str, fields: Value) -> Refusal {
    let mut details = Map::from_iter([("_tag".to_string(), "ProjectError".into())]);
    if let Value::Object(fields) = fields {
        details.extend(fields);
    }
    Refusal {
        details: Value::Object(details),
        ..Refusal::new(reason, message)
    }
}

fn problems(problems: &[Problem]) -> Value {
    let one = |problem: &Problem| json!({ "code": problem.code, "path": problem.path, "message": problem.message });
    problems.iter().map(one).collect()
}
