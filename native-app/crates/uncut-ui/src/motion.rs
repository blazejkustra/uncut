//! Panels, sheets, toasts and pointers go to their place at once when the system asks for less
//! motion. The film keeps its own.

use gpui::App;
use tokio::sync::mpsc;

use crate::app::host_of_app;

pub fn install(cx: &mut App) {
    let (send, mut receive) = mpsc::unbounded_channel();
    host_of_app(cx).listen_for_reduced_motion(Box::new(move |is_reduced| {
        send.send(is_reduced).ok();
    }));
    if let Ok(is_reduced) = receive.try_recv() {
        cx.set_reduce_motion(is_reduced);
    }
    cx.spawn(async move |cx| {
        while let Some(is_reduced) = receive.recv().await {
            cx.update(|cx| cx.set_reduce_motion(is_reduced));
        }
    })
    .detach();
}
