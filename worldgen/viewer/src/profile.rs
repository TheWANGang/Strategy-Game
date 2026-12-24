//! `VIEWER_PROFILE=1`: every two seconds the window prints where its frames' time went. Unlike
//! `--perf` it times the app as it is played: its borders, panels, demo and screen. Waiting for
//! the GPU's times holds each frame up a little.

use web_time::Instant;

const EVERY_S: f64 = 2.0;

pub fn wanted() -> bool {
    std::env::var("VIEWER_PROFILE").is_ok_and(|v| v != "0")
}

pub struct Profile {
    since: Instant,
    frames: u32,
    size: [u32; 2],
    /// Half the view's width (m) at the first and the last frame.
    half_m: [f32; 2],
    /// The whole of the app's frame, the renderer's part of it, and the wait for the GPU (ms).
    app: f64,
    encode: f64,
    wait: f64,
    gpu: Vec<(&'static str, f64)>,
}

impl Default for Profile {
    fn default() -> Self {
        Self { since: Instant::now(), frames: 0, size: [0; 2], half_m: [0.0; 2], app: 0.0, encode: 0.0, wait: 0.0, gpu: Vec::new() }
    }
}

impl Profile {
    /// The world was drawn: `encode_ms` on the CPU, then `wait_ms` until `gpu`'s times were in.
    pub fn drawn(&mut self, size: [u32; 2], half_m: f32, encode_ms: f64, wait_ms: f64, gpu: Option<Vec<(&'static str, f64)>>) {
        self.size = size;
        self.half_m = [if self.half_m[0] == 0.0 { half_m } else { self.half_m[0] }, half_m];
        self.encode += encode_ms;
        self.wait += wait_ms;
        for (name, ms) in gpu.unwrap_or_default() {
            match self.gpu.iter_mut().find(|(n, _)| *n == name) {
                Some((_, sum)) => *sum += ms,
                None => self.gpu.push((name, ms)),
            }
        }
    }

    /// The app's frame is over, after `app_ms`.
    pub fn frame(&mut self, app_ms: f64) {
        self.app += app_ms;
        self.frames += 1;
        let s = self.since.elapsed().as_secs_f64();
        if s < EVERY_S {
            return;
        }
        let n = f64::from(self.frames);
        let [w, h] = self.size;
        let mut line = format!(
            "{:.1} fps ({:.1} ms) at {w}x{h}, zoom {:.0}-{:.0} m | app {:.1}, of it renderer {:.1}, waiting for GPU {:.1} | GPU:",
            n / s,
            s * 1000.0 / n,
            self.half_m[0],
            self.half_m[1],
            self.app / n,
            self.encode / n,
            self.wait / n,
        );
        for (name, ms) in self.gpu.iter().filter(|(_, ms)| ms / n >= 0.05) {
            line += &format!(" {name} {:.1}", ms / n);
        }
        println!("{line}");
        *self = Self::default();
    }
}
