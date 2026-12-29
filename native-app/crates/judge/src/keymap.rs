//! The answers about the keys: what each runs, and what giving one away does.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use uncut_keymap::{Check, Choice, Command, Preset, Press, Settle, reserved};

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    let text = value[key].as_str();
    text.with_context(|| format!("{key} is a text"))
}

fn preset(value: &Value) -> Result<Preset> {
    Ok(match text(value, "preset")? {
        "uncut" => Preset::Uncut,
        "premiere" => Preset::Premiere,
        "resolve" => Preset::Resolve,
        "finalcut" => Preset::FinalCut,
        other => bail!("no such preset: {other}"),
    })
}

fn command(name: &str) -> Result<Command> {
    let name = match name {
        "prevEdit" => "previousEdit",
        "prevKey" => "previousKey",
        name => name,
    };
    Ok(serde_json::from_value(json!(name))?)
}

fn texts(value: &Value) -> Vec<String> {
    let texts = value.as_array().into_iter().flatten();
    let texts = texts.filter_map(Value::as_str);
    texts.map(str::to_string).collect()
}

fn keys_of(choice: &Choice) -> Result<Value> {
    let mut keys = serde_json::Map::new();
    for command in Command::ALL {
        let name = serde_json::to_value(command)?;
        let name = name.as_str().context("a command's name is a text")?;
        keys.insert(name.to_string(), json!(choice.keys(*command)));
    }
    Ok(Value::Object(keys))
}

fn clashes(choice: &Choice) -> usize {
    let all = Command::ALL
        .iter()
        .flat_map(|command| choice.keys(*command));
    let mut all: Vec<String> = all.collect();
    all.sort();
    let mut kinds = all.chunk_by(|one, other| one == other);
    let clashing = kinds
        .by_ref()
        .filter(|keys| keys.len() > 1 || reserved(&keys[0]).is_some());
    clashing.count()
}

fn shown(choice: &Choice, asked: &[String]) -> Result<Value> {
    let mut changed: Vec<String> = Vec::new();
    for command in choice.changes.keys() {
        let name = serde_json::to_value(command)?;
        changed.extend(name.as_str().map(str::to_string));
    }
    changed.sort();
    let runs: Vec<_> = asked.iter().map(|key| choice.command(key)).collect();
    Ok(json!({
        "keys": keys_of(choice)?,
        "changed": changed,
        "runs": runs,
        "clashes": clashes(choice),
    }))
}

fn check(choice: &Choice, of: Command, key: &str) -> Value {
    match choice.check(of, key) {
        Check::Free => json!("ok"),
        Check::Same => json!("same"),
        Check::Taken(by) => json!({ "taken": by }),
        Check::Reserved(_) => json!("reserved"),
    }
}

/// Answers with the check of the key, where one is given.
fn change(choice: &mut Choice, step: &Value) -> Result<Value> {
    let of = command(text(step, "action")?)?;
    let slot = step["slot"].as_u64().map(|slot| slot as usize);
    match text(step, "do")? {
        "assign" => {
            let key = text(step, "key")?;
            let answer = check(choice, of, key);
            let settle = match text(step, "settle")? {
                "swap" => Settle::Swap,
                _ => Settle::Replace,
            };
            choice.assign(of, key, slot, settle);
            return Ok(answer);
        }
        "remove" => choice.remove(of, slot.context("a key to remove")?),
        _ => drop(choice.changes.remove(&of)),
    }
    Ok(Value::Null)
}

pub fn changes(input: &Value) -> Result<Value> {
    let asked = texts(&input["asked"]);
    let mut choice = Choice::of(preset(input)?);
    let mut answers = vec![shown(&choice, &asked)?];
    for step in input["steps"].as_array().into_iter().flatten() {
        let check = change(&mut choice, step)?;
        let mut answer = shown(&choice, &asked)?;
        answer["check"] = check;
        answers.push(answer);
    }
    Ok(json!(answers))
}

pub fn stored(input: &Value) -> Result<Value> {
    let mut choice = Choice::of(preset(input)?);
    for (name, keys) in input["changes"].as_object().into_iter().flatten() {
        choice.changes.insert(command(name)?, texts(keys));
    }
    keys_of(&choice.cleaned())
}

pub fn is_reserved(input: &Value) -> Result<Value> {
    let keys = texts(&input["keys"]);
    Ok(keys.iter().map(|key| reserved(key).is_some()).collect())
}

pub fn written(input: &Value) -> Result<Value> {
    let presses = input["presses"].as_array().into_iter().flatten();
    let written = presses.map(|press| {
        let native = &press["native"];
        let is_held = |key: &str| native[key] == true;
        let press = Press {
            key: text(native, "key")?,
            code: native["code"].as_u64().map(|code| code as u16),
            control: is_held("control"),
            option: is_held("option"),
            shift: is_held("shift"),
            command: is_held("command"),
        };
        Ok(json!(press.written()))
    });
    written.collect()
}
