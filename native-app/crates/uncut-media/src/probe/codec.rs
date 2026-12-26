//! Codec and profile names as ffprobe gives them.

use crate::isobmff::Kind;

const OBJECT_TYPE_MP3: [u8; 2] = [0x69, 0x6B];

pub fn video(kind: Kind) -> String {
    let name = match &kind {
        b"hvc1" | b"hev1" => "hevc",
        b"avc1" | b"avc3" => "h264",
        b"jpeg" | b"mjpa" | b"mjpb" | b"AVDJ" => "mjpeg",
        b"ap4h" | b"ap4x" | b"apch" | b"apcn" | b"apcs" | b"apco" => "prores",
        b"av01" => "av1",
        b"vp09" => "vp9",
        b"mp4v" => "mpeg4",
        _ => return plain(kind),
    };
    name.into()
}

pub fn audio(kind: Kind, object_type: Option<u8>) -> String {
    let name = match &kind {
        b"mp4a" if object_type.is_some_and(|kind| OBJECT_TYPE_MP3.contains(&kind)) => "mp3",
        b"mp4a" => "aac",
        b"ac-3" => "ac3",
        b"ec-3" => "eac3",
        b"Opus" => "opus",
        b"fLaC" => "flac",
        b"alac" => "alac",
        b"lpcm" | b"sowt" | b"twos" | b"in24" | b"in32" | b"fl32" | b"fl64" => "pcm",
        _ => return plain(kind),
    };
    name.into()
}

fn plain(kind: Kind) -> String {
    String::from_utf8_lossy(&kind).trim().to_string()
}

pub fn hevc_profile(profile: u8) -> String {
    match profile {
        1 => "Main".into(),
        2 => "Main 10".into(),
        3 => "Main Still Picture".into(),
        4 => "Rext".into(),
        other => format!("profile {other}"),
    }
}

pub fn avc_profile(profile: u8) -> String {
    match profile {
        66 => "Baseline".into(),
        77 => "Main".into(),
        88 => "Extended".into(),
        100 => "High".into(),
        110 => "High 10".into(),
        122 => "High 4:2:2".into(),
        244 => "High 4:4:4 Predictive".into(),
        other => format!("profile {other}"),
    }
}

/// The objectTypeIndication of an `esds` box: which codec an `mp4a` track really holds.
pub fn object_type(esds: &[u8]) -> Option<u8> {
    let mut rest = esds.get(4..)?;
    for _ in 0..64 {
        let (tag, body) = rest.split_first()?;
        let (length, body) = descriptor_length(body)?;
        rest = match tag {
            0x03 => elementary_stream_fields(body)?,
            0x04 => return body.first().copied(),
            _ => body.get(length..)?,
        };
    }
    None
}

fn descriptor_length(mut data: &[u8]) -> Option<(usize, &[u8])> {
    let mut length = 0;
    for _ in 0..4 {
        let (byte, rest) = data.split_first()?;
        data = rest;
        length = (length << 7) | usize::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            break;
        }
    }
    Some((length, data))
}

fn elementary_stream_fields(body: &[u8]) -> Option<&[u8]> {
    let flags = *body.get(2)?;
    let mut rest = body.get(3..)?;
    if flags & 0x80 != 0 {
        rest = rest.get(2..)?;
    }
    if flags & 0x40 != 0 {
        let length = usize::from(*rest.first()?);
        rest = rest.get(1 + length..)?;
    }
    if flags & 0x20 != 0 {
        rest = rest.get(2..)?;
    }
    Some(rest)
}
