/// Makes a steady row of frames from pictures that come when something changes. Each frame shows
/// the picture that was there at its moment.
pub struct PictureLine<T> {
    fps: f64,
    now: Option<T>,
    written: u64,
}

impl<T> PictureLine<T> {
    pub fn new(fps: f64) -> Self {
        Self {
            fps,
            now: None,
            written: 0,
        }
    }

    pub fn has_picture(&self) -> bool {
        self.now.is_some()
    }

    /// How many frames there are.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// The frames that begin before `seconds` of the take, with the picture they show. Before a
    /// new picture they show the old one.
    pub fn frames_before(&mut self, seconds: f64) -> Option<(&T, std::ops::Range<u64>)> {
        let picture = self.now.as_ref()?;
        let end = (seconds * self.fps - 1e-6).ceil().max(0.0) as u64;
        let from = self.written;
        self.written = from.max(end);
        Some((picture, from..self.written))
    }

    pub fn show(&mut self, picture: T) {
        self.now = Some(picture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_shows_the_picture_of_its_moment() {
        let mut line = PictureLine::new(10.0);
        assert!(line.frames_before(1.0).is_none());
        line.show('a');
        assert_eq!(line.frames_before(0.0), Some((&'a', 0..0)));
        assert_eq!(line.frames_before(0.25), Some((&'a', 0..3)));
        line.show('b');
        assert_eq!(line.frames_before(0.3), Some((&'b', 3..3)));
        assert_eq!(line.frames_before(1.0), Some((&'b', 3..10)));
        assert_eq!(line.written(), 10);
    }
}
