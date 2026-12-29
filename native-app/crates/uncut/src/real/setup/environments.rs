//! The servers this Mac knows, for the Environments page.

use uncut_server::remote::{
    Environment as Known, Environments as Kept, LOCAL, NOT_ENCRYPTED, Place, SshCommands,
};
use uncut_ui::environments::{Adding, Environment, EnvironmentOrder, Reach, SshSteps};
use uncut_ui::setup::Problem;

use super::Mac;

const PORT: u16 = 8790;

fn shown(known: Known, place: Option<&Place>, reach: Reach) -> Environment {
    let is_in_clear = place.is_some_and(|place| place.address.is_in_clear());
    Environment {
        id: known.id,
        name: known.name,
        address: known.url,
        warning: is_in_clear.then(|| NOT_ENCRYPTED.to_string()),
        reach,
    }
}

fn reach_of(place: Result<&Place, String>) -> Reach {
    match place.and_then(Place::test) {
        Ok(who) => Reach::Reachable(who),
        Err(why) => Reach::Unreachable(why),
    }
}

impl Mac {
    fn kept(&self) -> &Kept {
        &self.0.windows.environments
    }

    /// These may wait for the network and for the user, whom the Keychain asks.
    fn aside(&self, work: impl FnOnce(Self) + Send + 'static) {
        let mac = self.clone();
        self.0.runtime.spawn_blocking(move || work(mac));
    }

    pub(super) fn order_environment(&self, order: EnvironmentOrder) {
        match order {
            EnvironmentOrder::Add {
                name,
                address,
                token,
                anyway,
            } => {
                self.set_adding(Adding::Checking);
                self.aside(move |mac| {
                    let added = mac.add(&name, &address, &token.0, anyway);
                    mac.set_adding(added.err().unwrap_or(Adding::Added));
                });
            }
            EnvironmentOrder::StopAdding => self.set_adding(Adding::Nothing),
            EnvironmentOrder::Rename { id, name } => {
                let renamed = self.kept().rename(&id, &name);
                self.tell_change(renamed);
            }
            EnvironmentOrder::Remove(id) => {
                let removed = self.kept().remove(&id);
                if self.0.windows.in_use().as_ref() == Some(&id) {
                    self.0.windows.use_place(None);
                }
                self.tell_change(removed);
            }
            EnvironmentOrder::Use(id) => self.aside(move |mac| {
                let used = mac.use_one(id.as_deref());
                mac.tell_change(used);
            }),
            EnvironmentOrder::Check => self.check_environments(),
            EnvironmentOrder::ShowSsh(target) => {
                let commands = SshCommands::new(&target, PORT, PORT);
                let steps = commands.map(|it| SshSteps {
                    start: it.start,
                    tunnel: it.tunnel,
                    address: it.address,
                });
                self.change(|state| state.environments.ssh = Some(steps));
            }
        }
    }

    fn set_adding(&self, adding: Adding) {
        self.change(|state| state.environments.adding = adding);
    }

    fn add(&self, name: &str, address: &str, token: &str, anyway: bool) -> Result<(), Adding> {
        let refused = |can_add| move |why| Adding::Refused { why, can_add };
        let place = Kept::read_place(address, token).map_err(refused(false))?;
        let reach = match place.test() {
            Ok(who) => Reach::Reachable(who),
            Err(why) if anyway => Reach::Unreachable(why),
            Err(why) => return Err(refused(true)(why)),
        };
        let added = self.kept().add(name, &place).map_err(refused(false))?;
        let added = shown(added, Some(&place), reach);
        self.change(|state| state.environments.known.push(added));
        Ok(())
    }

    fn use_one(&self, id: Option<&str>) -> Result<(), String> {
        let place = match id {
            Some(id) => {
                let known = self.kept().all().into_iter().find(|it| it.id == id);
                let place = self.kept().place(id)?;
                known.map(|known| (known, place))
            }
            None => None,
        };
        self.kept().set_active(id.unwrap_or(LOCAL))?;
        self.0.windows.use_place(place);
        self.look_again();
        Ok(())
    }

    fn tell_change(&self, changed: Result<(), String>) {
        let known = self.kept().all();
        let in_use = self.0.windows.in_use();
        self.change(|state| {
            state.problem = changed.err().map(Problem::new);
            let environments = &mut state.environments;
            environments.in_use = in_use;
            environments
                .known
                .retain(|it| known.iter().any(|known| known.id == it.id));
            for shown in &mut environments.known {
                if let Some(known) = known.iter().find(|known| known.id == shown.id) {
                    shown.name.clone_from(&known.name);
                }
            }
        });
    }

    /// As they are in the list. Whether they answer is asked when somebody looks.
    pub(super) fn read_environments(&self) {
        let known = self.kept().all().into_iter();
        let known = known.map(|known| shown(known, None, Reach::Unknown));
        let known: Vec<_> = known.collect();
        let in_use = self.0.windows.in_use();
        self.change(|state| {
            state.environments.known = known;
            state.environments.in_use = in_use;
        });
    }

    fn check_environments(&self) {
        self.change(|state| {
            for shown in &mut state.environments.known {
                shown.reach = Reach::Checking;
            }
        });
        for known in self.kept().all() {
            self.aside(move |mac| {
                let place = mac.kept().place(&known.id);
                let reach = reach_of(place.as_ref().map_err(Clone::clone));
                let looked = shown(known, place.as_ref().ok(), reach);
                mac.change(|state| {
                    let mut all = state.environments.known.iter_mut();
                    if let Some(shown) = all.find(|it| it.id == looked.id) {
                        *shown = looked;
                    }
                });
            });
        }
    }
}
