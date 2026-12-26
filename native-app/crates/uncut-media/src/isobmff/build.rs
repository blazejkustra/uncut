//! Small movies made box by box, for tests.

pub type Matrix = (i32, i32, i32, i32);

pub const UPRIGHT: Matrix = (0x10000, 0, 0, 0x10000);

pub fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = (body.len() + 8) as u32;
    [&size.to_be_bytes()[..], kind, body].concat()
}

/// A box that starts with its version and three bytes of flags.
pub fn full(kind: &[u8; 4], version: u8, body: &[u8]) -> Vec<u8> {
    atom(kind, &[&[version, 0, 0, 0], body].concat())
}

pub fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

pub fn longs(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

/// A table: its length, then its fields.
pub fn table(kind: &[u8; 4], width: usize, fields: &[u32]) -> Vec<u8> {
    let count = (fields.len() / width) as u32;
    full(kind, 0, &cat(&[longs(&[count]), longs(fields)]))
}

pub fn mvhd(timescale: u32, duration: u32, created: u32) -> Vec<u8> {
    let fields = longs(&[created, 0, timescale, duration]);
    full(b"mvhd", 0, &cat(&[fields, vec![0; 80]]))
}

pub fn tkhd(id: u32, (a, b, c, d): Matrix, width: u16, height: u16) -> Vec<u8> {
    let matrix = [a, b, 0, c, d, 0, 0, 0, 0x4000_0000].map(|cell| cell as u32);
    let size = [u32::from(width) << 16, u32::from(height) << 16];
    let fields = [
        longs(&[0, 0, id]),
        vec![0; 24],
        longs(&matrix),
        longs(&size),
    ];
    full(b"tkhd", 0, &cat(&fields))
}

pub fn mdhd(timescale: u32, duration: u32) -> Vec<u8> {
    full(b"mdhd", 0, &longs(&[0, 0, timescale, duration, 0]))
}

pub fn hdlr(kind: &[u8; 4]) -> Vec<u8> {
    full(b"hdlr", 0, &[&[0; 4][..], kind, &[0; 13]].concat())
}

pub fn picture_entry(codec: &[u8; 4], width: u16, height: u16, extensions: &[u8]) -> Vec<u8> {
    let size = [width.to_be_bytes(), height.to_be_bytes()].concat();
    atom(codec, &[&[0; 24][..], &size, &[0; 50], extensions].concat())
}

/// `esds`: an elementary stream (tag 3) with a decoder configuration (tag 4) that names the codec.
pub fn sound_entry(codec: &[u8; 4], object_type: u8) -> Vec<u8> {
    let descriptors = [0x03, 7, 0, 1, 0, 0x04, 0x02, object_type, 0x15];
    atom(codec, &cat(&[vec![0; 28], full(b"esds", 0, &descriptors)]))
}

pub fn stsd(entry: &[u8]) -> Vec<u8> {
    full(b"stsd", 0, &cat(&[longs(&[1]), entry.to_vec()]))
}

pub fn stts(runs: &[u32]) -> Vec<u8> {
    table(b"stts", 2, runs)
}

pub fn elst(edits: &[(u32, i32)]) -> Vec<u8> {
    let fields: Vec<u32> = edits
        .iter()
        .flat_map(|(duration, start)| [*duration, *start as u32, 0x0001_0000])
        .collect();
    atom(b"edts", &table(b"elst", 3, &fields))
}

/// A `trak` box. `head` holds what comes before the media: `tkhd`, and `edts` if any.
pub fn trak(head: Vec<u8>, mdhd: Vec<u8>, handler: &[u8; 4], tables: &[Vec<u8>]) -> Vec<u8> {
    let minf = atom(b"minf", &atom(b"stbl", &cat(tables)));
    let mdia = atom(b"mdia", &cat(&[mdhd, hdlr(handler), minf]));
    atom(b"trak", &cat(&[head, mdia]))
}

pub fn file(brand: &[u8; 4], movie: &[Vec<u8>]) -> Vec<u8> {
    let start = atom(b"ftyp", &[&brand[..], &[0; 4]].concat());
    cat(&[start, atom(b"moov", &cat(movie))])
}

/// Changes a few bytes, lengths or sizes of a file, the same way for the same state.
pub fn mutate(file: &mut Vec<u8>, random: &mut impl FnMut() -> usize) {
    const EXTREMES: [u32; 8] = [0, 1, 7, 8, 16, u32::MAX, i32::MAX as u32, 1 << 31];
    let at = random() % file.len();
    let within = |length: usize| at..(at + length).min(file.len());
    match random() % 5 {
        0 => file[at] = random() as u8,
        1 => {
            let range = within(4);
            let value = EXTREMES[random() % EXTREMES.len()].to_be_bytes();
            let length = range.len();
            file[range].copy_from_slice(&value[..length]);
        }
        2 => file.truncate(at.max(1)),
        3 => {
            let copy = file[within(32)].to_vec();
            file.splice(at..at, copy);
        }
        _ => {
            let range = within(8);
            file[range].fill(0xFF);
        }
    }
}

pub fn random(seed: u64) -> impl FnMut() -> usize {
    let mut state = seed;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize
    }
}
