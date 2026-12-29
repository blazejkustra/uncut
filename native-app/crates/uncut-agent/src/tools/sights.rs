//! What the ops that follow somebody or something need to be seen in the footage, before they are
//! planned where the project is edited.

use serde_json::Value;
use uncut_core::plan::agent::{expand_ops, expand_subjects};
use uncut_core::plan::{Desk, Look, Sighted, ToSee};
use uncut_model::Op;

use super::Call;
use crate::hosts::{Edit, Kit};

#[derive(Debug, Default)]
pub(super) struct Sights(Vec<(Look, Sighted)>);

impl Sights {
    /// Waits until everything was looked at.
    pub async fn gather(call: &Call, ops: &[Value], kit: &Kit) -> Result<Self, String> {
        let mut asked = Vec::new();
        let mut note = |desk: &Desk, look: &Look| {
            asked.push((look.clone(), desk.to_see(look)?));
            Ok(Vec::new())
        };
        let project = &call.view.project;
        let prepare = |ops: &[Value]| Ok(expand_ops(project, ops, &kit.looks)?.ops);
        // What else is wrong with the ops is told where they are planned.
        let noted = expand_subjects(project, ops, prepare, &mut note);
        if asked.is_empty() {
            return Ok(Self::default());
        }
        noted?;
        let mut seen = Vec::with_capacity(asked.len());
        for (look, to_see) in asked {
            seen.push((look, see(call, to_see).await?));
        }
        Ok(Self(seen))
    }

    pub fn plan(
        &self,
        desk: &Desk,
        look: &Look,
        notes: &mut Vec<String>,
    ) -> Result<Vec<Op>, String> {
        let seen = self.0.iter().find(|(asked, _)| asked == look);
        let Some((_, sighted)) = seen else {
            desk.to_see(look)?;
            return Err("the project changed meanwhile. Send the edit again.".into());
        };
        let planned = desk.plan_seen(look, sighted)?;
        notes.extend(planned.note);
        if let Look::LineUp { items, .. } = look {
            let after = Desk::new(desk.draft(&planned.plan.ops)?);
            notes.extend(after.heard_with_pieces(items));
        }
        Ok(planned.plan.ops)
    }
}

async fn see(call: &Call, to_see: ToSee) -> Result<Sighted, String> {
    let Some(analyzer) = &call.caller.hosts().analyzer else {
        return Err("Nothing here can look at footage.".into());
    };
    let seen = analyzer.see(Edit::of(&call.view), to_see).await;
    seen.map_err(|refusal| refusal.message)
}
