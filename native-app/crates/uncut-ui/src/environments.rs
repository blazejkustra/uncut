//! The other computers that run the Uncut server, and which one new windows work on.

use gpui::App;

use crate::app;
use crate::routing;
use crate::setup::{Secret, SetupOrder, machine, order};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environments {
    pub known: Vec<Environment>,
    /// By its id. None is this Mac.
    pub in_use: Option<String>,
    pub adding: Adding,
    /// What someone types to reach a server over SSH, or what is wrong with the host.
    pub ssh: Option<Result<SshSteps, String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub address: String,
    /// Others on the network could read along.
    pub warning: Option<String>,
    pub reach: Reach,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reach {
    #[default]
    Unknown,
    Checking,
    /// Who answered.
    Reachable(String),
    Unreachable(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Adding {
    #[default]
    Nothing,
    Checking,
    /// It can be added all the same when only the connection failed.
    Refused {
        why: String,
        can_add: bool,
    },
    Added,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SshSteps {
    pub start: String,
    pub tunnel: String,
    pub address: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EnvironmentOrder {
    Add {
        name: String,
        /// Or the line that the server printed, which has the token too.
        address: String,
        token: Secret,
        /// Also when it doesn't answer now.
        anyway: bool,
    },
    /// The form was closed.
    StopAdding,
    Rename {
        id: String,
        name: String,
    },
    Remove(String),
    /// None is this Mac.
    Use(Option<String>),
    Check,
    ShowSsh(String),
}

pub fn use_environment(id: Option<String>, cx: &mut App) {
    order(SetupOrder::Environment(EnvironmentOrder::Use(id)), cx);
}

pub fn use_this_mac(cx: &mut App) {
    use_environment(None, cx);
}

/// Another environment gets a window of its own. Windows without a project make room for it, and
/// those with one stay where they are.
pub fn follow(cx: &mut App) {
    let mut in_use = None;
    cx.observe(&machine(cx), move |machine, cx| {
        let now = machine.read(cx).state().environments.in_use.clone();
        let before = in_use.replace(now.clone());
        if before.is_some_and(|before| before != now) {
            cx.defer(change_windows);
        }
    })
    .detach();
}

/// The app ends with its last window, so the new one comes first.
fn change_windows(cx: &mut App) {
    let empty = routing::empty_windows(cx);
    let close = move |cx: &mut App| {
        for window in empty {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
    };
    app::open_window_then(close, cx);
}
