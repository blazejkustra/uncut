use indexmap::IndexMap;
use serde_json::{Value, json};
use uncut_compat::json::{number, to_text};
use uncut_model::Object;
use uncut_model::shader::{SHADER_EFFECT, is_colour, shader_value_problems};

/// A shader effect that a clip can be given by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub params: Vec<Value>,
    pub wgsl: String,
}

/// The agent names a shader effect and its values. Its code and its parameters are filled in, so
/// the clip draws the same whatever becomes of the effect.
pub fn expand_shaders(
    ops: Vec<Value>,
    known: &IndexMap<String, ShaderDef>,
) -> Result<Vec<Value>, String> {
    let fill = |mut op: Value| {
        let holder = match op["op"].as_str() {
            Some("update_item") => "set",
            Some("insert_item") => "item",
            _ => return Ok(op),
        };
        let effects = op
            .get_mut(holder)
            .and_then(|holder| holder.get_mut("effects"));
        let effects = effects.and_then(Value::as_array_mut);
        for effect in effects.into_iter().flatten() {
            if effect["module"] == SHADER_EFFECT {
                fill_in(effect, known)?;
            }
        }
        Ok(op)
    };
    ops.into_iter().map(fill).collect()
}

fn fill_in(effect: &mut Value, known: &IndexMap<String, ShaderDef>) -> Result<(), String> {
    let params = &effect["params"];
    let id = params["shader"].as_str().unwrap_or_default();
    let Some(def) = known.get(id) else {
        // One that was copied whole from another clip is checked like the rest of the edit.
        if params["wgsl"].is_string() && params["fields"].is_array() {
            return Ok(());
        }
        let names: Vec<_> = known.keys().map(String::as_str).collect();
        let names = if names.is_empty() {
            "none (write one with shader_write, or the user enables a shader plugin)".to_owned()
        } else {
            names.join(", ")
        };
        return Err(format!(
            "There's no shader effect \"{id}\". Known: {names}."
        ));
    };
    let problems = shader_value_problems(&def.params, &params["values"]);
    if !problems.is_empty() {
        return Err(format!("{}: {}", def.name, problems.join(" ")));
    }
    let is_off = uncut_compat::json::is_truthy(&effect["bypass"]);
    let mut entry = def.entry(&params["values"]);
    if is_off {
        entry["bypass"] = true.into();
    }
    *effect = entry;
    Ok(())
}

impl ShaderDef {
    /// The effect as a clip carries it.
    pub fn entry(&self, given: &Value) -> Value {
        json!({
            "module": SHADER_EFFECT,
            "params": {
                "shader": self.id,
                "name": self.name,
                "wgsl": self.wgsl,
                "fields": self.params,
                "values": self.values(given),
            },
        })
    }

    /// What isn't given, or can't be used, gets the default.
    fn values(&self, given: &Value) -> Object {
        let value_of = |param: &Value| {
            let key = param["key"].as_str().unwrap_or_default();
            let given = given.get(key);
            let default = &param["default"];
            let value = match param["type"].as_str() {
                Some("number") => match given.and_then(Value::as_f64) {
                    Some(value) => {
                        let min = param["min"].as_f64().unwrap_or(value);
                        let max = param["max"].as_f64().unwrap_or(value);
                        number(value.max(min).min(max))
                    }
                    None => default.clone(),
                },
                Some("color") => {
                    let colour = given.filter(|value| is_colour(Some(*value)));
                    to_text(colour.unwrap_or(default)).to_lowercase().into()
                }
                _ => {
                    let is_on = given.and_then(Value::as_bool);
                    is_on
                        .unwrap_or_else(|| uncut_compat::json::is_truthy(default))
                        .into()
                }
            };
            (key.to_owned(), value)
        };
        self.params.iter().map(value_of).collect()
    }
}
