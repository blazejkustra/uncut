//! What there is to make a film with, for the agents: modules, shader effects, plugins and checks.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use uncut_agent::hosts::{
    ChecksAsked, Edit, Kit, PluginAnswered, PluginCall, PluginSaid, Workshop, WrittenShader,
};
use uncut_checks::{PluginRule, RuleSpec, Severity};
use uncut_core::plan::agent::ShaderDef;
use uncut_model::Modules;
use uncut_plugins::{Call, Content, Rule};
use uncut_protocol::{Answer, ContributedShader, Refusal};
use uncut_render::check_effect_shader;

use super::client::LateClient;
use super::studio::{FromPlugins, Studio, check, try_on_a_picture};
use super::{module_rows, shaders};

static MODULES: LazyLock<Modules> = LazyLock::new(|| crate::modules(None).unwrap_or_default());

pub struct Shop {
    pub client: Arc<LateClient>,
    pub studio: Studio,
}

fn refused(why: impl Into<String>) -> Refusal {
    Refusal::new("refused", why.into())
}

impl Workshop for Shop {
    fn modules(&self, edit: Edit, kind: Option<String>) -> Answer<Vec<Value>> {
        self.client.with_core(async move |core| {
            let kind = kind.as_deref();
            let mut rows = module_rows::built_in(&MODULES, kind);
            let (found, approvals) = core.plugins.with_status().await;
            if kind.is_none_or(|kind| kind == "effect") {
                let of_plugins = core.plugins.contributions().await.shaders;
                let all = all_shaders(&edit, of_plugins);
                rows.extend(all.values().map(shader_row));
            }
            rows.extend(module_rows::plugins(&found, &approvals, kind));
            Ok(rows)
        })
    }

    fn kit(&self, edit: Edit) -> Answer<Kit> {
        self.client.with_core(async move |core| {
            let added = core.plugins.contributions().await;
            let looks = added.looks.into_iter().filter_map(|look| {
                let id = look["id"].as_str()?.to_owned();
                Some((id, look))
            });
            let shaders = all_shaders(&edit, added.shaders);
            Ok(Kit {
                looks: looks.collect(),
                shaders,
            })
        })
    }

    fn write_shader(
        &self,
        folder: PathBuf,
        arguments: Map<String, Value>,
    ) -> Answer<WrittenShader> {
        let draft = shaders::Draft::of(&arguments).and_then(|draft| {
            let good = check_effect_shader(&draft.def.wgsl);
            good.map_err(|why| format!("It doesn't run on the GPU: WGSL: {why}"))?;
            Ok(draft)
        });
        let draft = match draft {
            Ok(draft) => draft,
            Err(why) => return Box::pin(async { Err(refused(why)) }),
        };
        let def = draft.def.clone();
        let tried = self
            .studio
            .work(move |bench, _| Ok(try_on_a_picture(bench, &def)));
        Box::pin(async move {
            let (sample, note) = match tried.await? {
                Ok(sample) => (Some(sample), None),
                Err(why) => (None, Some(format!("Saved, but not tried: {why}."))),
            };
            let saving = tokio::task::spawn_blocking(move || {
                let (file, has_replaced) = draft.save(&folder)?;
                Ok::<_, String>((draft.def, file, has_replaced))
            });
            let saved = saving.await.map_err(|error| refused(error.to_string()))?;
            let (def, file, has_replaced) = saved.map_err(refused)?;
            Ok(WrittenShader {
                def,
                file,
                has_replaced,
                sample,
                note,
            })
        })
    }

    fn check(&self, edit: Edit, asked: ChecksAsked) -> Answer<Value> {
        let studio = self.studio.clone();
        self.client.with_core(async move |core| {
            let added = core.plugins.contributions().await;
            let plugins = FromPlugins {
                rules: added.rules.iter().filter_map(rule_of).collect(),
                found: crate::plugins::check(&core).await?,
            };
            studio
                .work(move |bench, _| Ok(check(bench, &edit, &asked, plugins)))
                .await
        })
    }

    fn plugin_tools(&self) -> Answer<Vec<Value>> {
        self.client.with_core(async |core| {
            let tools = core.plugins.tools().await.into_iter();
            let row = |tool: uncut_plugins::Tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                })
            };
            Ok(tools.map(row).collect())
        })
    }

    fn call_plugin(&self, call: PluginCall) -> Answer<Option<PluginAnswered>> {
        self.client.with_core(async move |core| {
            let asked = Call {
                tool: call.tool,
                arguments: call.arguments.into(),
                cancel: call.work,
                ..Call::default()
            };
            let called = core.plugins.call_tool(asked, Some(&call.folder)).await;
            Ok(called.map(|called| {
                let said = called
                    .result
                    .content
                    .into_iter()
                    .map(|content| match content {
                        Content::Text(text) => PluginSaid::Text(text),
                        Content::Picture { data, kind } => PluginSaid::Picture { kind, data },
                    });
                PluginAnswered {
                    said: said.collect(),
                    is_error: called.result.is_error,
                    has_recorded: called.result.declared.is_some(),
                }
            }))
        })
    }
}

/// By id. One of a plugin wins over the copy that a clip carries.
fn all_shaders(edit: &Edit, of_plugins: Vec<ContributedShader>) -> IndexMap<String, ShaderDef> {
    let mut all = shaders::of_project(&edit.folder, &edit.project);
    let of_plugins = of_plugins.into_iter().map(|shader| ShaderDef {
        id: shader.id,
        name: shader.name,
        description: shader.description,
        params: shader.params,
        wgsl: shader.wgsl,
    });
    all.extend(of_plugins.map(|def| (def.id.clone(), def)));
    all
}

fn shader_row(def: &ShaderDef) -> Value {
    let is_own = def.id.starts_with("project.");
    let mut row = Map::new();
    row.insert("kind".into(), "effect".into());
    row.insert("module".into(), "effect.shader".into());
    row.extend(module_rows::shader(
        &def.id,
        &def.name,
        &def.description,
        &def.params,
    ));
    let source = if is_own { "project" } else { "plugin" };
    row.insert("source".into(), source.into());
    Value::Object(row)
}

/// A rule that a plugin declares as data. Its own program checks the others.
fn rule_of(rule: &Rule) -> Option<PluginRule> {
    let declared = &rule.rule;
    let amount = |key: &str| declared[key].as_f64();
    let spec = match declared["type"].as_str()? {
        "max-words" => RuleSpec::MaxWords(amount("max")?),
        "banned-phrases" => {
            let phrases = declared["phrases"].as_array()?.iter();
            let phrases = phrases.filter_map(|phrase| Some(phrase.as_str()?.to_owned()));
            RuleSpec::BannedPhrases(phrases.collect())
        }
        "min-text-size" => RuleSpec::MinTextSize(amount("px")?),
        "end-card" => RuleSpec::EndCard(amount("seconds")),
        _ => return None,
    };
    Some(PluginRule {
        id: rule.id.clone(),
        title: rule.title.clone(),
        description: rule.description.clone(),
        severity: Severity::parse(&rule.severity).unwrap_or(Severity::Warn),
        hint: rule.hint.clone(),
        plugin: rule.plugin_name.clone(),
        spec,
    })
}
