//! `argent_boot`: starts a simulator or an emulator that the user allows on a card.

use serde_json::{Value, json};
use uncut_protocol::agent::BootAsk;
use uncut_protocol::{
    CaptureBoot, CaptureDevice, CaptureDevices, Nothing, WhichDevice, call as ask,
};

use super::{Call, ToolAnswer, arguments};
use crate::js::head;
use crate::team::{Asks, Patience, Verdict};

const LONGEST_APP: usize = 200;
const PICK: &str = "Pick one and call argent_boot with its device: the user is asked on a card before anything starts. A running one can be recorded now with argent_record.";

pub async fn boot(call: Call) -> ToolAnswer {
    let client = &call.caller.hosts().client;
    let state = match ask::<CaptureDevices>(client, Nothing {}).await {
        Ok(state) => state,
        Err(why) => return missing(format!("Argent isn't available: {}", why.message)),
    };
    if !state.installed {
        return missing(format!("Argent isn't installed ({}).", state.install));
    }
    if let Some(problem) = state.problem {
        return missing(problem);
    }
    let Some(wanted) = arguments::words(&call.arguments, "device") else {
        return ToolAnswer::value(&listed(&state.devices));
    };
    if let Some(running) = running(&state.devices, wanted) {
        let mut answer = booted(&running.id, &running.name, app_of(&call));
        answer["already"] = true.into();
        return ToolAnswer::value(&answer);
    }
    let Some(device) = bootable(&state.devices, wanted) else {
        let mut answer = listed(&state.devices);
        answer["booted"] = false.into();
        let wanted = head(wanted, 80);
        answer["message"] = format!("No device that can be started matches \"{wanted}\".").into();
        return ToolAnswer::refused_with(&answer);
    };
    if let Some(refusal) = asked(&call, device).await {
        return ToolAnswer::refused_with(&refusal);
    }
    let which = WhichDevice {
        device: device.id.clone(),
    };
    match ask::<CaptureBoot>(client, which).await {
        Ok(started) => ToolAnswer::value(&booted(&started.device, &started.name, app_of(&call))),
        Err(why) => {
            let message = format!("{} didn't start: {}", device.name, why.message);
            ToolAnswer::refused_with(&json!({ "booted": false, "message": message }))
        }
    }
}

/// Once for each device and chat. Some: why it stays off.
async fn asked(call: &Call, device: &CaptureDevice) -> Option<Value> {
    let grant = format!("Boot:{}", device.id);
    if call.caller.is_granted(&grant).await {
        return None;
    }
    let about = BootAsk {
        device: device.id.clone(),
        name: device.name.clone(),
        platform: device.platform.clone(),
        kind: kind_of(device),
        bundle_id: app_of(call).map(str::to_owned),
    };
    let text = format!("Start {}?", device.name);
    let asks = Asks::Device;
    let answer = call.caller.ask(asks, &text, Patience::Approval, |card| {
        card.boot = Some(about);
    });
    let message = match answer.await.map(|answer| answer.verdict) {
        Ok(Verdict::Allowed) => {
            call.caller.grant(grant).await;
            return None;
        }
        Err(why) => why,
        Ok(Verdict::Refused) => format!("The user didn't want {} started.", device.name),
        Ok(Verdict::TimedOut) => {
            "Nobody answered the card in the chat within 2 minutes, so nothing was started."
                .to_owned()
        }
        Ok(Verdict::Stopped) => "The turn was stopped, so nothing was started.".to_owned(),
    };
    Some(json!({
        "booted": false,
        "approved": false,
        "message": message,
        "next": "Don't ask again in this turn. Ask the user for a recording or footage instead of drawing a placeholder.",
    }))
}

fn missing(message: String) -> ToolAnswer {
    ToolAnswer::refused_with(&json!({
        "booted": false,
        "message": message,
        "next": "Ask the user for a recording, or to set Argent up (the Record panel says how). Don't draw a placeholder phone without asking.",
    }))
}

fn listed(devices: &[CaptureDevice]) -> Value {
    let rows = |is_in: fn(&CaptureDevice) -> bool| -> Vec<Value> {
        let devices = devices.iter().filter(|device| is_in(device));
        let row = |device: &CaptureDevice| json!({ "device": device.id, "name": device.name, "kind": kind_of(device) });
        devices.map(row).collect()
    };
    let bootable = rows(|device| device.bootable);
    let running = rows(|device| device.recordable);
    let next = match (bootable.is_empty(), running.is_empty()) {
        (false, _) => PICK,
        (true, false) => "Nothing to start; record a running one with argent_record.",
        (true, true) => "No simulator or emulator can be started here: ask the user.",
    };
    json!({ "bootable": bootable, "running": running, "next": next })
}

fn booted(device: &str, name: &str, app: Option<&str>) -> Value {
    let app = match app {
        Some(app) => format!("bundleId: \"{app}\""),
        None => "bundleId (the app to open)".to_owned(),
    };
    json!({
        "booted": true,
        "device": device,
        "name": name,
        "next": format!("Record it: argent_record {{device: \"{device}\", {app}, flow (a saved flow) or seconds}}."),
    })
}

fn is_named(device: &CaptureDevice, wanted: &str) -> bool {
    device.id == wanted || device.name.to_lowercase() == wanted.to_lowercase()
}

fn running<'a>(devices: &'a [CaptureDevice], wanted: &str) -> Option<&'a CaptureDevice> {
    let mut running = devices.iter().filter(|device| device.recordable);
    running.find(|device| is_named(device, wanted))
}

/// By its id or name, or by a part of the name that only one has.
fn bootable<'a>(devices: &'a [CaptureDevice], wanted: &str) -> Option<&'a CaptureDevice> {
    let bootable = || devices.iter().filter(|device| device.bootable);
    let by_id = bootable().find(|device| device.id == wanted);
    if let Some(device) = by_id.or_else(|| bootable().find(|device| is_named(device, wanted))) {
        return Some(device);
    }
    let part = wanted.to_lowercase();
    let mut alike = bootable().filter(|device| device.name.to_lowercase().contains(&part));
    alike.next().filter(|_| alike.next().is_none())
}

fn kind_of(device: &CaptureDevice) -> String {
    match device.platform.to_lowercase().as_str() {
        platform if platform.contains("android") => "Android emulator".to_owned(),
        platform if platform.contains("ios") => "iOS simulator".to_owned(),
        _ => format!("{} device", device.platform),
    }
}

fn app_of(call: &Call) -> Option<&str> {
    let is_id = |app: &&str| {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "._-".contains(letter);
        app.len() <= LONGEST_APP && app.chars().all(is_plain) && !app.starts_with(['.', '-'])
    };
    arguments::words(&call.arguments, "bundleId").filter(is_id)
}
