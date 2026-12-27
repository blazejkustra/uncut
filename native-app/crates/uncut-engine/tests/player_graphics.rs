//! Graphics written as scripts while they play: they are drawn ahead by a thread of their own, and
//! whatever goes wrong in one never stops the rest.

mod common;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use common::{NUMBER, Studio, graphic, timeline};
use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_engine::test_support::{
    Clicks, News, NumberScreen, Reel, SIZE, Speaker, clip, number_of, shown_number, wait_until,
    whole_view,
};
use uncut_engine::{Grabber, Platform, Player, Program, Surface, timer_pacer};
use uncut_media::test_support::tools;

struct Stage {
    studio: Studio,
    player: Player,
    news: News,
    reel: Reel,
    _surface: Surface<NumberScreen>,
}

fn platform() -> Platform {
    Platform {
        sound: Some(Speaker::maker(0.12, &Clicks::default())),
        ..Platform::portable(tools()).expect("a GPU")
    }
}

impl Stage {
    fn new() -> Self {
        let (studio, news, reel) = (Studio::new(), News::default(), Reel::default());
        let library = Arc::clone(&studio.shelf) as _;
        let player = Player::start(platform(), library, news.teller()).expect("a player");
        let (pacer, screen) = reel.watch(timer_pacer(60.0), SIZE);
        let surface = player.attach(screen, Box::new(pacer));
        player.set_view(whole_view());
        Self {
            studio,
            player,
            news,
            reel,
            _surface: surface,
        }
    }

    fn show(&self, timeline: &Arc<Timeline>) {
        self.player.show(Program::Timeline(Arc::clone(timeline)));
    }

    fn number_at(&self, frame: f64) -> u32 {
        self.player.seek(frame);
        shown_number(&self.player)
    }

    fn play_through(&self, from: f64) {
        self.player.seek(from);
        self.player.last_picture();
        self.reel.clear();
        self.player.play(1.0);
        wait_until("at the end", || {
            let position = self.player.position();
            position.rate == 0.0 && !position.waiting
        });
    }
}

fn film(frames: u32) -> [Value; 1] {
    [clip("film", "h264-bframes.mp4", 0, frames, json!({}))]
}

fn number(start: u32, duration: u32, more: u32) -> Value {
    let more = json!({ "props": { "more": more } });
    graphic("number", "number.js", start, duration, more)
}

#[test]
fn every_frame_of_a_graphic_shows_in_order() {
    let stage = Stage::new();
    stage.show(&timeline(&film(60), &[number(0, 60, 1000)]));
    assert_eq!(stage.number_at(20.0), 1020);
    assert_eq!(stage.number_at(40.0), 1040);
    stage.reel.clear();
    stage.play_through(0.0);
    let numbers = stage.reel.numbers();
    let expected: Vec<u32> = (1000..1060).collect();
    let shown = expected.iter().filter(|number| numbers.contains(number));
    assert!(shown.count() >= 55, "{numbers:?}");
    let is_ordered = numbers
        .windows(2)
        .all(|two| two[0] <= two[1] || two[0] == 1020);
    assert!(is_ordered, "{numbers:?}");
    assert!(stage.news.troubles().is_empty());
}

#[test]
fn a_graphic_shows_from_its_first_frame_on() {
    let stage = Stage::new();
    stage.show(&timeline(&film(60), &[number(30, 20, 1000)]));
    stage.play_through(0.0);
    let numbers = stage.reel.numbers();
    let beneath = numbers.iter().filter(|number| (30..50).contains(*number));
    assert_eq!(beneath.count(), 0, "{numbers:?}");
    assert!(
        numbers.contains(&1000) || numbers.contains(&1001),
        "{numbers:?}"
    );
    assert!(numbers.contains(&55), "{numbers:?}");
}

#[test]
fn a_graphic_that_fails_keeps_its_last_picture_and_playback_goes_on() {
    let stage = Stage::new();
    let failing = "=> { if (frame >= 20 && frame < 40) throw new Error('no such frame'); return cells(frame + props.more, width); }";
    let broken = NUMBER.replace("=> cells(frame + props.more, width)", failing);
    stage.studio.write("broken.js", &broken);
    let item = graphic(
        "bad",
        "broken.js",
        0,
        60,
        json!({ "props": { "more": 1000 } }),
    );
    stage.show(&timeline(&film(60), &[item]));
    stage.play_through(0.0);
    let numbers = stage.reel.numbers();
    assert!(
        numbers.contains(&1019) && numbers.contains(&1050),
        "{numbers:?}"
    );
    assert!(numbers.iter().all(|number| *number >= 1000), "{numbers:?}");
    let troubles = stage.news.troubles();
    assert_eq!(troubles.len(), 1, "{troubles:?}");
    assert!(
        troubles[0].starts_with("bad: graphics/broken.js: no such frame"),
        "{troubles:?}"
    );
}

#[test]
fn a_graphic_that_hangs_doesnt_hold_up_the_others_nor_playback() {
    let stage = Stage::new();
    let hanging = "export default (t) => { while (t > 0.5) {} return []; };";
    stage.studio.write("hanging.js", hanging);
    let over = [
        graphic("bad", "hanging.js", 0, 90, json!({})),
        number(0, 90, 1000),
    ];
    stage.show(&timeline(&film(90), &over));
    stage.play_through(0.0);
    let numbers = stage.reel.numbers();
    let late = numbers.iter().filter(|number| **number >= 1020).count();
    assert!(late >= 20, "{numbers:?}");
    assert!(numbers.iter().all(|number| *number >= 1000), "{numbers:?}");
    let troubles = stage.news.troubles();
    assert!(
        troubles
            .iter()
            .any(|told| told.contains("took longer than 250 ms")),
        "{troubles:?}"
    );
    assert_eq!(stage.number_at(80.0), 1080);
}

#[test]
fn a_script_that_changes_on_disk_is_drawn_again() {
    let stage = Stage::new();
    stage.show(&timeline(&film(30), &[number(0, 30, 1000)]));
    assert_eq!(stage.number_at(12.0), 1012);
    stage
        .studio
        .write("number.js", &NUMBER.replace("frame +", "50 + frame +"));
    wait_until("drawn again", || stage.reel.numbers().last() == Some(&1062));
    assert_eq!(shown_number(&stage.player), 1062);
    std::fs::remove_file(stage.studio.graphics().join("number.js")).expect("it can go");
    wait_until("gone", || stage.reel.numbers().last() == Some(&12));
    let troubles = stage.news.troubles();
    assert!(troubles[0].contains("graphics/number.js"), "{troubles:?}");
}

#[test]
fn media_in_a_graphic_are_exact_when_it_stands_and_follow_when_it_plays() {
    let stage = Stage::new();
    let script = "import { footage } from 'uncut';
        export default (t, { width, height }) =>
            footage({ media: 'h264-one-gop.mp4', time: 1 + t, x: 0, y: 0, w: width, h: height });";
    stage.studio.write("screen.js", script);
    stage.show(&timeline(
        &film(60),
        &[graphic("screen", "screen.js", 0, 60, json!({}))],
    ));
    for frame in [40, 3, 59, 25] {
        assert_eq!(stage.number_at(f64::from(frame)), 30 + frame);
    }
    stage.reel.clear();
    stage.play_through(0.0);
    let numbers = stage.reel.numbers();
    let followed = (30..90).filter(|number| numbers.contains(number)).count();
    assert!(followed >= 45, "{numbers:?}");
}

#[test]
fn the_preview_is_the_picture_of_an_export() {
    let stage = Stage::new();
    let scene = "import { rect, text, component, ellipse } from 'uncut';
        export default (t, { width }) => [
            ellipse({ x: 300 + t * 40, y: 180, w: 120, h: 120, fill: '#ff8800' }),
            text({ text: 'Same everywhere', x: 40, y: 80, w: width, size: 48, color: '#fff' }),
            component({ type: 'lower-third', props: { title: 'Name' }, x: 20, y: 240, w: 300 }),
        ];";
    stage.studio.write("scene.js", scene);
    let frame = json!({
        "id": "frame", "type": "component", "component": "component.image-frame",
        "start": 0, "duration": 60, "props": { "image": { "media": "still.png" } },
        "transform": { "x": 400, "y": 40, "w": 200, "h": 120 },
    });
    let over = [graphic("scene", "scene.js", 0, 60, json!({})), frame];
    let timeline = timeline(&film(60), &over);
    stage.show(&timeline);
    stage.player.seek(33.0);
    let shown = stage.player.last_picture().expect("a picture");
    let library = Arc::clone(&stage.studio.shelf) as _;
    let mut grabber = Grabber::new(platform(), library).expect("a grabber");
    let grabbed = grabber.grab(&timeline, 33.0, SIZE).expect("a picture");
    assert!(shown.rgba == grabbed.rgba);
    assert_eq!(number_of(&shown), 33);
    assert!(
        stage.news.troubles().is_empty(),
        "{:?}",
        stage.news.troubles()
    );
}

#[test]
fn an_edit_that_breaks_a_graphic_keeps_its_last_picture() {
    let stage = Stage::new();
    let failing = "=> { if (props.more === 2000) throw new Error('no such number'); return cells(frame + props.more, width); }";
    let picky = NUMBER.replace("=> cells(frame + props.more, width)", failing);
    stage.studio.write("number.js", &picky);
    stage.show(&timeline(&film(60), &[number(0, 60, 1000)]));
    assert_eq!(stage.number_at(12.0), 1012);
    stage.show(&timeline(&film(60), &[number(0, 60, 2000)]));
    wait_until("told", || !stage.news.troubles().is_empty());
    assert_eq!(shown_number(&stage.player), 1012);
}

#[test]
fn an_edit_of_something_else_keeps_a_graphic_on_screen() {
    let stage = Stage::new();
    stage.show(&timeline(&film(60), &[number(0, 60, 1000)]));
    assert_eq!(stage.number_at(12.0), 1012);
    stage.reel.clear();
    for length in [61, 62, 63] {
        stage.show(&timeline(&film(length), &[number(0, 60, 1000)]));
        thread::sleep(Duration::from_millis(100));
    }
    let numbers = stage.reel.numbers();
    assert!(numbers.iter().all(|number| *number == 1012), "{numbers:?}");
    stage.show(&timeline(&film(60), &[number(0, 60, 2000)]));
    assert_eq!(shown_number(&stage.player), 2012);
}
