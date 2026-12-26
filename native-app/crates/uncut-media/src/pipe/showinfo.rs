//! The times of the frames in a pipe, which carries none itself: ffmpeg's `showinfo` filter
//! prints them before each frame.

use std::collections::VecDeque;

use crate::MediaTime;

const LINE_START: &str = "[Parsed_showinfo";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameTime {
    pub start: MediaTime,
    /// How long the frame says it lasts.
    pub duration: Option<MediaTime>,
}

#[derive(Default)]
pub(super) struct FrameTimes {
    /// Seconds in one tick of the filter's clock, as a fraction.
    time_base: Option<(i64, u32)>,
    unfinished: String,
    times: VecDeque<FrameTime>,
    /// The last thing ffmpeg said about anything else.
    complaint: Option<String>,
}

impl FrameTimes {
    pub fn read(&mut self, messages: &str) {
        self.unfinished.push_str(messages);
        let Some(end) = self.unfinished.rfind('\n') else {
            return;
        };
        let rest = self.unfinished.split_off(end + 1);
        let lines = std::mem::replace(&mut self.unfinished, rest);
        for line in lines.lines() {
            self.read_line(line);
        }
    }

    fn read_line(&mut self, line: &str) {
        if !line.starts_with(LINE_START) {
            if line.contains("rror") || line.contains("nvalid") {
                self.complaint = Some(line.trim().into());
            }
        } else if let Some(text) = field(line, "config in time_base:") {
            self.time_base = fraction(text);
        } else if line.contains(" n:")
            && let Some(time) = self.frame_time(line)
        {
            self.times.push_back(time);
        }
    }

    fn frame_time(&self, line: &str) -> Option<FrameTime> {
        let (num, den) = self.time_base?;
        let time = |ticks: &str| {
            let ticks: i64 = ticks.parse().ok()?;
            Some(MediaTime::new(ticks.checked_mul(num)?, den))
        };
        Some(FrameTime {
            start: time(field(line, " pts:")?)?,
            duration: field(line, " duration:")
                .and_then(time)
                .filter(|length| *length > MediaTime::ZERO),
        })
    }

    pub fn next(&mut self) -> Option<FrameTime> {
        self.times.pop_front()
    }

    pub fn complaint(&self) -> Option<&str> {
        self.complaint.as_deref()
    }
}

fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(name)?;
    rest.trim_start().split([' ', ',']).next()
}

fn fraction(text: &str) -> Option<(i64, u32)> {
    let (num, den) = text.split_once('/')?;
    Some((num.parse().ok()?, den.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_come_out_in_order_whatever_the_pieces() {
        let text = "\
[Parsed_showinfo_1 @ 0x7f] config in time_base: 1/15360, frame_rate: 30/1
[Parsed_showinfo_1 @ 0x7f] n:   0 pts:   1024 pts_time:0.0666667 duration:    512 duration_time:0.0333333 fmt:yuv420p
[Parsed_showinfo_1 @ 0x7f]   side data - User Data Unregistered:
[h264 @ 0x7f] error while decoding MB 3 4
[Parsed_showinfo_1 @ 0x7f] n:   1 pts:   1536 pts_time:0.1 duration:      0 duration_time:0 fmt:yuv420p
";
        let mut times = FrameTimes::default();
        for piece in text.as_bytes().chunks(17) {
            times.read(std::str::from_utf8(piece).unwrap());
        }
        let first = times.next().unwrap();
        assert_eq!(first.start, MediaTime::new(1, 15));
        assert_eq!(first.duration, Some(MediaTime::new(1, 30)));
        assert_eq!(times.next().unwrap().duration, None);
        assert_eq!(times.next(), None);
        assert_eq!(
            times.complaint(),
            Some("[h264 @ 0x7f] error while decoding MB 3 4")
        );
    }
}
