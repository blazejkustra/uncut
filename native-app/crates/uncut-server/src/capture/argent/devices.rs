//! The devices that Argent sees, and which of them can be recorded.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_protocol::{ARGENT_INSTALL, BootedDevice, CaptureDevice, Orientation};

use super::program::{Installed, Program, Run};

const LONGEST_BOOT: Duration = Duration::from_mins(9);
/// Emulators that are off have a name and no serial.
const EMULATOR: &str = "avd:";

/// What happens on a device before a take.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Prepare {
    pub orientation: Option<Orientation>,
    pub app: Option<String>,
}

pub(super) async fn list(program: &Program) -> Result<(Installed, Vec<CaptureDevice>), String> {
    let installed = program.installed().await;
    if !installed.is_there || installed.problem.is_some() {
        return Ok((installed, Vec::new()));
    }
    let cancel = CancellationToken::new();
    let run = Run::new(Path::new("/"), &cancel);
    let answer = program.tool("list-devices", &json!({}), run).await?;
    let raw = answer["devices"].as_array().map_or(&[][..], Vec::as_slice);
    let running: HashSet<_> = raw.iter().filter_map(|one| text(one, "avdName")).collect();
    let emulators = answer["avds"].as_array().into_iter().flatten();
    let emulators = emulators.filter_map(|one| text(one, "name"));
    let stopped = emulators.filter(|name| !running.contains(name));
    let stopped = stopped.map(|name| CaptureDevice {
        id: format!("{EMULATOR}{name}"),
        platform: "android".to_owned(),
        name: name.replace('_', " "),
        state: "stopped".to_owned(),
        recordable: false,
        reason: Some("Not running".to_owned()),
        bootable: true,
    });
    let devices = raw.iter().filter_map(device_of).chain(stopped).collect();
    Ok((installed, devices))
}

pub(super) async fn recordable(program: &Program, id: &str) -> Result<CaptureDevice, String> {
    let devices = known(program).await?;
    let ids: Vec<_> = devices.iter().map(|device| device.id.clone()).collect();
    let device = devices.into_iter().find(|device| device.id == id);
    let device = device.ok_or_else(|| {
        let others = match ids.as_slice() {
            [] => "Argent sees none right now".to_owned(),
            ids => format!("Argent sees {}", ids.join(", ")),
        };
        format!("There's no device {id}. {others}.")
    })?;
    match &device.reason {
        Some(reason) if !device.recordable => {
            Err(format!("{} can't be recorded: {reason}.", device.name))
        }
        _ => Ok(device),
    }
}

pub(super) async fn boot(program: &Program, id: &str) -> Result<BootedDevice, String> {
    let devices = known(program).await?;
    let device = devices.into_iter().find(|device| device.id == id);
    let device = device
        .ok_or_else(|| format!("There's no device {id} any more. Look for devices again."))?;
    let CaptureDevice { name, reason, .. } = device;
    if device.recordable {
        let device = id.to_owned();
        return Ok(BootedDevice { device, name });
    }
    if !device.bootable {
        let reason = reason.unwrap_or_default();
        return Err(format!("{name} can't be started from Uncut: {reason}."));
    }
    let emulator = id.strip_prefix(EMULATOR);
    let asked = match emulator {
        Some(name) => json!({ "avdName": name }),
        None => json!({ "udid": id }),
    };
    let cancel = CancellationToken::new();
    let run = Run {
        longest: LONGEST_BOOT,
        ..Run::new(Path::new("/"), &cancel)
    };
    let answer = program.tool("boot-device", &asked, run).await?;
    let booted = text(&answer, "udid").or_else(|| text(&answer, "serial"));
    let booted = booted.or(emulator.is_none().then_some(id));
    let device = booted.ok_or("Argent started the emulator but didn't say which device it is.")?;
    Ok(BootedDevice {
        device: device.to_owned(),
        name,
    })
}

pub(super) async fn prepare(
    program: &Program,
    device: &str,
    how: &Prepare,
    cancel: &CancellationToken,
) -> Result<(), String> {
    if let Some(orientation) = how.orientation {
        let asked = json!({ "udid": device, "orientation": orientation });
        let run = Run::new(Path::new("/"), cancel);
        program.tool("rotate", &asked, run).await?;
    }
    if let Some(app) = &how.app {
        let asked = json!({ "udid": device, "bundleId": app });
        let run = Run::new(Path::new("/"), cancel);
        program.tool("launch-app", &asked, run).await?;
    }
    Ok(())
}

impl Prepare {
    pub fn new(orientation: Option<Orientation>, app: Option<&str>) -> Result<Self, String> {
        let app = app.map(str::trim).filter(|app| !app.is_empty());
        let is_name = |app: &str| {
            let is_word = |sign: char| sign.is_ascii_alphanumeric() || sign == '_';
            app.len() <= 201
                && app.starts_with(is_word)
                && app.chars().all(|sign| is_word(sign) || ".-".contains(sign))
        };
        if app.is_some_and(|app| !is_name(app)) {
            return Err("The app has to look like com.example.app.".to_owned());
        }
        Ok(Self {
            orientation,
            app: app.map(str::to_owned),
        })
    }
}

async fn known(program: &Program) -> Result<Vec<CaptureDevice>, String> {
    let (installed, devices) = list(program).await?;
    if !installed.is_there {
        return Err(format!(
            "Argent isn't installed, so no device can be recorded. Install it with: {ARGENT_INSTALL}"
        ));
    }
    installed.problem.map_or(Ok(devices), Err)
}

fn device_of(raw: &Value) -> Option<CaptureDevice> {
    let id = ["udid", "serial", "id"]
        .iter()
        .find_map(|key| text(raw, key))?;
    let platform = text(raw, "platform").unwrap_or("unknown");
    let state = text(raw, "state").unwrap_or("unknown");
    let names = ["name", "model", "avdName", "title"];
    let name = names.iter().find_map(|key| text(raw, key)).unwrap_or(id);
    let emulator = text(raw, "avdName").filter(|_| platform == "android");
    let reason = why_not(raw, id, platform, state);
    Some(CaptureDevice {
        id: id.to_owned(),
        platform: platform.to_owned(),
        name: emulator.map_or_else(|| name.to_owned(), |name| name.replace('_', " ")),
        state: state.to_owned(),
        recordable: reason.is_none(),
        bootable: reason.as_deref() == Some(OFF) && state == "Shutdown",
        reason,
    })
}

const OFF: &str = "Not booted";

fn why_not(raw: &Value, id: &str, platform: &str, state: &str) -> Option<String> {
    let runtime = text(raw, "runtime").unwrap_or_default();
    let reason = match platform {
        "ios" if raw["kind"] == "device" => "Physical iPhones can't be recorded yet",
        "ios" if id.starts_with("remote:") || raw["remote"] == true => {
            "Remote simulators can't be recorded yet"
        }
        "ios" if raw["runtimeKind"] == "tv" || runtime.contains("tvOS") => {
            "tvOS simulators can't be recorded yet"
        }
        "ios" if state != "Booted" => OFF,
        "ios" => return None,
        "android" => match state {
            "device" => return None,
            "offline" => "Offline",
            "unauthorized" => "Not allowed to debug over USB",
            _ => "Not ready",
        },
        "chromium" => "Browsers and Electron apps can't be recorded yet",
        "vega" => "Fire TV can't be recorded yet",
        other => return Some(format!("{other} devices can't be recorded yet")),
    };
    Some(reason.to_owned())
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    let text = value[key].as_str()?.trim();
    (!text.is_empty()).then_some(text)
}
