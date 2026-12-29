use std::time::{Duration, Instant};

use super::*;
use crate::isobmff::build::*;

const AVC_CONFIGURATION: [u8; 7] = [1, 0x64, 0, 0x28, 0xFF, 0xE0, 0];

struct Movie {
    edits: Vec<(u32, i32)>,
    matrix: Matrix,
    /// Composition offsets, one per sample.
    delays: Vec<u32>,
    syncs: Vec<u32>,
    /// `stsc`: first chunk, samples in each chunk, description.
    chunks: Vec<u32>,
    offsets: Vec<u32>,
}

impl Movie {
    fn plain() -> Self {
        Self {
            edits: Vec::new(),
            matrix: UPRIGHT,
            delays: vec![0; 6],
            syncs: vec![1, 4],
            chunks: vec![1, 2, 1, 2, 4, 1],
            offsets: vec![100, 500],
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let configuration = atom(b"avcC", &AVC_CONFIGURATION);
        let count = self.delays.len() as u32;
        let sizes: Vec<u32> = (0..count).map(|sample| 10 + sample).collect();
        let delays: Vec<u32> = self.delays.iter().flat_map(|delay| [1, *delay]).collect();
        let tables = [
            stsd(&picture_entry(b"avc1", 640, 360, &configuration)),
            stts(&[count, 1001]),
            table(b"ctts", 2, &delays),
            table(b"stss", 1, &self.syncs),
            table(b"stsc", 3, &self.chunks),
            full(b"stsz", 0, &cat(&[longs(&[0, count]), longs(&sizes)])),
            table(b"stco", 1, &self.offsets),
        ];
        let mut head = tkhd(1, self.matrix, 640, 360);
        if !self.edits.is_empty() {
            head.extend(elst(&self.edits));
        }
        let track = trak(head, mdhd(30_000, count * 1001), b"vide", &tables);
        file(b"isom", &[mvhd(1000, 1000, 0), track])
    }

    fn index(&self) -> Result<VideoIndex, MediaError> {
        VideoIndex::read(&self.bytes())
    }
}

#[test]
fn samples_lie_in_their_chunks() {
    let index = Movie::plain().index().unwrap();
    let places: Vec<_> = index.samples().iter().map(|s| (s.offset, s.size)).collect();
    let expected = [
        (100, 10),
        (110, 11),
        (500, 12),
        (512, 13),
        (525, 14),
        (539, 15),
    ];
    assert_eq!(places, expected);
    assert_eq!(index.start(1), MediaTime::new(1001, 30_000));
    assert_eq!(index.end(5), MediaTime::new(6006, 30_000));
    assert_eq!(index.entry.codec_string().as_deref(), Some("avc1.640028"));
}

#[test]
fn reordered_frames_are_shown_by_their_time() {
    let mut movie = Movie::plain();
    movie.delays = vec![1001, 3003, 1001, 0, 2002, 0];
    movie.syncs = vec![1];
    movie.edits = vec![(200, 1001)];
    let index = movie.index().unwrap();
    let shown: Vec<_> = (0..6).map(|rank| index.sample_of(rank)).collect();
    assert_eq!(shown, [0, 2, 3, 1, 5, 4]);
    assert_eq!(index.reorder_depth(), 1);
    assert_eq!(index.start(0), MediaTime::ZERO);
    assert_eq!(index.frame_at(MediaTime::from_seconds(-1.0)), 0);
    assert_eq!(index.frame_at(index.start(3)), 3);
    assert_eq!(index.frame_at(MediaTime::from_seconds(99.0)), 5);
}

#[test]
fn an_edit_hides_what_lies_before_its_start_and_a_delay_moves_the_track() {
    let mut movie = Movie::plain();
    movie.edits = vec![(200, 2002)];
    let index = movie.index().unwrap();
    assert_eq!(index.first_shown(), 2);
    assert_eq!(index.frame_at(MediaTime::ZERO), 2);
    movie.edits = vec![(7, -1), (200, 0)];
    let index = movie.index().unwrap();
    assert_eq!(index.start(0), MediaTime::new(7, 1000));
    assert_eq!(index.start(1), MediaTime::new(7 * 30 + 1001, 30_000));
    movie.edits = vec![(100, 0), (100, 2002)];
    assert_eq!(movie.index().unwrap_err().code(), "unsupported");
}

#[test]
fn a_frame_before_its_sync_sample_starts_one_group_earlier() {
    let mut movie = Movie::plain();
    movie.syncs = vec![1, 3];
    movie.delays = vec![0, 0, 2002, 0, 0, 0];
    movie.delays[3] = 0_u32.wrapping_sub(1001);
    movie.delays[4] = 0_u32.wrapping_sub(1001);
    let index = movie.index().unwrap();
    let leading = index.rank_of(3);
    assert!(leading < index.rank_of(2));
    assert_eq!(index.decode_start(leading), 0);
    assert_eq!(index.decode_start(index.rank_of(5)), 2);
    let handovers: Vec<_> = (0..6).map(|sample| index.handover(sample)).collect();
    assert_eq!(handovers, [Some(0), None, None, None, None, Some(2)]);
}

#[test]
fn turns_are_read_and_flips_refused() {
    let mut movie = Movie::plain();
    movie.matrix = (0, 0x10000, -0x10000, 0);
    assert_eq!(movie.index().unwrap().rotation, Rotation::Clockwise90);
    movie.matrix = (-0x10000, 0, 0, 0x10000);
    assert_eq!(movie.index().unwrap_err().code(), "unsupported");
}

#[test]
fn tables_that_contradict_themselves_are_refused() {
    let refused = |change: fn(&mut Movie)| {
        let mut movie = Movie::plain();
        change(&mut movie);
        movie.index().unwrap_err().code()
    };
    assert_eq!(refused(|movie| movie.offsets.clear()), "unreadable");
    assert_eq!(refused(|movie| movie.chunks = vec![1, 1, 1]), "unreadable");
    assert_eq!(refused(|movie| movie.chunks = vec![1, 0, 1]), "unreadable");
    assert_eq!(refused(|movie| movie.chunks = vec![0, 9, 1]), "unreadable");
    assert_eq!(refused(|movie| movie.syncs = vec![2]), "unreadable");
}

#[test]
fn mutated_files_never_panic_or_take_long() {
    let mut seed = Movie::plain();
    seed.edits = vec![(7, -1), (200, 1001)];
    let seed = seed.bytes();
    let mut random = random(0x2545_F491_4F6C_DD1D);
    for round in 0..5000 {
        let mut file = seed.clone();
        for _ in 0..=random() % 4 {
            mutate(&mut file, &mut random);
        }
        let started = Instant::now();
        if let Ok(index) = VideoIndex::read(&file) {
            for rank in 0..index.len().min(50) {
                index.decode_start(rank);
                index.end(rank);
                index.handover(rank);
                index.forgets_the_past(&file, rank);
            }
            index.reorder_depth();
            index.nominal_fps();
        }
        assert!(started.elapsed() < Duration::from_secs(1), "round {round}");
    }
}
