//! The shader effects that come with the app. A clip carries the whole code of its shader.

use std::sync::LazyLock;

use serde_json::{Value, json};
use uncut_core::plan::agent::ShaderDef;
use uncut_model::{JsonField as _, ModuleUse};

pub static SHADERS: LazyLock<Vec<ShaderDef>> = LazyLock::new(|| {
    let read = serde_json::from_str::<Vec<Value>>(include_str!("shaders.json"));
    let all = read.unwrap_or_default();
    all.iter().filter_map(shader).collect()
});

fn shader(read: &Value) -> Option<ShaderDef> {
    let text = |key: &str| read[key].as_str().map(str::to_string);
    Some(ShaderDef {
        id: text("id")?,
        name: text("name")?,
        description: text("description")?,
        params: read["params"].as_array()?.clone(),
        wgsl: text("wgsl")?,
    })
}

/// The effect as a new clip gets it.
pub fn usual(shader: &ShaderDef) -> Option<ModuleUse> {
    ModuleUse::from_value(shader.entry(&json!({}))).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_shaders_can_be_put_on_a_clip() {
        assert_eq!(SHADERS.len(), 4);
        assert!(SHADERS.iter().all(|shader| usual(shader).is_some()));
    }
}
