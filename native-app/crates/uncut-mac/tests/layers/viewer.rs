//! The player's picture as Core Animation draws it, while its view gets other sizes.

use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::CATransaction;
use serde_json::json;
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_engine::test_support::{News, Shelf};
use uncut_engine::{Platform, Player, Program, View, timer_pacer};
use uncut_mac::viewer::{Paced, VideoView};
use uncut_mac::window::Composer;
use uncut_media::test_support::tools;
use uncut_model::{JsonField, Project};

use crate::windows::open_window;

const WINDOW: (f64, f64) = (800.0, 600.0);
const SIZES: [(f64, f64); 4] = [
    (300.0, 600.0),
    (800.0, 600.0),
    (500.0, 200.0),
    (640.0, 360.0),
];
const INSET: f64 = 14.0;
/// What GPUI still does in a frame after the player heard of the new size.
const REST_OF_THE_FRAME: Duration = Duration::from_micros(500);
/// Longer than the player takes for one resize what comes soon after another.
const A_WHILE: Duration = Duration::from_millis(130);

pub fn check(main: MainThreadMarker) {
    let mut wrong = Vec::new();
    for scale in [1.0, 2.0] {
        let stage = Stage::open(main, scale);
        for round in 0..24 {
            let size = SIZES[round % SIZES.len()];
            stage.resize(size);
            let mut look = |when: &str| {
                let (seen, asked) = (stage.picture(), fitted(size, 1.0));
                if !is_near(seen, asked) {
                    wrong.push(format!(
                        "{size:?} at scale {scale}, round {round}, {when}: {seen:?}, not {asked:?}"
                    ));
                }
            };
            look("in the same frame");
            sleep(A_WHILE);
            look("at rest");
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A film of 1080 x 1920 in a view of that size, in pixels.
fn fitted((width, height): (f64, f64), scale: f64) -> Rect {
    let across = (width - 2.0 * INSET) / 1080.0;
    let factor = across.min((height - 2.0 * INSET) / 1920.0) * scale;
    let (w, h) = ((1080.0 * factor).round(), (1920.0 * factor).round());
    Rect {
        x: ((width * scale - w) / 2.0).round(),
        y: ((height * scale - h) / 2.0).round(),
        w,
        h,
    }
}

fn is_near(seen: Option<Rect>, asked: Rect) -> bool {
    let near = |one: f64, other: f64| (one - other).abs() <= 1.5;
    seen.is_some_and(|seen| {
        near(seen.x, asked.x)
            && near(seen.y, asked.y)
            && near(seen.w, asked.w)
            && near(seen.h, asked.h)
    })
}

/// A red film in a view that lies in a container, as GPUI attaches it.
struct Stage {
    composer: Composer,
    window: Retained<NSWindow>,
    container: Retained<NSView>,
    video: VideoView,
    player: Player,
    scale: f64,
}

impl Stage {
    fn open(main: MainThreadMarker, scale: f64) -> Self {
        let window = open_window(main, WINDOW);
        let container = NSView::new(main);
        container.setClipsToBounds(true);
        let video = VideoView::open(scale).expect("a view");
        // SAFETY: the view lives as long as `video`, on the main thread.
        let view: &NSView = unsafe { video.as_ptr().cast().as_ref() };
        container.addSubview(view);
        window.contentView().expect("a view").addSubview(&container);
        view.layer().expect("a layer").setContentsScale(scale);
        let platform = Platform {
            sound: None,
            ..uncut_mac::platform(tools()).expect("a GPU")
        };
        let events = News::default().teller();
        let player = Player::start(platform, Shelf::of_the_media_set() as _, events);
        let player = player.expect("a player");
        player.show(Program::Timeline(red_film()));
        player.last_picture().expect("the film");
        video.attach(&player, Box::new(Paced(timer_pacer(60.0))));
        Self {
            composer: Composer::new().expect("a GPU"),
            window,
            container,
            video,
            player,
            scale,
        }
    }

    fn resize(&self, size: (f64, f64)) {
        let pixels = |points: f64| (points * self.scale) as u32;
        self.player.set_view(View {
            layer: (pixels(size.0), pixels(size.1)),
            picture: fitted(size, self.scale),
            letterbox: [0.0, 0.0, 1.0, 1.0],
        });
        sleep(REST_OF_THE_FRAME);
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(size.0, size.1));
        self.container.setFrame(frame);
        self.video.set_frame(frame);
        CATransaction::flush();
    }

    /// Where the film shows, from the upper left corner of its view.
    fn picture(&self) -> Option<Rect> {
        let pixels = self.composer.compose(&self.window, 1.0).expect("a picture");
        let is_film = |[red, _, blue, _]: &[u8; 4]| *red > 120 && *blue < 120;
        let top = WINDOW.1 - self.container.frame().size.height;
        let rows = pixels.rows.iter().enumerate();
        let rows = rows.filter(|(_, row)| row.iter().any(is_film));
        let rows: Vec<_> = rows.collect();
        let ((first, row), (last, _)) = (rows.first()?, rows.last()?);
        let left = row.iter().position(is_film)?;
        let right = row.iter().rposition(is_film)?;
        Some(Rect {
            x: left as f64,
            y: *first as f64 - top,
            w: (right + 1 - left) as f64,
            h: (last + 1 - first) as f64,
        })
    }
}

fn red_film() -> Arc<Timeline> {
    let project = json!({
        "format": "uncut/0", "name": "Red", "media": [],
        "canvas": { "width": 1080, "height": 1920, "fps": 30, "background": "#ff0000" },
        "tracks": [{ "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [] }],
    });
    let project = Project::from_value(project).expect("a project");
    Arc::new(Timeline::new(&Arc::new(project)))
}
