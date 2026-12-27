//! The downloads from links that the server does for the open project.

use std::sync::Arc;

use gpui::{Context, Entity, Window};
use tokio::sync::mpsc;
use uncut_protocol::{
    Client, LinkAt, LinkCancel, LinkJob, LinkJobs, LinkPhase, Nothing, Subscription, call,
    subscribe,
};

use crate::parts::{Popups, Toast};
use crate::session::Session;

pub struct Links {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    jobs: Vec<LinkJob>,
    /// The download that a dialog shows, which says itself how it ends.
    pub watched: Option<String>,
    _updates: Subscription,
}

pub fn is_active(job: &LinkJob) -> bool {
    matches!(job.phase, LinkPhase::Running | LinkPhase::Importing)
}

/// What a download is called until its title is known.
pub fn title_of(job: &LinkJob) -> &str {
    let name = job.name.as_ref().or(job.title.as_ref());
    name.unwrap_or(&job.url)
}

fn outcome(job: &LinkJob) -> Option<Toast> {
    let toast = match job.phase {
        LinkPhase::Done => Some(Toast::new(format!("{} is in this project", title_of(job)))),
        LinkPhase::Failed => {
            let why = job.error.as_deref().unwrap_or("Try again.");
            Some(Toast::error(format!(
                "{} wasn't imported. {why}",
                title_of(job)
            )))
        }
        _ => None,
    };
    toast.map(|it| it.of(&job.project_dir).about(job.url.clone()))
}

impl Links {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<LinkJobs>(&client, Nothing {}, move |jobs| {
            send.send(jobs).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(jobs)) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| this.take(jobs, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            client,
            session: session.clone(),
            jobs: Vec::new(),
            watched: None,
            _updates: updates,
        }
    }

    fn take(&mut self, jobs: Vec<LinkJob>, window: &mut Window, cx: &mut Context<Self>) {
        for job in jobs.iter().filter(|job| is_active(job)) {
            Popups::settle(&job.url, window, cx);
        }
        for job in &jobs {
            let was_active = self.jobs.iter().any(|it| it.id == job.id && is_active(it));
            let is_watched = self.watched.as_ref() == Some(&job.id);
            let tells = was_active && (!is_watched || job.phase == LinkPhase::Done);
            if let Some(toast) = outcome(job).filter(|_| tells) {
                Popups::toast(toast, window, cx);
            }
        }
        self.jobs = jobs;
        cx.notify();
    }

    pub fn job(&self, id: &str) -> Option<&LinkJob> {
        self.jobs.iter().find(|job| job.id == id)
    }

    /// Those that go on for the open project.
    pub fn active(&self, cx: &gpui::App) -> Vec<LinkJob> {
        let open = self.session.read(cx).open();
        let dir = open.map(|open| &open.snapshot.dir);
        let jobs = self.jobs.iter().filter(|job| is_active(job));
        jobs.filter(|job| Some(&job.project_dir) == dir)
            .cloned()
            .collect()
    }

    pub fn cancel(&self, job_id: String, window: &Window, cx: &mut Context<Self>) {
        let answer = call::<LinkCancel>(&self.client, LinkAt { job_id });
        cx.spawn_in(window, async move |this, cx| {
            if let Err(refusal) = answer.await {
                this.update_in(cx, |_, window, cx| {
                    Popups::toast(Toast::error(refusal.message), window, cx);
                })
                .ok();
            }
        })
        .detach();
    }
}
