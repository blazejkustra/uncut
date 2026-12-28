//! Making something in the turn of an agent. The agent asked the user about its price before.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};
use uncut_agent::hosts::{Arrived, Biller, Generated, MakeAsked, NotGenerated, Priced};
use uncut_plugins::generators::{Target, needs_key, provider_name};
use uncut_protocol::{KeyProvider, Refusal};

use super::{Destination, Making};
use crate::refusals;

impl Making {
    pub async fn price(&self, arguments: Map<String, Value>) -> Result<Priced, Refusal> {
        let planned = self.generators.plan(&arguments).await;
        let planned = planned.map_err(refusals::of_generate)?;
        let biller = match planned.provider {
            Some(provider) => Some(Biller {
                id: name_of(provider),
                name: provider_name(provider).to_owned(),
                has_key: self.generators.keys().has(provider).await,
                needs_key: needs_key(provider),
            }),
            None => None,
        };
        Ok(Priced {
            generator: planned.plan.generator,
            kind: planned.plan.kind,
            seconds: planned.plan.seconds,
            biller,
            estimate: planned.plan.estimate,
        })
    }

    pub async fn keys(&self) -> Vec<(String, bool)> {
        let keys = self.generators.keys().list().await.into_iter();
        keys.map(|key| (name_of(key.provider), key.set)).collect()
    }

    pub async fn make_in_turn(
        self: Arc<Self>,
        asked: MakeAsked,
    ) -> Result<Result<Generated, NotGenerated>, Refusal> {
        let planned = self.generators.plan(&asked.arguments).await;
        let plan = planned.map_err(refusals::of_generate)?.plan;
        let opening = asked.opening;
        let destination = self.project.ask(move |desk| {
            let canvas = desk.project_of(opening)?.project.canvas.clone();
            let opening = desk.opening_of(opening);
            Ok(Destination {
                opening: opening.ok_or_else(refusals::project_was_closed)?,
                canvas: (canvas.width as u32, canvas.height as u32),
            })
        });
        let destination = destination.await?;
        let was_sent = Arc::new(AtomicBool::new(false));
        let sent = Arc::clone(&was_sent);
        let target = Target {
            project: destination.opening.folder.clone(),
            canvas: destination.canvas,
            cancel: asked.work.clone(),
            status: Arc::new(|_| {}),
            sent: Arc::new(move || sent.store(true, Ordering::Relaxed)),
        };
        let made = self.generators.make(&plan, &target).await;
        let failed = |message| NotGenerated {
            message,
            may_have_cost: was_sent.load(Ordering::Relaxed),
        };
        let made = match made {
            Ok(made) => made,
            Err(error) => return Ok(Err(failed(error.message))),
        };
        let (model, cost) = (made.model.clone(), made.cost);
        let turn = Some(asked.turn);
        let adopted = self
            .adopt(plan, made, destination.opening, None, turn)
            .await;
        let adopted = match adopted {
            Ok(adopted) => adopted,
            Err(problem) => {
                let message = format!("It was made but couldn't be added: {problem}");
                return Ok(Err(failed(message)));
            }
        };
        let arrived = Arrived {
            edit: adopted.edit.clone(),
            media: vec![adopted.media.clone()],
            ..Arrived::default()
        };
        let tools = self.tools.clone();
        tokio::task::spawn_blocking(move || adopted.make_poster(&tools));
        Ok(Ok(Generated {
            arrived,
            model,
            cost,
        }))
    }
}

/// "openai" for example.
fn name_of(provider: KeyProvider) -> String {
    let name = serde_json::to_value(provider).unwrap_or_default();
    name.as_str().unwrap_or_default().to_owned()
}
