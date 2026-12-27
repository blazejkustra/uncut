//! What the player's tests are made of: a library of plain files, a screen that reads the number of
//! every picture, a speaker that notes the clicks it plays, and how far the two are apart.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use serde_json::{Value, json};
use uncut_audio::{
    AudioClock, AudioDevice, AudioError, DeviceEvent, HostTime, MakeDevice, Playout, RATE,
};
use uncut_core::clip_box::Rect;
use uncut_core::effects::Cutout;
use uncut_core::source::ReversedRange;
use uncut_core::{Envelope, Timeline};
use uncut_media::{Matte, MediaAddress, test_support};
use uncut_model::{Id, JsonField, Project};
use uncut_render::{Gpu, Picture, Presenter};
use wgpu::{TextureFormat, TextureView};

use crate::{MediaLibrary, Pacer, Player, PlayerEvent, TellPlayer, Tick, View};

/// Pictures of the test media, and of the canvas that shows them.
pub const SIZE: (u32, u32) = (640, 360);
/// A click film clicks this often, in seconds.
pub const CLICK_EVERY: f64 = 0.5;
/// The first time, away from the places playback starts at, where the sound fades in.
const FIRST_CLICK: f64 = 0.25;
const CELLS: u32 = 16;

#[derive(Clone, Default)]
pub struct Entry {
    pub original: Option<PathBuf>,
    pub proxy: Option<PathBuf>,
    pub reversed: Option<PathBuf>,
}

/// Files by the id of their media. May change while something plays.
#[derive(Default)]
pub struct Shelf {
    entries: Mutex<HashMap<Id, Entry>>,
    levels: Mutex<HashMap<Id, Arc<Envelope>>>,
    graphics: Mutex<Option<PathBuf>>,
}

impl Shelf {
    /// The videos of the media set, each under its file name.
    pub fn of_the_media_set() -> Arc<Self> {
        let folder = test_support::media_set();
        let shelf = Self::default();
        for name in test_support::VIDEOS {
            shelf.put_file(name, folder.join(name));
        }
        Arc::new(shelf)
    }

    pub fn put_file(&self, media: &str, path: PathBuf) {
        let entry = Entry {
            original: Some(path),
            ..Entry::default()
        };
        self.put(media, entry);
    }

    pub fn put(&self, media: &str, entry: Entry) {
        locked(&self.entries).insert(media.to_owned(), entry);
    }

    pub fn put_levels(&self, media: &str, levels: Envelope) {
        locked(&self.levels).insert(media.to_owned(), Arc::new(levels));
    }

    /// The folder with the scripts of the graphics.
    pub fn put_graphics(&self, folder: PathBuf) {
        *locked(&self.graphics) = Some(folder);
    }

    fn find(&self, media: &Id, of: impl Fn(&Entry) -> &Option<PathBuf>) -> Option<MediaAddress> {
        let shelf = locked(&self.entries);
        of(shelf.get(media)?).clone().map(MediaAddress::File)
    }
}

impl MediaLibrary for Shelf {
    fn original(&self, media: &Id) -> Option<MediaAddress> {
        self.find(media, |entry| &entry.original)
    }

    fn proxy(&self, media: &Id) -> Option<MediaAddress> {
        self.find(media, |entry| &entry.proxy)
    }

    fn reversed(&self, media: &Id, _: ReversedRange) -> Option<MediaAddress> {
        self.find(media, |entry| &entry.reversed)
    }

    fn matte(&self, _: &Id, _: &Cutout, _: f64) -> Option<Arc<Matte>> {
        None
    }

    fn faces(&self, _: &Id, _: f64) -> Option<Vec<(u32, Rect)>> {
        None
    }

    fn envelope(&self, media: &Id) -> Option<Arc<Envelope>> {
        locked(&self.levels).get(media).cloned()
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        let folder = locked(&self.graphics).clone();
        folder.map(|folder| folder.join(name))
    }

    fn brand_fonts(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// A clip of the main track. `more` adds fields or replaces them.
pub fn clip(id: &str, media: &str, from: u32, duration: u32, more: Value) -> Value {
    let mut clip =
        json!({ "id": id, "type": "clip", "media": media, "in": from, "duration": duration });
    let fields = clip.as_object_mut().expect("an object");
    fields.extend(more.as_object().cloned().unwrap_or_default());
    clip
}

/// A project with one main track, as large as the test media.
pub fn film(fps: f64, clips: &[Value]) -> Arc<Timeline> {
    let mut names: Vec<&str> = clips
        .iter()
        .filter_map(|clip| clip["media"].as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    let media: Vec<_> = names
        .iter()
        .map(|name| {
            json!({
                "id": name, "kind": "video", "name": name, "path": name,
                "probe": {
                    "frames": 1_000_000, "width": SIZE.0, "height": SIZE.1, "hasAudio": true,
                },
            })
        })
        .collect();
    let project = json!({
        "format": "uncut/0",
        "name": "Film",
        "canvas": { "width": SIZE.0, "height": SIZE.1, "fps": fps },
        "media": media,
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips },
        ],
    });
    let project = Project::from_value(project).expect("a project");
    Arc::new(Timeline::new(&Arc::new(project)))
}

/// A film whose frames carry their numbers as those of the media set do, and that clicks every half
/// second.
pub fn make_click_film(path: PathBuf, rate: f64, seconds: f64) -> PathBuf {
    let bit = format!("mod(floor(N/pow(2,floor(X*{CELLS}/W))),2)");
    let numbers = format!(
        "color=black:size=160x90:rate={rate}:duration={seconds},format=gray,geq=lum='16+219*{bit}',\
         scale={}x{}:flags=neighbor,format=yuv420p",
        SIZE.0, SIZE.1
    );
    let clicks = format!(
        "aevalsrc='0.5*lt(mod(t+{FIRST_CLICK}+0.000001,{CLICK_EVERY}),0.0005)':c=mono:s=48000:d={seconds}"
    );
    let made = Command::new(test_support::tools().ffmpeg().expect("ffmpeg"))
        .args([
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-threads",
            "2",
            "-filter_threads",
            "2",
        ])
        .args(["-f", "lavfi", "-i", &numbers, "-f", "lavfi", "-i", &clicks])
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-g",
            "60",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&path)
        .output()
        .expect("ffmpeg runs");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    path
}

/// The canvas fills a layer of the test media's size.
pub fn whole_view() -> View {
    View {
        layer: SIZE,
        picture: Rect {
            x: 0.0,
            y: 0.0,
            w: f64::from(SIZE.0),
            h: f64::from(SIZE.1),
        },
        letterbox: [0.0, 0.0, 0.0, 1.0],
    }
}

/// The number the cells along the top edge of a picture stand for.
pub fn number_of(picture: &Picture) -> u32 {
    let (width, height) = (picture.size.0 as usize, picture.size.1 as usize);
    let row = height / 18 * width;
    let is_set = |cell: &u32| {
        let x = (f64::from(*cell) + 0.5) * width as f64 / f64::from(CELLS);
        picture.rgba[(row + x as usize) * 4] > 127
    };
    (0..CELLS)
        .filter(is_set)
        .fold(0, |number, cell| number | 1 << cell)
}

/// What a player tells, in order.
#[derive(Clone, Default)]
pub struct News(Arc<Mutex<Vec<PlayerEvent>>>);

impl News {
    pub fn teller(&self) -> TellPlayer {
        let news = self.clone();
        Arc::new(move |event| locked(&news.0).push(event))
    }

    pub fn all(&self) -> Vec<PlayerEvent> {
        locked(&self.0).clone()
    }

    /// Those since the last call.
    pub fn take_troubles(&self) -> Vec<String> {
        let troubles = self.troubles();
        locked(&self.0).clear();
        troubles
    }

    pub fn troubles(&self) -> Vec<String> {
        let words = |event: &PlayerEvent| match event {
            PlayerEvent::Moved(_) => None,
            PlayerEvent::Media { media, error } => Some(format!("{media}: {error}")),
            PlayerEvent::Graphic { item, message } => Some(format!("{item}: {message}")),
            PlayerEvent::Failed(message) => Some(message.clone()),
        };
        self.all().iter().filter_map(words).collect()
    }
}

pub fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    const LIMIT: Duration = Duration::from_secs(15);
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < LIMIT, "never {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// The number of the picture that shows once the last seek is done.
pub fn shown_number(player: &Player) -> u32 {
    let picture = player.last_picture().expect("a picture");
    number_of(&picture)
}

/// A tick and the number that stands on the screen from then on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub at: HostTime,
    pub number: Option<u32>,
}

/// Every tick of the player and what it drew at it.
#[derive(Clone, Default)]
pub struct Reel(Arc<Mutex<Vec<Shown>>>, Arc<AtomicUsize>);

impl Reel {
    /// The screen has no drawable the next times it is asked for one.
    pub fn withhold(&self, times: usize) {
        self.1.store(times, Ordering::Relaxed);
    }

    fn is_withheld(&self) -> bool {
        let fewer = |left: usize| left.checked_sub(1);
        self.1
            .try_update(Ordering::Relaxed, Ordering::Relaxed, fewer)
            .is_ok()
    }

    pub fn shown(&self) -> Vec<Shown> {
        locked(&self.0).clone()
    }

    pub fn clear(&self) {
        locked(&self.0).clear();
    }

    /// Numbers in the order they came.
    pub fn numbers(&self) -> Vec<u32> {
        let mut numbers: Vec<_> = self.shown().iter().filter_map(|it| it.number).collect();
        numbers.dedup();
        numbers
    }

    /// A pacer that notes its ticks, and a screen that notes the numbers of what is drawn.
    pub fn watch(&self, pacer: Box<dyn Pacer>, size: (u32, u32)) -> (NotedPacer, NumberScreen) {
        let screen = NumberScreen {
            reel: self.clone(),
            size,
        };
        let pacer = NotedPacer {
            reel: self.clone(),
            pacer,
        };
        (pacer, screen)
    }

    fn note(&self, shown: Shown) {
        locked(&self.0).push(shown);
    }

    fn note_number(&self, number: u32) {
        let mut reel = locked(&self.0);
        match reel.last_mut().filter(|last| last.number.is_none()) {
            Some(last) => last.number = Some(number),
            None => reel.push(Shown {
                at: HostTime::now(),
                number: Some(number),
            }),
        }
    }
}

pub struct NotedPacer {
    reel: Reel,
    pacer: Box<dyn Pacer>,
}

impl Pacer for NotedPacer {
    fn enter(&mut self) {
        self.pacer.enter();
    }

    fn run(&mut self) {
        self.pacer.run();
    }

    fn rest(&mut self) {
        self.pacer.rest();
    }

    fn wait(&mut self) -> Tick {
        let tick = self.pacer.wait();
        if let Tick::Draw(at) = tick {
            self.reel.note(Shown { at, number: None });
        }
        tick
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.pacer.waker()
    }
}

/// Reads every picture back, so it is for small ones.
pub struct NumberScreen {
    reel: Reel,
    size: (u32, u32),
}

pub struct Sheet {
    texture: wgpu::Texture,
    view: TextureView,
}

impl Presenter for NumberScreen {
    type Drawable = Sheet;
    const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

    fn acquire(&mut self, gpu: &Gpu, size: (u32, u32)) -> Option<Sheet> {
        if self.reel.is_withheld() {
            return None;
        }
        self.size = size;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Some(Sheet { texture, view })
    }

    fn view<'a>(&self, drawable: &'a Sheet) -> &'a TextureView {
        &drawable.view
    }

    fn present(&mut self, gpu: &Gpu, drawable: Sheet) {
        let picture = read_back(gpu, &drawable.texture, self.size);
        self.reel.note_number(number_of(&picture));
    }

    fn present_in_transaction(&mut self, gpu: &Gpu, drawable: Sheet) {
        self.present(gpu, drawable);
    }

    fn ready_for_main(&mut self, gpu: &Gpu, drawable: Sheet) -> Sheet {
        let picture = read_back(gpu, &drawable.texture, self.size);
        self.reel.note_number(number_of(&picture));
        drawable
    }
}

fn extent(size: (u32, u32)) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    }
}

/// The width times 4 bytes has to be a multiple of 256.
fn read_back(gpu: &Gpu, texture: &wgpu::Texture, size: (u32, u32)) -> Picture {
    let row_bytes = size.0 * 4;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row_bytes * size.1),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: None,
            },
        },
        extent(size),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |mapped| {
        mapped.expect("a buffer to read");
    });
    gpu.wait(Some(submission)).expect("the GPU");
    let rgba = slice
        .get_mapped_range()
        .expect("the buffer is mapped")
        .to_vec();
    Picture { size, rgba }
}

/// The clicks that left a speaker, each with when it did.
#[derive(Clone, Default)]
pub struct Clicks(Arc<Mutex<ClickState>>);

struct ClickState {
    times: Vec<HostTime>,
    /// Samples since the last loud one.
    quiet: usize,
}

/// A click is shorter than this many samples, and the silence between two is longer.
const APART: usize = RATE as usize / 20;

impl Default for ClickState {
    fn default() -> Self {
        Self {
            times: Vec::new(),
            quiet: APART,
        }
    }
}

impl Clicks {
    pub fn times(&self) -> Vec<HostTime> {
        locked(&self.0).times.clone()
    }

    pub fn clear(&self) {
        *locked(&self.0) = ClickState::default();
    }

    /// `at` is when the first of the samples leaves the speaker.
    pub fn listen(&self, samples: &[[f32; 2]], at: HostTime) {
        const LOUD: f32 = 0.2;
        let mut state = locked(&self.0);
        for (index, [left, _]) in samples.iter().enumerate() {
            if left.abs() < LOUD {
                state.quiet += 1;
                continue;
            }
            if state.quiet >= APART {
                let time = at.after(index as f64 / f64::from(RATE));
                state.times.push(time);
            }
            state.quiet = 0;
        }
    }
}

/// A speaker with a delay, on the host's clock.
pub struct Speaker {
    delay: f64,
    clicks: Clicks,
    running: Option<(Sender<()>, thread::JoinHandle<Playout>)>,
}

impl Speaker {
    pub fn maker(delay: f64, clicks: &Clicks) -> MakeDevice {
        let clicks = clicks.clone();
        Arc::new(move || {
            Ok(Box::new(Self {
                delay,
                clicks: clicks.clone(),
                running: None,
            }))
        })
    }
}

impl AudioDevice for Speaker {
    fn start(
        &mut self,
        mut playout: Playout,
        clock: Arc<AudioClock>,
        _: Arc<dyn Fn(DeviceEvent) + Send + Sync>,
    ) -> Result<(), AudioError> {
        const PERIOD: usize = 480;
        clock.set_delay(self.delay);
        let (delay, clicks) = (self.delay, self.clicks.clone());
        let (stop, stopped) = bounded(0);
        let thread = thread::spawn(move || {
            let mut out = [[0.0; 2]; PERIOD];
            let mut at = HostTime::now();
            loop {
                playout.fill(&mut out, at);
                clicks.listen(&out, at.after(delay));
                at = at.after(PERIOD as f64 / f64::from(RATE));
                let left = at.0.saturating_sub(HostTime::now().0);
                let stopped = stopped.recv_timeout(Duration::from_nanos(left));
                if stopped != Err(RecvTimeoutError::Timeout) {
                    return playout;
                }
            }
        });
        self.running = Some((stop, thread));
        Ok(())
    }

    fn stop(&mut self) -> Option<Playout> {
        let (stop, thread) = self.running.take()?;
        drop(stop);
        thread.join().ok()
    }
}

/// How far the pictures are ahead of the sound, in seconds: at least and at most, as far as the
/// moments at which the pictures changed can tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub least: f64,
    pub most: f64,
    /// Changes of the picture it was worked out from.
    pub changes: usize,
}

/// Compares what was seen with what was heard, by the numbers in the pictures and the clicks in the
/// sound alone. The film of `rate` frames a second played from `from`, in seconds.
pub fn offset_between(shown: &[Shown], clicks: &[HostTime], rate: f64, from: f64) -> Offset {
    let first = ((from - FIRST_CLICK) / CLICK_EVERY).ceil();
    let heard = |at: HostTime| {
        let before = clicks
            .partition_point(|click| *click <= at)
            .checked_sub(1)?;
        let since = (at.0 - clicks[before].0) as f64 / 1e9;
        (since < CLICK_EVERY * 1.5)
            .then_some((first + before as f64) * CLICK_EVERY + FIRST_CLICK + since)
    };
    let mut offset = Offset {
        least: f64::NEG_INFINITY,
        most: f64::INFINITY,
        changes: 0,
    };
    let mut on_screen = None;
    for pair in shown.windows(2) {
        let [before, now] = pair else { continue };
        on_screen = before.number.or(on_screen);
        let (Some(last), Some(number)) = (on_screen, now.number) else {
            continue;
        };
        if number != last + 1 {
            continue;
        }
        let (Some(too_early), Some(at)) = (heard(before.at), heard(now.at)) else {
            continue;
        };
        let start = f64::from(number) / rate;
        offset.least = offset.least.max(start - at);
        offset.most = offset.most.min(start - too_early);
        offset.changes += 1;
    }
    offset
}

/// Counts up. For names of folders and media that must differ.
pub fn next_number() -> u64 {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    NUMBER.fetch_add(1, Ordering::Relaxed)
}

fn locked<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}
