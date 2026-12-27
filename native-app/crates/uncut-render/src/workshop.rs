use std::sync::Arc;

use bytemuck::Pod;
use uncut_media::Frame;
use wgpu::{CommandEncoder, SubmissionIndex, TextureView};

use crate::footage::Footage;
use crate::imports::Imports;
use crate::passes::{Before, Blend, Draw, Passes, Program, ReadyDraw, encode};
use crate::textures::{Sheet, Textures, WORKING};
use crate::tone::Tables;
use crate::{Gpu, PlaneImporter, RenderError};

/// The sigma that a blur keeps at least when its picture is halved first.
const SHARP: f64 = 1.25;

/// What every step of a picture needs: the GPU, its programs, its spare textures and the frames.
pub(crate) struct Workshop {
    pub gpu: Arc<Gpu>,
    pub passes: Passes,
    pub textures: Textures,
    pub tables: Tables,
    pub imports: Imports,
    /// The commands of the picture at hand.
    pub encoder: CommandEncoder,
    canvas: Option<Canvas>,
}

/// The draws on the canvas of the picture at hand. They wait until somebody reads it, as each pass
/// makes the GPU load and store all of it.
struct Canvas {
    view: TextureView,
    before: Before,
    waiting: Vec<ReadyDraw>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, bytemuck::Zeroable)]
struct BlurValues {
    way: [f32; 2],
    sigma: f32,
    ratio: f32,
}

impl Workshop {
    pub fn new(gpu: Arc<Gpu>, importer: Box<dyn PlaneImporter>) -> Self {
        Self {
            passes: Passes::new(&gpu.device),
            textures: Textures::default(),
            tables: Tables::default(),
            imports: Imports::new(importer),
            encoder: gpu.device.create_command_encoder(&Default::default()),
            canvas: None,
            gpu,
        }
    }

    pub fn begin(&mut self) {
        self.passes.begin();
        self.textures.begin();
        self.imports.begin();
    }

    /// From now on the draws on this picture wait for each other.
    pub fn gather_on(&mut self, canvas: &Sheet) {
        self.canvas = Some(Canvas {
            view: canvas.view.clone(),
            before: Before::Keep,
            waiting: Vec::new(),
        });
    }

    fn draw_waiting(&mut self) {
        let Some(canvas) = &mut self.canvas else {
            return;
        };
        if !canvas.waiting.is_empty() {
            encode(
                &mut self.encoder,
                &canvas.view,
                canvas.before,
                &canvas.waiting,
            );
            canvas.waiting.clear();
        }
    }

    pub fn submit(&mut self) -> SubmissionIndex {
        self.draw_waiting();
        self.canvas = None;
        self.passes.finish(&self.gpu.queue);
        let next = self.gpu.device.create_command_encoder(&Default::default());
        let done = std::mem::replace(&mut self.encoder, next);
        self.gpu.queue.submit([done.finish()])
    }

    pub fn draw<V: Pod>(&mut self, draw: &Draw<V>) {
        self.draw_graded(draw, None);
    }

    pub fn draw_graded<V: Pod>(&mut self, draw: &Draw<V>, grades: Option<&TextureView>) {
        let Some(ready) = self.passes.ready(draw, grades) else {
            return;
        };
        let canvas = self.canvas.as_ref().map(|canvas| &canvas.view);
        let is_on_canvas = canvas == Some(draw.to);
        let reads_canvas = draw.pictures.iter().any(|picture| canvas == Some(*picture));
        if reads_canvas || (is_on_canvas && draw.before != Before::Keep) {
            self.draw_waiting();
        }
        match &mut self.canvas {
            Some(canvas) if is_on_canvas => {
                if canvas.waiting.is_empty() {
                    canvas.before = draw.before;
                }
                canvas.waiting.push(ready);
            }
            _ => encode(&mut self.encoder, draw.to, draw.before, &[ready]),
        }
    }

    pub fn import(&mut self, frame: &Arc<Frame>) -> Result<Footage, RenderError> {
        self.imports.of(&self.gpu, frame)
    }

    pub fn lend(&mut self, size: (u32, u32)) -> Sheet {
        self.textures.lend(&self.gpu.device, size)
    }

    /// The picture half as large, so many times. Every pixel is the mean of those it stands for.
    pub fn halved(&mut self, sheet: &Sheet, times: u32) -> Sheet {
        let mut small = sheet.clone();
        for _ in 0..times {
            let size = (small.size.0.div_ceil(2), small.size.1.div_ceil(2));
            let values = BlurValues {
                way: [0.0; 2],
                sigma: 0.0,
                ratio: 0.0,
            };
            small = self.blur_pass(Program::Halve, &small, size, values);
        }
        small
    }

    /// The picture with a Gaussian blur, `sigma` in its own pixels.
    pub fn blurred(&mut self, sheet: &Sheet, sigma: f64) -> Sheet {
        self.softened(sheet, sigma, SHARP)
    }

    /// The same, halved only as long as the sigma stays at least `finest` of the small pixels.
    pub fn softened(&mut self, sheet: &Sheet, sigma: f64, finest: f64) -> Sheet {
        let halvings = halvings(sigma, finest);
        let mut small = self.halved(sheet, halvings);
        let own = sigma_left(sigma, halvings);
        for way in [[1.0, 0.0], [0.0, 1.0]] {
            let values = BlurValues {
                way,
                sigma: own as f32,
                ratio: 0.0,
            };
            let size = small.size;
            small = self.blur_pass(Program::Blur, &small, size, values);
        }
        if halvings == 0 {
            return small;
        }
        let values = BlurValues {
            way: [0.0; 2],
            sigma: 0.0,
            ratio: (1.0 / f64::from(1 << halvings)) as f32,
        };
        self.blur_pass(Program::Grow, &small, sheet.size, values)
    }

    fn blur_pass(
        &mut self,
        program: Program,
        from: &Sheet,
        size: (u32, u32),
        values: BlurValues,
    ) -> Sheet {
        let to = self.lend(size);
        self.draw(&Draw {
            program,
            values: &values,
            pictures: &[&from.view],
            volume: None,
            to: &to.view,
            format: WORKING,
            area: [0, 0, size.0, size.1],
            before: Before::EMPTY,
            blend: Blend::Replace,
        });
        to
    }
}

fn halvings(sigma: f64, finest: f64) -> u32 {
    let mut count = 0;
    let mut left = sigma;
    while left >= 2.0 * finest {
        left /= 2.0;
        count += 1;
    }
    count
}

/// The blur that the small picture still needs. Halving blurs a little, and so does the spline that
/// grows it again.
fn sigma_left(sigma: f64, halvings: u32) -> f64 {
    if halvings == 0 {
        return sigma;
    }
    let shrunk = f64::from(1_u32 << halvings).powi(2);
    let halved = (1.0 - 1.0 / shrunk) / 12.0;
    let grown = 1.0 / 3.0;
    (sigma * sigma / shrunk - halved - grown).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_blurs_keep_the_picture_whole() {
        assert_eq!(
            [0.5, 2.4, 2.5, 4.9, 5.0, 20.0].map(|sigma| halvings(sigma, SHARP)),
            [0, 0, 1, 1, 2, 4]
        );
    }

    #[test]
    fn there_is_always_a_blur_left_for_the_small_picture() {
        for sigma in [2.5, 3.0, 5.0, 40.0, 200.0] {
            assert!(sigma_left(sigma, halvings(sigma, SHARP)) > 1.0, "{sigma}");
        }
    }
}
