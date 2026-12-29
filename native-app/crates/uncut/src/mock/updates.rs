//! A newer version that is only drawn.

use std::rc::Rc;

use uncut_ui::updates::{StartUpdates, TellUpdate, Update, Updater};

struct Drawn {
    version: Option<String>,
    tell: TellUpdate,
}

impl Updater for Drawn {
    fn check(&self) {
        (self.tell)(Update::Checking);
        let Some(version) = self.version.clone() else {
            (self.tell)(Update::None);
            return;
        };
        let part = 0.43;
        (self.tell)(Update::Downloading {
            version: version.clone(),
            part,
        });
        (self.tell)(Update::Ready { version });
    }

    fn install(&self) -> bool {
        (self.tell)(Update::Restarting);
        true
    }
}

pub fn updates(version: Option<String>) -> StartUpdates {
    Box::new(|tell| {
        let updater: Rc<dyn Updater> = Rc::new(Drawn { version, tell });
        Ok(updater)
    })
}
