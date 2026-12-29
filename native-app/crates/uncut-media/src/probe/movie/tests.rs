use std::time::{Duration, Instant};

use super::*;
use crate::isobmff::build::*;
use crate::probe::probe_headers;

const HALF_TURN: Matrix = (-0x10000, 0, 0, -0x10000);
const QUARTER_TURN: Matrix = (0, 0x10000, -0x10000, 0);
const THREE_QUARTER_TURN: Matrix = (0, -0x10000, 0x10000, 0);
const FLIP: Matrix = (-0x10000, 0, 0, 0x10000);

fn probe(bytes: &[u8]) -> Result<Probe, MediaError> {
    probe_headers(&bytes.to_vec())
}

fn hevc_entry(width: u16, height: u16, profile: u8) -> Vec<u8> {
    let configuration = atom(b"hvcC", &[1, profile, 0, 0]);
    stsd(&picture_entry(b"hvc1", width, height, &configuration))
}

/// 600 frames of 1001/60000 s and an odd one.
fn hevc_track(width: u16, height: u16, matrix: Matrix) -> Vec<u8> {
    let tables = [hevc_entry(width, height, 2), stts(&[600, 1001, 1, 500])];
    let head = tkhd(0, matrix, width, height);
    trak(head, mdhd(60_000, 600_600), b"vide", &tables)
}

fn aac_track(timescale: u32, frames: u32) -> Vec<u8> {
    let tables = [stsd(&sound_entry(b"mp4a", 0x40)), stts(&[frames, 1024])];
    let head = tkhd(0, UPRIGHT, 0, 0);
    trak(head, mdhd(timescale, timescale * 10), b"soun", &tables)
}

#[test]
fn hevc_with_sound_and_the_header_after_the_media() {
    let created = 3_874_476_148;
    let movie = [
        mvhd(1000, 10_010, created),
        hevc_track(3840, 2160, UPRIGHT),
        aac_track(48_000, 470),
    ];
    let file = cat(&[
        atom(b"ftyp", b"isom\0\0\0\0isomiso2"),
        atom(b"mdat", &[0; 4096]),
        atom(b"moov", &cat(&movie)),
    ]);
    let probe = probe(&file).unwrap();
    assert_eq!(probe.kind, MediaKind::Video);
    assert_eq!(probe.container, "mp4");
    assert_eq!((probe.width, probe.height), (Some(3840), Some(2160)));
    assert_eq!(probe.fps.as_deref(), Some("60000/1001"));
    assert_eq!(probe.duration_seconds, Some(10.01));
    assert_eq!(probe.video_codec.as_deref(), Some("hevc"));
    assert_eq!(probe.video_profile.as_deref(), Some("Main 10"));
    assert_eq!(probe.audio_codec.as_deref(), Some("aac"));
    assert!(probe.has_audio);
    assert_eq!(probe.rotation, Some(0));
    assert_eq!(probe.creation_time.as_deref(), Some("2026-10-10T11:22:28Z"));
}

#[test]
fn turns_and_flips_come_from_the_track_matrix() {
    for (matrix, rotation, mirrored) in [
        (QUARTER_TURN, 90, false),
        (HALF_TURN, 180, false),
        (THREE_QUARTER_TURN, 270, false),
        (FLIP, 0, true),
    ] {
        let file = file(
            b"qt  ",
            &[mvhd(600, 600, 0), hevc_track(1920, 1080, matrix)],
        );
        let probe = probe(&file).unwrap();
        assert_eq!((probe.rotation, probe.mirrored), (Some(rotation), mirrored));
        assert_eq!(probe.container, "mov");
        assert_eq!(probe.creation_time, None);
    }
}

#[test]
fn media_with_a_64_bit_size_is_skipped() {
    let mut media = longs(&[1]);
    media.extend(b"mdat");
    media.extend((16 + 64_u64).to_be_bytes());
    media.extend([7; 64]);
    let movie = [mvhd(600, 600, 0), hevc_track(1280, 720, UPRIGHT)];
    let file = cat(&[
        atom(b"ftyp", b"mp42\0\0\0\0"),
        media,
        atom(b"moov", &cat(&movie)),
    ]);
    assert_eq!(probe(&file).unwrap().width, Some(1280));
}

#[test]
fn the_picture_wins_over_a_cameras_small_preview() {
    let preview_tables = [
        stsd(&picture_entry(b"jpeg", 960, 540, &[])),
        stts(&[10, 9000]),
    ];
    let head = tkhd(0, UPRIGHT, 960, 540);
    let preview = trak(head, mdhd(90_000, 900_000), b"vide", &preview_tables);
    let telemetry_tables = [stsd(&atom(b"djmd", &[0; 8])), stts(&[600, 1001])];
    let head = tkhd(0, UPRIGHT, 0, 0);
    let telemetry = trak(head, mdhd(60_000, 600_600), b"meta", &telemetry_tables);
    let picture = hevc_track(3840, 2160, UPRIGHT);
    let file = file(
        b"isom",
        &[mvhd(1000, 10_010, 0), preview, telemetry, picture],
    );
    let probe = probe(&file).unwrap();
    assert_eq!(probe.width, Some(3840));
    assert_eq!(probe.video_codec.as_deref(), Some("hevc"));
    assert_eq!(probe.fps.as_deref(), Some("60000/1001"));
    assert!(!probe.has_audio);
}

#[test]
fn a_file_with_only_sound() {
    let probe = probe(&file(
        b"M4A ",
        &[mvhd(1000, 10_000, 0), aac_track(44_100, 430)],
    ))
    .unwrap();
    assert_eq!(
        (probe.kind, probe.container.as_str()),
        (MediaKind::Audio, "m4a")
    );
    assert_eq!(probe.audio_codec.as_deref(), Some("aac"));
    assert_eq!(probe.width, None);
    assert_eq!(probe.duration_seconds, Some(10.0));
}

#[test]
fn broken_and_foreign_files_are_typed_errors() {
    let code = |bytes: &[u8]| probe(bytes).unwrap_err().code();
    let start = atom(b"ftyp", b"isom\0\0\0\0");
    assert_eq!(code(b""), "unsupported");
    assert_eq!(code(b"hello, this is text and not a video"), "unsupported");
    assert_eq!(code(&start), "unreadable");
    let smaller_than_its_header = cat(&[start.clone(), longs(&[4]), b"moov".to_vec()]);
    assert_eq!(code(&smaller_than_its_header), "unreadable");
    let mut endless = cat(&[start, longs(&[1]), b"mdat".to_vec()]);
    endless.extend(u64::MAX.to_be_bytes());
    assert_eq!(code(&endless), "unreadable");
    assert_eq!(code(&file(b"isom", &[mvhd(600, 600, 0)])), "unsupported");
}

#[test]
fn picture_sizes_and_turns_of_images() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(longs(&[640, 480]));
    let png = probe(&png).unwrap();
    assert_eq!(
        (png.kind, png.container.as_str()),
        (MediaKind::Image, "png")
    );
    assert_eq!((png.width, png.height), (Some(640), Some(480)));

    let frame = [
        0xFF, 0xC0, 0, 0x11, 8, 0x04, 0x38, 0x07, 0x80, 3, 0, 0, 0, 0,
    ];
    let jpeg = |exif: &[u8]| {
        let length = (exif.len() as u16 + 2).to_be_bytes();
        [&[0xFF, 0xD8, 0xFF, 0xE1], &length[..], exif, &frame].concat()
    };
    let plain = probe(&jpeg(b"Exif\0\0")).unwrap();
    assert_eq!((plain.width, plain.height), (Some(1920), Some(1080)));
    assert_eq!(plain.rotation, None);
    let turned_exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    assert_eq!(probe(&jpeg(turned_exif)).unwrap().rotation, Some(90));

    let size = full(b"ispe", 0, &longs(&[4032, 3024]));
    let properties = atom(b"ipco", &cat(&[size, atom(b"irot", &[1])]));
    let meta = full(b"meta", 0, &atom(b"iprp", &properties));
    let heic = probe(&cat(&[atom(b"ftyp", b"heic\0\0\0\0mif1heic"), meta])).unwrap();
    assert_eq!((heic.width, heic.rotation), (Some(4032), Some(270)));
}

#[test]
fn dates_count_from_1904() {
    let at = |unix: u64| iso_time(SECONDS_1904_TO_1970 + unix);
    assert_eq!(at(1).as_deref(), Some("1970-01-01T00:00:01Z"));
    assert_eq!(at(951_782_400).as_deref(), Some("2000-02-29T00:00:00Z"));
    assert_eq!(iso_time(0), None);
}

#[test]
fn a_file_of_endless_tiny_boxes_gives_up() {
    let mut file = atom(b"ftyp", b"isom\0\0\0\0");
    file.extend(atom(b"free", &[]).repeat(20_000));
    assert_eq!(probe(&file).unwrap_err().code(), "unreadable");
}

#[test]
fn edits_that_play_count_and_empty_ones_do_not() {
    let edits = elst(&[(500, -1), (1000, 0), (1000, 30_000)]);
    let head = cat(&[tkhd(0, UPRIGHT, 640, 360), edits]);
    let tables = [hevc_entry(640, 360, 1), stts(&[180, 1000])];
    let track = trak(head, mdhd(30_000, 180_000), b"vide", &tables);
    let probe = probe(&file(b"isom", &[mvhd(1000, 2500, 0), track])).unwrap();
    assert_eq!(probe.duration_seconds, Some(2.0));
    assert_eq!(probe.video_profile.as_deref(), Some("Main"));
}

#[test]
fn the_rate_is_the_most_used_duration_over_all_runs() {
    let runs = stts(&[50, 100, 40, 200, 50, 100]);
    let tables = [hevc_entry(320, 240, 2), runs];
    let head = tkhd(0, UPRIGHT, 320, 240);
    let track = trak(head, mdhd(6000, 18_000), b"vide", &tables);
    let probe = probe(&file(b"isom", &[mvhd(1000, 1000, 0), track])).unwrap();
    assert_eq!(probe.fps.as_deref(), Some("60/1"));
}

#[test]
fn a_recording_that_was_cut_off_has_all_its_fragments() {
    let tables = [hevc_entry(640, 360, 1), stts(&[30, 1000])];
    let head = cat(&[tkhd(1, UPRIGHT, 640, 360), elst(&[(1000, 0)])]);
    let track = trak(head, mdhd(30_000, 30_000), b"vide", &tables);
    let defaults = full(b"trex", 0, &longs(&[1, 1, 1000, 0, 0]));
    let movie = [mvhd(1000, 1000, 0), track, atom(b"mvex", &defaults)];
    let runs = [
        full(b"tfhd", 0, &longs(&[1])),
        full(b"trun", 0, &longs(&[30])),
    ];
    let fragment = atom(b"moof", &atom(b"traf", &cat(&runs)));
    let file = cat(&[file(b"iso6", &movie), fragment.clone(), fragment]);
    assert_eq!(probe(&file).unwrap().duration_seconds, Some(3.0));
}

#[test]
fn fragments_give_the_length_and_the_rate() {
    let tables = [hevc_entry(640, 360, 1), stts(&[])];
    let head = tkhd(1, UPRIGHT, 640, 360);
    let track = trak(head, mdhd(30_000, 0), b"vide", &tables);
    let defaults = full(b"trex", 0, &longs(&[1, 1, 1000, 0, 0]));
    let movie = [mvhd(1000, 0, 0), track, atom(b"mvex", &defaults)];
    let runs = [
        full(b"tfhd", 0, &longs(&[1])),
        full(b"trun", 0, &longs(&[30])),
    ];
    let fragment = cat(&[
        atom(b"moof", &atom(b"traf", &cat(&runs))),
        atom(b"mdat", &[0; 16]),
    ]);
    let file = cat(&[file(b"iso6", &movie), fragment.clone(), fragment]);
    let probe = probe(&file).unwrap();
    assert_eq!(probe.duration_seconds, Some(2.0));
    assert_eq!(probe.fps.as_deref(), Some("30/1"));
}

/// A debug build stops at an integer overflow, which a release build would hide.
#[test]
fn mutated_files_never_panic_or_take_long() {
    let seeds = [
        file(
            b"isom",
            &[
                mvhd(1000, 1000, 1),
                hevc_track(640, 360, UPRIGHT),
                aac_track(48_000, 47),
            ],
        ),
        file(
            b"qt  ",
            &[mvhd(600, 600, 0), hevc_track(320, 240, QUARTER_TURN)],
        ),
    ];
    let mut random = random(0x9E37_79B9_7F4A_7C15);
    for round in 0..5000 {
        let mut file = seeds[round % seeds.len()].clone();
        for _ in 0..=random() % 4 {
            mutate(&mut file, &mut random);
        }
        let started = Instant::now();
        let _ = probe(&file);
        assert!(started.elapsed() < Duration::from_secs(1), "round {round}");
    }
}
