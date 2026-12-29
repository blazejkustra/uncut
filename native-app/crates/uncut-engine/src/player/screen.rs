//! A window's layer, whatever its type of drawables.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use uncut_render::{Gpu, Presenter, RenderError};
use wgpu::{TextureFormat, TextureView};

use super::link::{Link, Task};
use crate::Pacer;

/// How long the main thread waits for a picture of the new size.
const RESIZE_LIMIT: Duration = Duration::from_millis(250);
/// After a resize the pictures go through a transaction for this long.
const RESIZING: Duration = Duration::from_millis(100);

/// Main thread's end of the viewer. Dropping it detaches the presenter.
pub struct Surface<P: Presenter> {
    number: u64,
    resizes: Sender<Resize<P::Drawable>>,
    link: Arc<Link>,
}

struct Resize<D> {
    size: (u32, u32),
    reply: Sender<D>,
}

/// Draws into a view of that format and size.
pub type Paint<'a> =
    dyn FnMut(&TextureView, TextureFormat, (u32, u32)) -> Result<(), RenderError> + 'a;

pub trait Screen: Send {
    fn number(&self) -> u64;
    fn format(&self) -> TextureFormat;
    /// False when no drawable came in time.
    fn show(&mut self, gpu: &Gpu, size: (u32, u32), paint: &mut Paint)
    -> Result<bool, RenderError>;
    /// Answers the newest resize.
    fn answer_resize(
        &mut self,
        gpu: &Gpu,
        paint: &mut Paint,
    ) -> Result<Option<Resized>, RenderError>;
}

pub struct Resized {
    pub size: (u32, u32),
    /// False when no drawable came in time, or nobody waited for it any more.
    pub is_shown: bool,
}

struct Attached<P: Presenter> {
    number: u64,
    presenter: P,
    resizes: Receiver<Resize<P::Drawable>>,
    resized: Option<Instant>,
}

pub fn attach<P: Presenter>(presenter: P, pacer: Box<dyn Pacer>, link: &Arc<Link>) -> Surface<P> {
    static NUMBERS: AtomicU64 = AtomicU64::new(1);
    let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
    let (resizes, asked) = unbounded();
    let screen = Attached {
        number,
        presenter,
        resizes: asked,
        resized: None,
    };
    link.send(Task::Attach(Box::new(screen), pacer));
    Surface {
        number,
        resizes,
        link: Arc::clone(link),
    }
}

impl<P: Presenter> Surface<P> {
    /// Called from `setFrameSize:`. The render thread composes at the new size and the caller
    /// presents the result in the transaction it is in. Blocks for at most 250 ms.
    pub fn resize(&self, size: (u32, u32)) -> Option<P::Drawable> {
        // Without room, so that the other side knows whether the picture was taken.
        let (reply, answer) = bounded(0);
        self.resizes.send(Resize { size, reply }).ok()?;
        self.link.wake();
        answer.recv_timeout(RESIZE_LIMIT).ok()
    }

    /// Draws again, after the window was hidden or the layer was lost.
    pub fn redraw(&self) {
        self.link.send(Task::Redraw);
    }
}

impl<P: Presenter> Drop for Surface<P> {
    fn drop(&mut self) {
        self.link.send(Task::Detach(self.number));
    }
}

impl<P: Presenter> Attached<P> {
    fn painted(
        &mut self,
        gpu: &Gpu,
        size: (u32, u32),
        paint: &mut Paint,
    ) -> Result<Option<P::Drawable>, RenderError> {
        let Some(drawable) = self.presenter.acquire(gpu, size) else {
            return Ok(None);
        };
        paint(self.presenter.view(&drawable), P::FORMAT, size)?;
        Ok(Some(drawable))
    }
}

impl<P: Presenter> Screen for Attached<P> {
    fn number(&self) -> u64 {
        self.number
    }

    fn format(&self) -> TextureFormat {
        P::FORMAT
    }

    fn show(
        &mut self,
        gpu: &Gpu,
        size: (u32, u32),
        paint: &mut Paint,
    ) -> Result<bool, RenderError> {
        let Some(drawable) = self.painted(gpu, size, paint)? else {
            return Ok(false);
        };
        let is_resizing = self.resized.is_some_and(|at| at.elapsed() < RESIZING);
        if is_resizing {
            self.presenter.present_in_transaction(gpu, drawable);
        } else {
            self.presenter.present(gpu, drawable);
        }
        Ok(true)
    }

    fn answer_resize(
        &mut self,
        gpu: &Gpu,
        paint: &mut Paint,
    ) -> Result<Option<Resized>, RenderError> {
        let Some(resize) = self.resizes.try_iter().last() else {
            return Ok(None);
        };
        self.resized = Some(Instant::now());
        let is_shown = match self.painted(gpu, resize.size, paint)? {
            Some(drawable) => {
                let drawable = self.presenter.ready_for_main(gpu, drawable);
                resize.reply.send(drawable).is_ok()
            }
            None => false,
        };
        Ok(Some(Resized {
            size: resize.size,
            is_shown,
        }))
    }
}
