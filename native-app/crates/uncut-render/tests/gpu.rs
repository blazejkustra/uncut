//! Several GPUs in one process, as the viewer, an export and tests have them.

use std::thread;

use uncut_render::Gpu;

const THREADS: usize = 8;
const ROUNDS: usize = 12;

fn open_name_and_close() {
    for _ in 0..ROUNDS {
        let gpu = Gpu::new().unwrap();
        for _ in 0..50 {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("a name for debuggers"),
                size: 64,
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, &[1; 64]);
        }
        gpu.queue.submit([]);
    }
}

#[test]
fn threads_open_and_close_them_at_the_same_time() {
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(open_name_and_close);
        }
    });
}
