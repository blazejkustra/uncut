//! WGSL that comes from a project: checked before the GPU sees it, and put into a module that binds
//! nothing but what it may read.

use naga::valid::{Capabilities, ValidationFlags, Validator};

use crate::RenderError;

/// The numbers a shader can be given.
pub(crate) const MOST_PARAMS: usize = 16;

/// The module of a shader node.
pub(crate) fn node_module(own: &str) -> Result<String, RenderError> {
    let module = [include_str!("shaders/learned_node.wgsl"), own].concat();
    checked(module, own).map_err(RenderError::Unsupported)
}

/// What is wrong with the WGSL of a shader node, with the line it is in.
pub fn check_node_shader(own: &str) -> Result<(), String> {
    let module = [include_str!("shaders/learned_node.wgsl"), own].concat();
    checked(module, own).map(drop)
}

fn checked(module: String, own: &str) -> Result<String, String> {
    let before = module.len() - own.len();
    let line_of = |offset: Option<usize>| {
        let inside = offset.and_then(|offset| offset.checked_sub(before));
        inside.map_or_else(String::new, |offset| {
            let lines = own.get(..offset).unwrap_or(own).matches('\n').count();
            format!(" in line {}", lines + 1)
        })
    };
    let parsed = naga::front::wgsl::parse_str(&module).map_err(|error| {
        let at = error.location(&module);
        let at = line_of(at.map(|at| at.offset as usize));
        format!("the shader can't be read{at}: {error}")
    })?;
    let mut validator = Validator::new(ValidationFlags::all(), Capabilities::empty());
    validator.validate(&parsed).map_err(|error| {
        let at = error.spans().next().and_then(|(span, _)| span.to_range());
        let at = line_of(at.map(|range| range.start));
        format!("the shader is wrong{at}: {}", reason_of(error.as_inner()))
    })?;
    Ok(module)
}

/// The last of the errors that led to this one, which names what is wrong.
fn reason_of(error: &(dyn std::error::Error + 'static)) -> String {
    let mut last = error;
    while let Some(source) = last.source() {
        last = source;
    }
    last.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str =
        "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return vec4f(uv, param(0), 1.0); }";

    #[test]
    fn a_good_shader_passes() {
        assert_eq!(check_node_shader(PLAIN), Ok(()));
    }

    #[test]
    fn a_wrong_one_is_told_with_its_line() {
        let unread = check_node_shader("fn effect(\nuv vec2f)").unwrap_err();
        assert!(unread.contains("in line 2"), "{unread}");
        let wrong = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f {\n  let a = 1;\n  return vec3f(uv, t);\n}";
        let wrong = check_node_shader(wrong).unwrap_err();
        assert!(wrong.contains("in line"), "{wrong}");
    }

    #[test]
    fn a_shader_reads_nothing_but_its_values() {
        let reaching = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return textureLoad(first, vec2i(0), 0); }";
        assert!(check_node_shader(reaching).is_err());
    }
}
