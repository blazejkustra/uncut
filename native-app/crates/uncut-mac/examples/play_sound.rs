//! Plays files on this Mac's sound output, one track each, and shows how the clock goes on through
//! seeks and a pause. Muted, unless `--aloud` comes first.
//! `cargo run --release -p uncut-mac --example play_sound -- [--aloud] <file>...`

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use crossbeam_channel::{Receiver, unbounded};
    use uncut_audio::{AudioDevice, HostTime, LiveMix, MakeDevice, OpenSound, RATE, SoundEvent};
    use uncut_core::Timeline;
    use uncut_mac::sound::SystemOutput;
    use uncut_media::tools::Tools;
    use uncut_media::{MediaAddress, MediaFile};
    use uncut_model::Project;

    const SEEKS: [f64; 4] = [0.0, 3.0, 1.0, 4.5];
    const PLAYED: Duration = Duration::from_millis(1500);

    pub fn main() {
        let mut arguments: Vec<_> = std::env::args().skip(1).collect();
        let is_muted = arguments.first().is_none_or(|first| first != "--aloud");
        if !is_muted {
            arguments.remove(0);
        }
        let files: Vec<_> = arguments.iter().map(PathBuf::from).collect();
        let (send, events) = unbounded();
        let note = Arc::new(move |event| send.send(event).unwrap_or(()));
        let live = LiveMix::new(open(files.clone()), Some(output(is_muted)), note);
        live.show(timeline(files.len()), Arc::default());
        for seconds in SEEKS {
            play_from(&live, &events, seconds);
        }
        live.pause();
        let is_silent = live.clock().heard(HostTime::now()).is_none();
        println!("paused, and nothing is heard any more: {is_silent}");
    }

    fn output(is_muted: bool) -> MakeDevice {
        Arc::new(move || {
            let output = if is_muted {
                SystemOutput::muted()
            } else {
                SystemOutput::default()
            };
            Ok(Box::new(output) as Box<dyn AudioDevice>)
        })
    }

    fn play_from(live: &LiveMix, events: &Receiver<SoundEvent>, seconds: f64) {
        let sample = (seconds * f64::from(RATE)) as u64;
        let asked = Instant::now();
        live.cue(sample);
        live.roll();
        loop {
            match events.recv_timeout(Duration::from_secs(5)) {
                Ok(SoundEvent::Ready(ready)) if ready == sample => break,
                Ok(event) => println!("{event:?}"),
                Err(_) => return println!("nothing was ready within 5 s"),
            }
        }
        let ready = asked.elapsed();
        while live.clock().heard(HostTime::now()).is_none() {
            sleep(Duration::from_micros(200));
        }
        let heard = asked.elapsed();
        let begin = (Instant::now(), now(live));
        sleep(PLAYED);
        let drift = now(live) - begin.1 - begin.0.elapsed().as_secs_f64();
        let peak = live.levels().map_or(0.0, |levels| levels.master.peak[0]);
        println!(
            "from {seconds} s: ready in {ready:.1?}, heard after {heard:.1?}, delay {:.1} ms, {:.3} ms off the host's clock after 1.5 s, peak {peak:.2}",
            live.clock().delay() * 1e3,
            drift * 1e3,
        );
    }

    fn now(live: &LiveMix) -> f64 {
        let heard = live.clock().heard(HostTime::now());
        heard.map_or(f64::NAN, |heard| heard.sample / f64::from(RATE))
    }

    fn open(files: Vec<PathBuf>) -> OpenSound {
        let tools = Tools::from_environment();
        Arc::new(move |id, _| {
            let file = &files[id.parse::<usize>().unwrap_or(0)];
            MediaFile::open(&MediaAddress::File(file.clone()), &tools)?.sound()
        })
    }

    fn timeline(count: usize) -> Arc<Timeline> {
        let join = |part: fn(usize) -> String| (0..count).map(part).collect::<Vec<_>>().join(",");
        let tracks = join(|k| {
            format!(
                r#"{{"id":"track-{k}","kind":"audio","name":"sound","items":[{{"id":"item-{k}","type":"audio","media":"{k}","in":0,"start":0,"duration":300}}]}}"#
            )
        });
        let media = join(|k| {
            format!(
                r#"{{"id":"{k}","name":"sound","path":"{k}","kind":"audio","probe":{{"frames":300,"hasAudio":true}}}}"#
            )
        });
        let text = format!(
            r#"{{"format":"uncut/0","name":"sounds","canvas":{{"width":1920,"height":1080,"fps":30}},"tracks":[{tracks}],"media":[{media}]}}"#
        );
        let project = Project::from_file_text(&text).expect("a project");
        Arc::new(Timeline::new(&Arc::new(project)))
    }
}
