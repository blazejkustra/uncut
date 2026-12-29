//! Simulators, emulators and phones, recorded through the user's own Argent.

mod again;
mod devices;
mod flows;
mod program;
mod recordings;
mod tools;

use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use uncut_protocol::{ARGENT_INSTALL, ARGENT_PLUGIN, BootedDevice, CaptureState, DeviceRecording};

pub(crate) use again::Again;
pub(crate) use devices::Prepare;
pub(crate) use program::find_argent;
pub(crate) use recordings::{DeviceTake, Length, MOST_SECONDS, Manner};
pub(crate) use tools::{ArgentTools, source_of};

use crate::plugins::Programs;
use program::Program;
use recordings::Recordings;

pub(crate) const MODULE: &str = ARGENT_PLUGIN;

/// Dropping it stops what still records.
pub(crate) struct Argent {
    program: Program,
    recordings: Recordings,
}

/// What a take is made of, and how.
pub(crate) struct Asked<'a> {
    pub device: &'a str,
    pub project: &'a Path,
    pub prepare: Prepare,
    pub manner: Manner,
}

impl Argent {
    pub fn new(programs: Arc<Programs>) -> Self {
        Self {
            program: Program::new(programs),
            recordings: Recordings::default(),
        }
    }

    pub async fn state(
        &self,
        project: Option<&Path>,
        recording: Vec<DeviceRecording>,
    ) -> Result<CaptureState, String> {
        let (installed, devices) = devices::list(&self.program).await?;
        Ok(CaptureState {
            installed: installed.is_there,
            version: installed.version,
            install: ARGENT_INSTALL.to_owned(),
            problem: installed.problem,
            devices,
            recording,
            flows: project.map(flows::names).unwrap_or_default(),
        })
    }

    pub async fn boot(&self, device: &str) -> Result<BootedDevice, String> {
        devices::boot(&self.program, device).await
    }

    pub async fn start(&self, asked: &Asked<'_>) -> Result<(), String> {
        let cancel = CancellationToken::new();
        let device = devices::recordable(&self.program, asked.device).await?;
        devices::prepare(&self.program, &device.id, &asked.prepare, &cancel).await?;
        let started = self.recordings.start(
            &self.program,
            &device,
            asked.project,
            &asked.manner,
            &cancel,
        );
        started.await
    }

    pub async fn stop(&self, device: &str) -> Result<DeviceTake, String> {
        self.recordings.stop(&self.program, device).await
    }

    /// Records for a time or for as long as a flow plays.
    pub async fn record(
        &self,
        asked: Asked<'_>,
        length: &Length,
        cancel: &CancellationToken,
    ) -> Result<DeviceTake, String> {
        let device = devices::recordable(&self.program, asked.device).await?;
        devices::prepare(&self.program, &device.id, &asked.prepare, cancel).await?;
        let recorded = self.recordings.record(
            &self.program,
            &device,
            asked.project,
            length,
            asked.manner,
            cancel,
        );
        recorded.await
    }
}

/// A saved flow, or a flow file of the project, with its place in the project.
pub(crate) fn flow(
    project: &Path,
    flow: &str,
    save_as: Option<&str>,
) -> Result<(Length, String), String> {
    let file = flows::find(project, flow)?;
    let kept = flows::keep(project, &file, save_as)?;
    Ok((Length::Flow(file), kept))
}

impl Drop for Argent {
    fn drop(&mut self) {
        self.recordings.stop_all(&self.program);
    }
}
