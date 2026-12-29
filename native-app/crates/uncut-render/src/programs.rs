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

/// Room for the parameters of an effect, colours padded to four numbers.
pub(crate) const EFFECT_FLOATS: usize = 4 * MOST_PARAMS;

/// Where a parameter lies among the numbers of `Params`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub at: usize,
    pub count: usize,
}

#[derive(Debug)]
pub(crate) struct EffectModule {
    pub module: String,
    pub fields: Vec<Field>,
}

/// The module of an effect on a clip.
pub(crate) fn effect_module(own: &str) -> Result<EffectModule, String> {
    let has_params = own.contains("Params");
    let (params, argument) = if has_params {
        ("@align(16) params: Params,", ", uncut_values.params")
    } else {
        ("", "")
    };
    let around = include_str!("shaders/learned_effect.wgsl")
        .replace("UNCUT_PARAMS", params)
        .replace("UNCUT_ARGUMENT", argument);
    let (module, parsed) = parsed([own, &around].concat(), own, 0)?;
    Ok(EffectModule {
        module,
        fields: fields_of(&parsed)?,
    })
}

/// What is wrong with the WGSL of an effect on a clip, with the line it is in.
pub fn check_effect_shader(own: &str) -> Result<(), String> {
    effect_module(own).map(drop)
}

fn fields_of(module: &naga::Module) -> Result<Vec<Field>, String> {
    let mut types = module.types.iter();
    let Some((_, params)) = types.find(|(_, one)| one.name.as_deref() == Some("Params")) else {
        return Ok(Vec::new());
    };
    let naga::TypeInner::Struct { members, .. } = &params.inner else {
        return Err("Params has to be a struct".to_owned());
    };
    let fields = members.iter().map(|member| {
        let count = match module.types[member.ty].inner {
            naga::TypeInner::Scalar(naga::Scalar::F32) => 1,
            naga::TypeInner::Vector {
                size: naga::VectorSize::Tri,
                scalar: naga::Scalar::F32,
            } => 3,
            _ => {
                let name = member.name.as_deref().unwrap_or_default();
                return Err(format!("{name} in Params has to be f32 or vec3f"));
            }
        };
        let at = member.offset as usize / size_of::<f32>();
        Ok(Field { at, count })
    });
    let fields: Vec<Field> = fields.collect::<Result<_, _>>()?;
    let has_room = fields.len() <= MOST_PARAMS;
    has_room
        .then_some(fields)
        .ok_or_else(|| format!("a shader takes at most {MOST_PARAMS} params"))
}

fn checked(module: String, own: &str) -> Result<String, String> {
    let before = module.len() - own.len();
    parsed(module, own, before).map(|(module, _)| module)
}

/// `before` is how much of the module comes before the project's own source.
fn parsed(module: String, own: &str, before: usize) -> Result<(String, naga::Module), String> {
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
    Ok((module, parsed))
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
    fn the_params_of_an_effect_lie_where_wgsl_puts_them() {
        let own = "struct Params { much: f32, tint: vec3f, more: f32 }
            fn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f {
              return frame(uv) * vec4f(p.tint, p.much + p.more);
            }";
        let fields = effect_module(own).expect("an effect").fields;
        let places: Vec<_> = fields.iter().map(|field| (field.at, field.count)).collect();
        assert_eq!(places, [(0, 1), (4, 3), (7, 1)]);
        let plain = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return frame(uv); }";
        assert_eq!(check_effect_shader(plain), Ok(()));
        let wrong = check_effect_shader(&plain.replace("frame(uv)", "\nother(uv)")).unwrap_err();
        assert!(wrong.contains("in line 2"), "{wrong}");
    }

    #[test]
    fn a_shader_reads_nothing_but_its_values() {
        let reaching = "fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { return textureLoad(first, vec2i(0), 0); }";
        assert!(check_node_shader(reaching).is_err());
    }
}
