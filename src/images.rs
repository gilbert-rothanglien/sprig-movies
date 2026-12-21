use crate::config::app_data_dir;
use image::{GenericImageView, RgbaImage, imageops::FilterType};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImgKind {
    Poster,
    DetailPoster,
    HeroBackdrop,
    DetailBackdrop,
    EpisodeStill,
    Avatar,
}

/// Normalized-to-Box2 (in logical pixels relative to the target `Box2`) glass panel rect.
#[derive(Clone, Copy, Debug)]
pub struct GlassRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

#[derive(Clone)]
pub struct SourceImage {
    pub raw: Arc<RgbaImage>,
    pub kind: ImgKind,
}

#[derive(Clone)]
pub struct CoverFrame {
    pub w: u32,
    pub h: u32,
    pub bgra: Arc<[u8]>,
}

pub struct ImageReady {
    pub key: String,
    pub image: Option<SourceImage>,
}

#[derive(Clone)]
struct Job {
    key: String,
    url: String,
    kind: ImgKind,
}

type CoverKey = (String, u32, u32, u32);

pub struct ImageStore {
    sources: HashMap<String, SourceImage>,
    source_order: VecDeque<String>,
    covers: RefCell<HashMap<CoverKey, CoverFrame>>,
    cover_order: RefCell<VecDeque<CoverKey>>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    queue: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
    rx: mpsc::Receiver<ImageReady>,
    tx: mpsc::Sender<ImageReady>,
    started: bool,
    disk_dir: PathBuf,
}

const MAX_MEM_SOURCES: usize = 96;
const MAX_MEM_COVERS: usize = 128;

impl ImageStore {
    pub fn new() -> Self {
        let disk_dir = app_data_dir().join("img_cache");
        let _ = fs::create_dir_all(&disk_dir);
        let (tx, rx) = mpsc::channel();
        Self {
            sources: HashMap::new(),
            source_order: VecDeque::new(),
            covers: RefCell::new(HashMap::new()),
            cover_order: RefCell::new(VecDeque::new()),
            pending: HashSet::new(),
            failed: HashSet::new(),
            queue: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            rx,
            tx,
            started: false,
            disk_dir,
        }
    }

    pub fn start_workers(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.started {
            return;
        }
        self.started = true;
        for idx in 0..4 {
            let queue = self.queue.clone();
            let tx = self.tx.clone();
            let wake = wake.clone();
            let disk_dir = self.disk_dir.clone();
            let _ = std::thread::Builder::new()
                .name(format!("img-worker-{idx}"))
                .spawn(move || {
                    let agent = ureq::AgentBuilder::new()
                        .timeout_connect(Duration::from_secs(8))
                        .timeout_read(Duration::from_secs(12))
                        .timeout(Duration::from_secs(15))
                        .build();
                    loop {
                        let job = {
                            let Ok(mut q) = queue.0.lock() else {
                                return;
                            };
                            while q.is_empty() {
                                q = match queue.1.wait(q) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                            q.pop_front().unwrap()
                        };
                        let bytes = fetch_with_disk_cache(&agent, &disk_dir, &job.url);
                        let image = bytes.and_then(|raw| decode_source(&raw, job.kind));
                        if tx
                            .send(ImageReady {
                                key: job.key,
                                image,
                            })
                            .is_err()
                        {
                            return;
                        }
                        wake();
                    }
                });
        }
    }

    pub fn clear_disk_cache(&mut self) -> usize {
        self.sources.clear();
        self.source_order.clear();
        self.covers.borrow_mut().clear();
        self.cover_order.borrow_mut().clear();
        self.failed.clear();
        let mut removed = 0usize;
        if let Ok(entries) = fs::read_dir(&self.disk_dir) {
            for entry in entries.flatten() {
                if fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    pub fn disk_cache_summary(&self) -> String {
        let mut count = 0usize;
        let mut bytes = 0u64;
        if let Ok(entries) = fs::read_dir(&self.disk_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata()
                    && meta.is_file()
                {
                    count += 1;
                    bytes += meta.len();
                }
            }
        }
        let mb = bytes as f64 / (1024.0 * 1024.0);
        format!("{count} cached images  ·  {mb:.1} MB")
    }

    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            self.pending.remove(&msg.key);
            let Some(src) = msg.image else {
                self.failed.insert(msg.key);
                continue;
            };
            if !self.sources.contains_key(&msg.key) {
                self.source_order.push_back(msg.key.clone());
            }
            self.sources.insert(msg.key, src);
            while self.source_order.len() > MAX_MEM_SOURCES {
                if let Some(old) = self.source_order.pop_front() {
                    self.sources.remove(&old);
                }
            }
            changed = true;
        }
        changed
    }

    pub fn get_cover(&self, key: &str, target_w: f32, target_h: f32) -> Option<CoverFrame> {
        self.get_cover_with_glass(key, target_w, target_h, None)
    }

    /// Return a crisp premultiplied-BGRA cover-cropped frame matching the exact live `Box2`
    /// aspect ratio, with an optional pixel-locked semi-opaque smoked-glass panel blurred directly
    /// from the movie/series artwork behind it.
    pub fn get_cover_with_glass(
        &self,
        key: &str,
        target_w: f32,
        target_h: f32,
        glass: Option<GlassRect>,
    ) -> Option<CoverFrame> {
        let src = self.sources.get(key)?;
        let max_w = match src.kind {
            ImgKind::HeroBackdrop | ImgKind::DetailBackdrop => 1280.0,
            ImgKind::Poster | ImgKind::DetailPoster => 460.0,
            ImgKind::EpisodeStill => 320.0,
            ImgKind::Avatar => 140.0,
        };
        let scale = if target_w > max_w {
            max_w / target_w
        } else {
            1.0
        };
        let qw = (((target_w * scale).round().max(16.) as u32 + 3) / 4) * 4;
        let qh = (((target_h * scale).round().max(16.) as u32 + 3) / 4) * 4;
        let ghash = glass.map_or(0u32, |gr| {
            let a = (gr.x.round() as u32).wrapping_mul(73856093);
            let b = (gr.y.round() as u32).wrapping_mul(19349663);
            let c = (gr.w.round() as u32).wrapping_mul(83492791);
            let d = (gr.h.round() as u32).wrapping_mul(2654435761);
            a ^ b ^ c ^ d
        });
        let cache_key = (key.to_string(), qw, qh, ghash);

        if let Some(hit) = self.covers.borrow().get(&cache_key) {
            return Some(hit.clone());
        }

        let scaled_glass = glass.map(|gr| GlassRect {
            x: gr.x * scale,
            y: gr.y * scale,
            w: gr.w * scale,
            h: gr.h * scale,
            r: gr.r * scale,
        });
        let frame = render_cover(&src.raw, src.kind, qw, qh, scale, scaled_glass);
        let mut covers = self.covers.borrow_mut();
        let mut order = self.cover_order.borrow_mut();
        covers.insert(cache_key.clone(), frame.clone());
        order.push_back(cache_key);
        while order.len() > MAX_MEM_COVERS {
            if let Some(old) = order.pop_front() {
                covers.remove(&old);
            }
        }
        Some(frame)
    }

    pub fn request(&mut self, key: String, url: String, kind: ImgKind, high_priority: bool) {
        if self.sources.contains_key(&key)
            || self.pending.contains(&key)
            || self.failed.contains(&key)
        {
            return;
        }
        self.pending.insert(key.clone());
        let job = Job { key, url, kind };
        if let Ok(mut q) = self.queue.0.lock() {
            if high_priority {
                q.push_front(job);
            } else {
                q.push_back(job);
            }
            self.queue.1.notify_one();
        }
    }
}

fn cache_filename(url: &str) -> String {
    let mut hash: u64 = 14695981039346656037;
    for b in url.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("u-{hash:016x}.img")
}

fn fetch_with_disk_cache(agent: &ureq::Agent, disk_dir: &PathBuf, url: &str) -> Option<Vec<u8>> {
    let path = disk_dir.join(cache_filename(url));
    if let Ok(bytes) = fs::read(&path)
        && bytes.len() > 256
    {
        return Some(bytes);
    }
    let resp = agent.get(url).call().ok()?;
    let mut buf = Vec::new();
    use std::io::Read;
    resp.into_reader()
        .take(10 * 1024 * 1024)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > 256 {
        let _ = fs::write(&path, &buf);
        Some(buf)
    } else {
        None
    }
}

fn decode_source(raw: &[u8], kind: ImgKind) -> Option<SourceImage> {
    let img = image::load_from_memory(raw).ok()?;
    let (sw, sh) = img.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }
    let max_dim = match kind {
        ImgKind::HeroBackdrop | ImgKind::DetailBackdrop => 1280,
        ImgKind::Poster | ImgKind::DetailPoster => 520,
        ImgKind::EpisodeStill => 360,
        ImgKind::Avatar => 185,
    };
    let rgba = if sw > max_dim || sh > max_dim * 2 {
        img.resize(max_dim, max_dim * 2, FilterType::Triangle)
            .to_rgba8()
    } else {
        img.to_rgba8()
    };
    Some(SourceImage {
        raw: Arc::new(rgba),
        kind,
    })
}

fn rounded_rect_sdf(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
    let hx = w * 0.5;
    let hy = h * 0.5;
    let r = r.min(hx).min(hy);
    let qx = (px - hx).abs() - (hx - r);
    let qy = (py - hy).abs() - (hy - r);
    let out = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt();
    out + qx.max(qy).min(0.) - r
}

fn rounded_rect_alpha(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
    (0.5 - rounded_rect_sdf(px, py, w, h, r)).clamp(0.0, 1.0)
}

/// Clean 2-pass separable box blur (gentle & fast — zero muddy blob look).
fn blur_region_rgb(
    src: &[u8],
    w: u32,
    h: u32,
    rx: u32,
    ry: u32,
    rw: u32,
    rh: u32,
    radius: usize,
) -> (u32, u32, u32, u32, Vec<u8>) {
    let x0 = rx.min(w);
    let y0 = ry.min(h);
    let cw = rw.min(w - x0);
    let ch = rh.min(h - y0);
    if cw == 0 || ch == 0 {
        return (x0, y0, 0, 0, Vec::new());
    }
    let (cw_u, ch_u) = (cw as usize, ch as usize);
    let mut a = vec![0f32; cw_u * ch_u * 3];
    for y in 0..ch_u {
        for x in 0..cw_u {
            let si = (((y0 + y as u32) * w + (x0 + x as u32)) * 4) as usize;
            let di = (y * cw_u + x) * 3;
            a[di] = src[si] as f32;
            a[di + 1] = src[si + 1] as f32;
            a[di + 2] = src[si + 2] as f32;
        }
    }
    let mut b = vec![0f32; cw_u * ch_u * 3];
    let r = radius.max(1);
    for _ in 0..2 {
        blur_h(&a, &mut b, cw_u, ch_u, r);
        blur_v(&b, &mut a, cw_u, ch_u, r);
    }
    let out = a.into_iter().map(|v| v.round().clamp(0., 255.) as u8).collect();
    (x0, y0, cw, ch, out)
}

fn blur_h(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = y * w * 3;
        let (mut s0, mut s1, mut s2) = (0f32, 0f32, 0f32);
        for k in -(r as isize)..=(r as isize) {
            let cx = k.clamp(0, w as isize - 1) as usize;
            let i = row + cx * 3;
            s0 += src[i];
            s1 += src[i + 1];
            s2 += src[i + 2];
        }
        for x in 0..w {
            let di = row + x * 3;
            dst[di] = s0 * norm;
            dst[di + 1] = s1 * norm;
            dst[di + 2] = s2 * norm;
            let rem = (x as isize - r as isize).clamp(0, w as isize - 1) as usize;
            let add = (x as isize + r as isize + 1).clamp(0, w as isize - 1) as usize;
            let ri = row + rem * 3;
            let ai = row + add * 3;
            s0 += src[ai] - src[ri];
            s1 += src[ai + 1] - src[ri + 1];
            s2 += src[ai + 2] - src[ri + 2];
        }
    }
}

fn blur_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for x in 0..w {
        let (mut s0, mut s1, mut s2) = (0f32, 0f32, 0f32);
        for k in -(r as isize)..=(r as isize) {
            let cy = k.clamp(0, h as isize - 1) as usize;
            let i = (cy * w + x) * 3;
            s0 += src[i];
            s1 += src[i + 1];
            s2 += src[i + 2];
        }
        for y in 0..h {
            let di = (y * w + x) * 3;
            dst[di] = s0 * norm;
            dst[di + 1] = s1 * norm;
            dst[di + 2] = s2 * norm;
            let rem = (y as isize - r as isize).clamp(0, h as isize - 1) as usize;
            let add = (y as isize + r as isize + 1).clamp(0, h as isize - 1) as usize;
            let ri = (rem * w + x) * 3;
            let ai = (add * w + x) * 3;
            s0 += src[ai] - src[ri];
            s1 += src[ai + 1] - src[ri + 1];
            s2 += src[ai + 2] - src[ri + 2];
        }
    }
}

fn render_cover(
    src: &RgbaImage,
    kind: ImgKind,
    tw: u32,
    th: u32,
    scale: f32,
    glass: Option<GlassRect>,
) -> CoverFrame {
    let (sw, sh) = src.dimensions();
    let target_aspect = tw as f32 / th.max(1) as f32;
    let src_aspect = sw as f32 / sh.max(1) as f32;
    let (cw, ch, cx, cy) = if src_aspect > target_aspect {
        let cw = (sh as f32 * target_aspect).round().max(1.) as u32;
        (cw.min(sw), sh, (sw.saturating_sub(cw)) / 2, 0)
    } else {
        let ch = (sw as f32 / target_aspect).round().max(1.) as u32;
        let y_bias = if matches!(
            kind,
            ImgKind::Avatar | ImgKind::HeroBackdrop | ImgKind::DetailBackdrop
        ) {
            (sh.saturating_sub(ch)) / 6
        } else {
            (sh.saturating_sub(ch)) / 2
        };
        (sw, ch.min(sh), 0, y_bias)
    };

    let cropped = src.view(cx, cy, cw, ch).to_image();
    let resized = image::imageops::resize(&cropped, tw, th, FilterType::Triangle);
    let raw = resized.as_raw();

    let radius = match kind {
        ImgKind::Poster | ImgKind::DetailPoster => 14.0 * scale,
        ImgKind::HeroBackdrop | ImgKind::DetailBackdrop => 18.0 * scale,
        ImgKind::EpisodeStill => 8.0 * scale,
        ImgKind::Avatar => tw as f32 * 0.5,
    };

    // Precompute semi-opaque smoked-glass blur strictly for the live glass panel region.
    let poster_bar_y = ((th as f32 - 58.0 * scale).max(th as f32 * 0.66)).round() as u32;
    let blur_data = match kind {
        ImgKind::Poster => Some(blur_region_rgb(
            raw,
            tw,
            th,
            0,
            poster_bar_y,
            tw,
            th.saturating_sub(poster_bar_y),
            5,
        )),
        ImgKind::HeroBackdrop | ImgKind::DetailBackdrop => glass.map(|gr| {
            blur_region_rgb(
                raw,
                tw,
                th,
                gr.x.max(0.).floor() as u32,
                gr.y.max(0.).floor() as u32,
                gr.w.max(0.).ceil() as u32,
                gr.h.max(0.).ceil() as u32,
                6,
            )
        }),
        ImgKind::DetailPoster | ImgKind::EpisodeStill | ImgKind::Avatar => None,
    };

    let mut bgra = vec![0u8; (tw * th * 4) as usize];
    for y in 0..th {
        let ny = y as f32 / (th as f32 - 1.).max(1.);
        for x in 0..tw {
            let si = ((y * tw + x) * 4) as usize;
            let mut r = raw[si] as f32;
            let mut g = raw[si + 1] as f32;
            let mut b = raw[si + 2] as f32;
            let mut a = raw[si + 3] as f32 / 255.0;

            match kind {
                ImgKind::Poster => {
                    if let Some((bx0, by0, bw, bh, ref buf)) = blur_data
                        && y >= by0
                        && y < by0 + bh
                        && x >= bx0
                        && x < bx0 + bw
                    {
                        let bi = (((y - by0) * bw + (x - bx0)) * 3) as usize;
                        // Semi-opaque smoked dark glass (~80% #0c111b) letting subtle artwork hue bleed through!
                        let tint = 0.78;
                        let mut gr = buf[bi] as f32 * (1.0 - tint) + 12.0 * tint;
                        let mut gg = buf[bi + 1] as f32 * (1.0 - tint) + 17.0 * tint;
                        let mut gb = buf[bi + 2] as f32 * (1.0 - tint) + 27.0 * tint;
                        // Delicate white sheen at top of bar + crisp 1px glass separator
                        let ly = (y - by0) as f32;
                        if ly < 1.3 {
                            gr = gr * 0.80 + 235.0 * 0.20;
                            gg = gg * 0.80 + 243.0 * 0.20;
                            gb = gb * 0.80 + 255.0 * 0.20;
                        } else if ly < 14.0 {
                            let s = (1.0 - ly / 14.0) * 0.05;
                            gr += (255.0 - gr) * s;
                            gg += (255.0 - gg) * s;
                            gb += (255.0 - gb) * s;
                        }
                        r = gr;
                        g = gg;
                        b = gb;
                    }
                    // Subtle inner specular border
                    let sdf = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, tw as f32, th as f32, radius);
                    let rim = ((sdf + 1.3) / 1.3).clamp(0.0, 1.0).powf(2.0) * (0.10 + (1.0 - ny) * 0.14);
                    r = r * (1.0 - rim) + 235.0 * rim;
                    g = g * (1.0 - rim) + 243.0 * rim;
                    b = b * (1.0 - rim) + 255.0 * rim;
                }
                ImgKind::DetailPoster => {
                    let sdf = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, tw as f32, th as f32, radius);
                    let rim = ((sdf + 1.4) / 1.4).clamp(0.0, 1.0).powf(2.0) * (0.14 + (1.0 - ny) * 0.20);
                    r = r * (1.0 - rim) + 235.0 * rim;
                    g = g * (1.0 - rim) + 243.0 * rim;
                    b = b * (1.0 - rim) + 255.0 * rim;
                }
                ImgKind::HeroBackdrop | ImgKind::DetailBackdrop => {
                    // Clean gentle cinematic vignette (keeps sharp art bright & clear!)
                    let bottom = ((ny - 0.55) / 0.45).clamp(0.0, 1.0).powf(1.6) * 0.48;
                    let top = (1.0 - (ny / 0.18).clamp(0.0, 1.0)) * 0.16;
                    let vig = (bottom + top + if kind == ImgKind::DetailBackdrop { 0.18 } else { 0.06 }).clamp(0.0, 0.72);
                    r = r * (1.0 - vig) + 9.0 * vig;
                    g = g * (1.0 - vig) + 12.0 * vig;
                    b = b * (1.0 - vig) + 18.0 * vig;

                    // Pixel-locked semi-opaque smoked dark glass panel!
                    if let (Some(gr), Some((bx0, by0, bw, bh, buf))) = (glass, &blur_data)
                        && x >= *bx0
                        && x < bx0 + bw
                        && y >= *by0
                        && y < by0 + bh
                    {
                        let lx = x as f32 + 0.5 - gr.x;
                        let ly = y as f32 + 0.5 - gr.y;
                        let sdf = rounded_rect_sdf(lx, ly, gr.w, gr.h, gr.r);
                        let gm = (0.5 - sdf).clamp(0.0, 1.0);
                        if gm > 0.0 {
                            let bi = (((y - by0) * bw + (x - bx0)) * 3) as usize;
                            // Semi-opaque (~77%) dark smoked obsidian glass — super legible, calm, modern!
                            let tint = 0.77;
                            let mut pr = buf[bi] as f32 * (1.0 - tint) + 13.0 * tint;
                            let mut pg = buf[bi + 1] as f32 * (1.0 - tint) + 18.0 * tint;
                            let mut pb = buf[bi + 2] as f32 * (1.0 - tint) + 29.0 * tint;

                            // Delicate top sheen inside the smoked glass
                            let lny = (ly / gr.h.max(1.)).clamp(0., 1.);
                            let sheen = (1.0 - lny).powf(2.4) * 0.07;
                            pr += (255.0 - pr) * sheen;
                            pg += (255.0 - pg) * sheen;
                            pb += (255.0 - pb) * sheen;

                            // Crisp thin white-alpha inner rim (brighter along top edge)
                            let rim = ((sdf + 1.35) / 1.35).clamp(0.0, 1.0).powf(2.0) * (0.09 + (1.0 - lny) * 0.16);
                            pr = pr * (1.0 - rim) + 235.0 * rim;
                            pg = pg * (1.0 - rim) + 244.0 * rim;
                            pb = pb * (1.0 - rim) + 255.0 * rim;

                            r = r * (1.0 - gm) + pr * gm;
                            g = g * (1.0 - gm) + pg * gm;
                            b = b * (1.0 - gm) + pb * gm;
                        }
                    }

                    // Outer crisp glass rim
                    let sdf = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, tw as f32, th as f32, radius);
                    let rim = ((sdf + 1.4) / 1.4).clamp(0.0, 1.0).powf(2.0) * (0.10 + (1.0 - ny) * 0.14);
                    r = r * (1.0 - rim) + 235.0 * rim;
                    g = g * (1.0 - rim) + 244.0 * rim;
                    b = b * (1.0 - rim) + 255.0 * rim;
                }
                ImgKind::EpisodeStill => {}
                ImgKind::Avatar => {}
            }

            let mask = if kind == ImgKind::Avatar {
                let dx = x as f32 + 0.5 - tw as f32 * 0.5;
                let dy = y as f32 + 0.5 - th as f32 * 0.5;
                (tw as f32 * 0.5 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
            } else {
                rounded_rect_alpha(x as f32 + 0.5, y as f32 + 0.5, tw as f32, th as f32, radius)
            };
            a *= mask;

            bgra[si] = (b * a).round().clamp(0., 255.) as u8;
            bgra[si + 1] = (g * a).round().clamp(0., 255.) as u8;
            bgra[si + 2] = (r * a).round().clamp(0., 255.) as u8;
            bgra[si + 3] = (a * 255.0).round().clamp(0., 255.) as u8;
        }
    }

    CoverFrame {
        w: tw,
        h: th,
        bgra: Arc::from(bgra),
    }
}
