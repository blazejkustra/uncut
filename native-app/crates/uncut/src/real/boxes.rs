//! Where the parts of a graphic are in the picture, from its script.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use uncut_engine::{Inspector, NodeBox};
use uncut_model::{Item, Project};
use uncut_server::Footage;
use uncut_ui::host::Measure;

struct Ask {
    project: Arc<Project>,
    item: Arc<Item>,
    local: f64,
    answer: Sender<Vec<NodeBox>>,
}

/// Asks the thread that runs the scripts, which ends with this.
struct Boxes(Sender<Ask>);

impl Measure for Boxes {
    fn boxes(&mut self, project: &Arc<Project>, item: &Arc<Item>, local: f64) -> Vec<NodeBox> {
        let (answer, found) = mpsc::channel();
        let ask = Ask {
            project: project.clone(),
            item: item.clone(),
            local,
            answer,
        };
        let is_asked = self.0.send(ask).is_ok();
        let found = is_asked.then(|| found.recv().ok()).flatten();
        found.unwrap_or_default()
    }
}

/// Scripts stay on the thread that loaded them.
pub fn open(footage: &Footage) -> Option<Box<dyn Measure>> {
    let (ask, asked) = mpsc::channel();
    let footage = footage.clone();
    thread::Builder::new()
        .name("boxes".to_string())
        .spawn(move || measure(Inspector::new(Arc::new(footage)), &asked))
        .ok()?;
    Some(Box::new(Boxes(ask)))
}

fn measure(mut inspector: Inspector, asked: &Receiver<Ask>) {
    for ask in asked {
        let boxes = inspector.boxes(&ask.project, &ask.item, ask.local);
        let boxes = boxes.inspect_err(|error| tracing::debug!("no boxes: {error}"));
        ask.answer.send(boxes.unwrap_or_default()).ok();
    }
}
