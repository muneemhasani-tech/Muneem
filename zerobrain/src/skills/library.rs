//! MRA's own picture library for the designs (28 Dec 2026). Every picture in it can be posted, and each one keeps
//! where it came from and its licence, so a post never carries a picture MRA may not use.
//!
//! Where pictures come from:
//! - his own photos: sent to the bot with the caption "library <words>", or dropped in the library's inbox folder
//!   (for many at once); they are his, so they need no credit;
//! - free-licence stock he picks: ZeroBrain searches Openverse (no key needed) and Pexels (with a free key),
//!   shows him the pictures, and keeps only the ones he taps; only licences that allow commercial use and
//!   changes are offered (CC0, public domain, CC BY, the Pexels licence), and CC BY ones get their credit line in
//!   the post text;
//! - Pinterest pins are other people's pictures, so they are never kept or posted: they are style references.
//!   The layouts in design.rs follow his saved pins (editorial photo posters, halftone collage with one accent
//!   colour, navy fabric, warm film grade); a pin link he sends is kept as a link in style.md for later review.
//!
//! Pictures are kept as JPEG, at most 2160 px on the long side, in `<skill>/library/pics/`, with `library.json`.

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_SIDE: u32 = 2160;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// His own photo or footage still.
    Own,
    /// Free-licence stock he picked.
    Stock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pic {
    pub id: u32,
    /// File name inside pics/.
    pub file: String,
    pub source: Source,
    /// "own", "CC0", "public domain", "CC BY 4.0", "Pexels licence"
    pub licence: String,
    /// The credit line the licence asks for ("" when none is needed).
    #[serde(default)]
    pub credit: String,
    /// Where it came from (the stock page), for checking the licence later.
    #[serde(default)]
    pub link: String,
    pub tags: Vec<String>,
    pub w: u32,
    pub h: u32,
    pub added: String,
    #[serde(default)]
    pub used: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    next: u32,
    pics: Vec<Pic>,
}

pub struct Library {
    dir: PathBuf,
    idx: Index,
}

/// Words that say nothing about a picture.
const STOP: &[&str] = &[
    "a", "an", "the", "of", "in", "on", "and", "with", "for", "to", "at", "my", "our", "photo",
    "picture", "image", "img", "jpg", "jpeg", "png", "library", "dsc", "whatsapp",
];

/// Lower-case words of 2+ letters, no numbers-only words, no filler.
pub fn tags_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if w.len() < 2
            || w.chars().all(|c| c.is_ascii_digit())
            || STOP.contains(&w)
            || out.iter().any(|x| x == w)
        {
            continue;
        }
        out.push(w.to_string());
    }
    out.truncate(12);
    out
}

/// Is a caption a request to keep the photo ("library", "/library", "library bashundhara night")?
pub fn is_library_caption(t: &str) -> bool {
    let t = t.trim().trim_start_matches('/').to_lowercase();
    t == "library" || t.starts_with("library ")
}

impl Library {
    pub fn open(skill_dir: &Path) -> Library {
        let dir = skill_dir.join("library");
        let idx = std::fs::read(dir.join("library.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Library { dir, idx }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn inbox(&self) -> PathBuf {
        self.dir.join("inbox")
    }
    pub fn pics(&self) -> &[Pic] {
        &self.idx.pics
    }
    pub fn path_of(&self, p: &Pic) -> PathBuf {
        self.dir.join("pics").join(&p.file)
    }
    fn save(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("library.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.idx)?)?;
        std::fs::rename(&tmp, self.dir.join("library.json"))?;
        Ok(())
    }

    /// Keep a picture (JPEG or PNG bytes): resized to MAX_SIDE at most, saved as JPEG, recorded with its licence.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        bytes: &[u8],
        source: Source,
        licence: &str,
        credit: &str,
        link: &str,
        tags: Vec<String>,
        today: &str,
    ) -> Result<Pic> {
        let img = decode(bytes)?;
        let img = img.fit(MAX_SIDE);
        self.idx.next += 1;
        let id = self.idx.next;
        let file = format!("{id:04}.jpg");
        std::fs::create_dir_all(self.dir.join("pics"))?;
        std::fs::write(self.dir.join("pics").join(&file), img.jpeg(90)?)?;
        let p = Pic {
            id,
            file,
            source,
            licence: licence.into(),
            credit: credit.into(),
            link: link.into(),
            tags,
            w: img.w,
            h: img.h,
            added: today.into(),
            used: 0,
        };
        self.idx.pics.push(p.clone());
        self.save()?;
        Ok(p)
    }

    /// Every picture in the inbox folder becomes his own photo, tagged from its file name, then leaves the inbox.
    pub fn take_inbox(&mut self, today: &str) -> Result<(Vec<Pic>, Vec<String>)> {
        let inbox = self.inbox();
        std::fs::create_dir_all(&inbox)?;
        let mut files: Vec<PathBuf> = std::fs::read_dir(&inbox)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| ["jpg", "jpeg", "png"].contains(&x.to_lowercase().as_str()))
            })
            .collect();
        files.sort();
        let (mut added, mut skipped) = (Vec::new(), Vec::new());
        for f in files {
            let name = f
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            match std::fs::read(&f)
                .map_err(anyhow::Error::from)
                .and_then(|b| {
                    self.add(
                        &b,
                        Source::Own,
                        "own",
                        "",
                        "",
                        tags_of(&name.replace(['_', '-'], " ")),
                        today,
                    )
                }) {
                Ok(p) => {
                    let _ = std::fs::remove_file(&f);
                    added.push(p);
                }
                Err(e) => skipped.push(format!(
                    "{}: {e}",
                    f.file_name().and_then(|n| n.to_str()).unwrap_or("?")
                )),
            }
        }
        Ok((added, skipped))
    }

    pub fn forget(&mut self, id: u32) -> Result<Pic> {
        let i = self
            .idx
            .pics
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| anyhow!("there is no picture #{id}"))?;
        let p = self.idx.pics.remove(i);
        let _ = std::fs::remove_file(self.path_of(&p));
        self.save()?;
        Ok(p)
    }

    pub fn retag(&mut self, id: u32, tags: Vec<String>) -> Result<()> {
        let p = self
            .idx
            .pics
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| anyhow!("there is no picture #{id}"))?;
        p.tags = tags;
        self.save()
    }

    /// The best picture for these words, skipping `taken`: most shared tags, his own photos first, then the least
    /// used. None when no picture shares a word (a text-only page is better than an unrelated photo).
    pub fn pick(&self, words: &[String], taken: &[u32]) -> Option<&Pic> {
        let words: Vec<String> = words.iter().flat_map(|w| tags_of(w)).collect();
        self.idx
            .pics
            .iter()
            .filter(|p| !taken.contains(&p.id))
            .map(|p| {
                (
                    p.tags
                        .iter()
                        .filter(|t| {
                            words.iter().any(|w| {
                                w == *t
                                    || (w.len() > 3 && t.starts_with(w.as_str()))
                                    || (t.len() > 3 && w.starts_with(t.as_str()))
                            })
                        })
                        .count(),
                    p,
                )
            })
            .filter(|(n, _)| *n > 0)
            .max_by_key(|(n, p)| {
                (
                    *n,
                    p.source == Source::Own,
                    std::cmp::Reverse(p.used),
                    std::cmp::Reverse(p.id),
                )
            })
            .map(|(_, p)| p)
    }

    pub fn mark_used(&mut self, ids: &[u32]) -> Result<()> {
        for p in self.idx.pics.iter_mut().filter(|p| ids.contains(&p.id)) {
            p.used += 1;
        }
        self.save()
    }

    pub fn summary(&self) -> String {
        let own = self
            .idx
            .pics
            .iter()
            .filter(|p| p.source == Source::Own)
            .count();
        let stock = self.idx.pics.len() - own;
        let mut tags: std::collections::BTreeMap<&str, usize> = Default::default();
        for p in &self.idx.pics {
            for t in &p.tags {
                *tags.entry(t.as_str()).or_default() += 1;
            }
        }
        let mut top: Vec<(&str, usize)> = tags.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let top: Vec<String> = top
            .iter()
            .take(10)
            .map(|(t, n)| format!("{t} ({n})"))
            .collect();
        format!(
            "📚 MRA picture library: {} pictures, {own} your own and {stock} free-licence stock.{}",
            self.idx.pics.len(),
            if top.is_empty() {
                String::new()
            } else {
                format!("\nMost used words: {}", top.join(", "))
            }
        )
    }
}

/// The caption line for pictures whose licence asks for credit, or "" when none does.
pub fn credit_line(pics: &[&Pic]) -> String {
    let c: Vec<String> = pics
        .iter()
        .filter(|p| !p.credit.is_empty())
        .map(|p| p.credit.clone())
        .collect();
    if c.is_empty() {
        String::new()
    } else {
        format!("Photos: {}", c.join("; "))
    }
}

// ---------- free-licence stock ----------

/// A picture offered by a stock search, before he keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub url: String,
    pub thumb: String,
    pub page: String,
    pub licence: String,
    pub credit: String,
    pub title: String,
    pub w: u32,
    pub h: u32,
}

/// The licences MRA may use for a post (commercial use, and changes like a crop and text on top):
/// Some(credit needed?) or None. NC (non-commercial), ND (no changes) and SA (share-alike) are left out.
pub fn usable_licence(code: &str) -> Option<bool> {
    match code.to_lowercase().as_str() {
        "cc0" | "pdm" => Some(false),
        "by" => Some(true),
        _ => None,
    }
}

pub fn openverse_url(words: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    format!(
        "https://api.openverse.org/v1/images/?q={q}&license=cc0,pdm,by&mature=false&page_size=12"
    )
}

/// Openverse's answer to a list of usable pictures (licence checked again here, whatever the query asked).
pub fn parse_openverse(v: &serde_json::Value) -> Vec<Found> {
    let mut out = Vec::new();
    for r in v["results"].as_array().into_iter().flatten() {
        let code = r["license"].as_str().unwrap_or("");
        let Some(needs_credit) = usable_licence(code) else {
            continue;
        };
        let ver = r["license_version"].as_str().unwrap_or("");
        let licence = match code {
            "cc0" => "CC0".to_string(),
            "pdm" => "public domain".to_string(),
            _ => format!("CC BY {ver}").trim().to_string(),
        };
        let creator = r["creator"].as_str().unwrap_or("").trim();
        let url = r["url"].as_str().unwrap_or("").to_string();
        if !url.starts_with("https://") {
            continue;
        }
        out.push(Found {
            thumb: r["thumbnail"].as_str().unwrap_or(&url).to_string(),
            url,
            page: r["foreign_landing_url"].as_str().unwrap_or("").to_string(),
            credit: if needs_credit {
                format!(
                    "{} ({licence})",
                    if creator.is_empty() {
                        "unknown author"
                    } else {
                        creator
                    }
                )
            } else {
                String::new()
            },
            licence,
            title: r["title"].as_str().unwrap_or("").chars().take(80).collect(),
            w: r["width"].as_u64().unwrap_or(0) as u32,
            h: r["height"].as_u64().unwrap_or(0) as u32,
        });
    }
    out
}

pub fn pexels_url(words: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
    format!("https://api.pexels.com/v1/search?query={q}&per_page=12&orientation=portrait")
}

/// Pexels pictures may be used for free, changed, with no credit needed (pexels.com/license).
pub fn parse_pexels(v: &serde_json::Value) -> Vec<Found> {
    let mut out = Vec::new();
    for r in v["photos"].as_array().into_iter().flatten() {
        let url = r["src"]["large2x"]
            .as_str()
            .or(r["src"]["original"].as_str())
            .unwrap_or("")
            .to_string();
        if !url.starts_with("https://") {
            continue;
        }
        out.push(Found {
            thumb: r["src"]["medium"].as_str().unwrap_or(&url).to_string(),
            url,
            page: r["url"].as_str().unwrap_or("").to_string(),
            licence: "Pexels licence".into(),
            credit: String::new(),
            title: r["alt"].as_str().unwrap_or("").chars().take(80).collect(),
            w: r["width"].as_u64().unwrap_or(0) as u32,
            h: r["height"].as_u64().unwrap_or(0) as u32,
        });
    }
    out
}

/// Search the free-licence stock: Openverse always (no key), Pexels too when PEXELS_API_KEY is set.
pub async fn search(
    http: &reqwest::Client,
    words: &str,
    pexels_key: Option<&str>,
) -> Result<Vec<Found>> {
    let mut out = Vec::new();
    let mut errs = Vec::new();
    match http
        .get(openverse_url(words))
        .header("user-agent", "zerobrain-library")
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => {
            out.extend(parse_openverse(&r.json().await.unwrap_or_default()))
        }
        Ok(r) => errs.push(format!("Openverse answered {}", r.status())),
        Err(e) => errs.push(format!("Openverse: {}", e.without_url())),
    }
    if let Some(k) = pexels_key.filter(|k| !k.trim().is_empty()) {
        match http
            .get(pexels_url(words))
            .header("authorization", k.trim())
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {
                out.extend(parse_pexels(&r.json().await.unwrap_or_default()))
            }
            Ok(r) => errs.push(format!("Pexels answered {}", r.status())),
            Err(e) => errs.push(format!("Pexels: {}", e.without_url())),
        }
    }
    if out.is_empty() && !errs.is_empty() {
        bail!("the free photo search did not answer ({})", errs.join("; "));
    }
    // portrait and square first: posts are 4:5
    out.sort_by_key(|f| {
        if f.w > 0 && f.h > 0 && f.h * 10 >= f.w * 9 {
            0
        } else {
            1
        }
    });
    Ok(out)
}

/// One picture's bytes (https only, at most 20 MB).
pub async fn fetch(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        bail!("only https pictures are fetched");
    }
    let r = http
        .get(url)
        .header("user-agent", "zerobrain-library")
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| anyhow!("download failed: {}", e.without_url()))?;
    if !r.status().is_success() {
        bail!("the picture's site answered {}", r.status());
    }
    let b = r
        .bytes()
        .await
        .map_err(|e| anyhow!("download failed: {}", e.without_url()))?;
    if b.len() > 20_000_000 {
        bail!("the picture is over 20 MB");
    }
    Ok(b.to_vec())
}

/// The last search's results, so "Keep 3" knows which picture he meant.
pub fn save_found(skill_dir: &Path, words: &str, found: &[Found]) -> Result<()> {
    let dir = skill_dir.join("library");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("found.json"),
        serde_json::to_vec(&serde_json::json!({"words": words, "found": found}))?,
    )?;
    Ok(())
}
pub fn load_found(skill_dir: &Path) -> Result<(String, Vec<Found>)> {
    let v: serde_json::Value = serde_json::from_slice(
        &std::fs::read(skill_dir.join("library").join("found.json"))
            .map_err(|_| anyhow!("search for pictures first"))?,
    )?;
    Ok((
        v["words"].as_str().unwrap_or("").to_string(),
        serde_json::from_value(v["found"].clone())?,
    ))
}

// ---------- pixels ----------

/// An RGB picture in memory.
#[derive(Clone)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<u8>,
}

pub fn decode(bytes: &[u8]) -> Result<Img> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
        let mut d = zune_jpeg::JpegDecoder::new_with_options(
            std::io::Cursor::new(bytes),
            DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB),
        );
        let rgb = d
            .decode()
            .map_err(|e| anyhow!("the JPEG could not be read: {e:?}"))?;
        let info = d.info().ok_or_else(|| anyhow!("the JPEG has no size"))?;
        let (w, h) = (info.width as u32, info.height as u32);
        if rgb.len() != (w * h * 3) as usize {
            bail!("the JPEG is in a colour format I can't read");
        }
        return Ok(Img { w, h, rgb });
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let p = resvg::tiny_skia::Pixmap::decode_png(bytes)
            .map_err(|e| anyhow!("the PNG could not be read: {e}"))?;
        let mut rgb = Vec::with_capacity((p.width() * p.height() * 3) as usize);
        for c in p.pixels() {
            let c = c.demultiply();
            // transparent parts become white, like paper
            let a = c.alpha() as u32;
            for v in [c.red(), c.green(), c.blue()] {
                rgb.push(((v as u32 * a + 255 * (255 - a)) / 255) as u8);
            }
        }
        return Ok(Img {
            w: p.width(),
            h: p.height(),
            rgb,
        });
    }
    bail!("only JPEG and PNG pictures can be kept (send photos as photos, not HEIC files)")
}

impl Img {
    /// Shrunk so the long side is at most `max` (box filter); unchanged if already small enough.
    pub fn fit(self, max: u32) -> Img {
        let long = self.w.max(self.h);
        if long <= max {
            return self;
        }
        let (nw, nh) = (
            (self.w as u64 * max as u64 / long as u64).max(1) as u32,
            (self.h as u64 * max as u64 / long as u64).max(1) as u32,
        );
        self.resize(nw, nh)
    }

    pub fn resize(&self, nw: u32, nh: u32) -> Img {
        let mut out = vec![0u8; (nw * nh * 3) as usize];
        for y in 0..nh {
            let (y0, y1) = (
                (y as u64 * self.h as u64 / nh as u64) as u32,
                (((y + 1) as u64 * self.h as u64).div_ceil(nh as u64) as u32).min(self.h),
            );
            for x in 0..nw {
                let (x0, x1) = (
                    (x as u64 * self.w as u64 / nw as u64) as u32,
                    (((x + 1) as u64 * self.w as u64).div_ceil(nw as u64) as u32).min(self.w),
                );
                let mut acc = [0u64; 3];
                let mut n = 0u64;
                for yy in y0..y1.max(y0 + 1) {
                    for xx in x0..x1.max(x0 + 1) {
                        let i = ((yy.min(self.h - 1) * self.w + xx.min(self.w - 1)) * 3) as usize;
                        for c in 0..3 {
                            acc[c] += self.rgb[i + c] as u64;
                        }
                        n += 1;
                    }
                }
                let o = ((y * nw + x) * 3) as usize;
                for c in 0..3 {
                    out[o + c] = (acc[c] / n.max(1)) as u8;
                }
            }
        }
        Img {
            w: nw,
            h: nh,
            rgb: out,
        }
    }

    /// The middle part with this shape (w:h), like a photo cropped to fill a frame.
    pub fn crop_to(&self, aw: u32, ah: u32) -> Img {
        let target = aw as f64 / ah as f64;
        let cur = self.w as f64 / self.h as f64;
        let (cw, ch) = if cur > target {
            (((self.h as f64) * target) as u32, self.h)
        } else {
            (self.w, ((self.w as f64) / target) as u32)
        };
        let (ox, oy) = ((self.w - cw) / 2, (self.h - ch) / 2);
        let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
        for y in oy..oy + ch {
            let s = ((y * self.w + ox) * 3) as usize;
            rgb.extend_from_slice(&self.rgb[s..s + (cw * 3) as usize]);
        }
        Img { w: cw, h: ch, rgb }
    }

    pub fn jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, quality)
            .encode(
                &self.rgb,
                self.w as u16,
                self.h as u16,
                jpeg_encoder::ColorType::Rgb,
            )
            .map_err(|e| anyhow!("jpeg: {e}"))?;
        Ok(out)
    }

    /// How bright the photo is on average, 0 (black) to 1 (white).
    pub fn brightness(&self) -> f32 {
        let n = (self.w * self.h).max(1);
        let step = (n / 4000).max(1);
        let (mut sum, mut k) = (0.0f32, 0u32);
        let mut i = 0;
        while i < n {
            sum += self.luma(i % self.w, i / self.w);
            k += 1;
            i += step;
        }
        sum / k.max(1) as f32
    }

    fn luma(&self, x: u32, y: u32) -> f32 {
        let i = ((y * self.w + x) * 3) as usize;
        (0.2126 * self.rgb[i] as f32
            + 0.7152 * self.rgb[i + 1] as f32
            + 0.0722 * self.rgb[i + 2] as f32)
            / 255.0
    }
}

/// Halftone dots for the collage look in his saved pins: the photo cropped to fill (x, y, w, h), drawn as dots of
/// `ink` on whatever lies under it, a dot per `cell` points, bigger where the photo is darker. Returns SVG.
pub fn halftone_svg(img: &Img, x: f32, y: f32, w: f32, h: f32, cell: f32, ink: &str) -> String {
    let cols = (w / cell).floor().max(1.0) as u32;
    let rows = (h / cell).floor().max(1.0) as u32;
    let small = img.crop_to(cols, rows).resize(cols, rows);
    // stretch the contrast, so a dull photo still has light and dark dots
    let (mut lo, mut hi) = (1.0f32, 0.0f32);
    for yy in 0..rows {
        for xx in 0..cols {
            let l = small.luma(xx, yy);
            lo = lo.min(l);
            hi = hi.max(l);
        }
    }
    let span = (hi - lo).max(0.05);
    let mut s = format!("<g fill=\"{ink}\">");
    for yy in 0..rows {
        for xx in 0..cols {
            let dark = 1.0 - (small.luma(xx, yy) - lo) / span;
            let r = cell * 0.62 * dark.clamp(0.0, 1.0).sqrt();
            if r < 0.35 {
                continue;
            }
            let shift = if yy % 2 == 1 { cell / 2.0 } else { 0.0 };
            let cx = x + xx as f32 * cell + cell / 2.0 + shift;
            if cx > x + w {
                continue;
            }
            s.push_str(&format!(
                "<circle cx=\"{cx:.1}\" cy=\"{:.1}\" r=\"{r:.2}\"/>",
                y + yy as f32 * cell + cell / 2.0
            ));
        }
    }
    s.push_str("</g>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 255) as u8, 80, 160])
            .collect();
        Img { w, h, rgb }.jpeg(80).unwrap()
    }

    #[test]
    fn a_kept_photo_is_shrunk_recorded_and_found_by_its_words() {
        let d = tempfile::tempdir().unwrap();
        let mut lib = Library::open(d.path());
        let p = lib
            .add(
                &jpeg(3000, 4000),
                Source::Own,
                "own",
                "",
                "",
                tags_of("Bashundhara building at night"),
                "2026-12-28",
            )
            .unwrap();
        assert_eq!((p.w, p.h), (1620, 2160));
        assert_eq!(p.tags, vec!["bashundhara", "building", "night"]);
        let s = lib
            .add(
                &jpeg(800, 600),
                Source::Stock,
                "CC BY 4.0",
                "Ana (CC BY 4.0)",
                "https://example.org/p",
                tags_of("house keys hand"),
                "2026-12-28",
            )
            .unwrap();
        let lib = Library::open(d.path());
        assert_eq!(lib.pics().len(), 2, "kept on disk");
        assert_eq!(
            lib.pick(&["night buildings".into()], &[]).unwrap().id,
            p.id,
            "buildings matches building"
        );
        assert_eq!(lib.pick(&["keys".into()], &[]).unwrap().id, s.id);
        assert!(
            lib.pick(&["lawyer".into()], &[]).is_none(),
            "no unrelated photo"
        );
        assert!(
            lib.pick(&["keys".into()], &[s.id]).is_none(),
            "a picture is not used twice in one post"
        );
        assert_eq!(
            credit_line(&[lib.pick(&["keys".into()], &[]).unwrap()]),
            "Photos: Ana (CC BY 4.0)"
        );
    }

    #[test]
    fn only_licences_that_allow_posting_with_changes_are_offered() {
        let v = serde_json::json!({"results": [
            {"license": "by", "license_version": "4.0", "creator": "Rafi", "url": "https://img.example/a.jpg", "thumbnail": "https://t.example/a", "foreign_landing_url": "https://flickr.example/a", "title": "Dhaka skyline", "width": 1200, "height": 1600},
            {"license": "by-nc", "url": "https://img.example/b.jpg"},
            {"license": "by-sa", "url": "https://img.example/c.jpg"},
            {"license": "cc0", "creator": "", "url": "https://img.example/d.jpg"},
            {"license": "pdm", "url": "http://insecure.example/e.jpg"}
        ]});
        let f = parse_openverse(&v);
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[0].licence.as_str(), f[0].credit.as_str()),
            ("CC BY 4.0", "Rafi (CC BY 4.0)")
        );
        assert_eq!((f[1].licence.as_str(), f[1].credit.as_str()), ("CC0", ""));
        assert!(
            openverse_url("dhaka flat").contains("license=cc0,pdm,by")
                && openverse_url("dhaka flat").contains("q=dhaka+flat")
        );
    }

    #[test]
    fn library_captions_are_recognised() {
        assert!(
            is_library_caption("library")
                && is_library_caption("/library gulshan lake")
                && is_library_caption("Library night")
        );
        assert!(!is_library_caption("librarything") && !is_library_caption("what is this"));
    }

    #[test]
    fn halftone_draws_more_ink_where_the_photo_is_darker() {
        let mut rgb = vec![255u8; 40 * 40 * 3];
        for y in 0..40 {
            for x in 0..20 {
                let i = ((y * 40 + x) * 3) as usize;
                rgb[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let svg = halftone_svg(
            &Img { w: 40, h: 40, rgb },
            0.0,
            0.0,
            400.0,
            400.0,
            10.0,
            "#0B163E",
        );
        let left = svg
            .matches("<circle cx=\"")
            .filter(|c| !c.is_empty())
            .count();
        assert!(left > 0 && svg.contains("fill=\"#0B163E\""));
        // every dot is on the dark (left) half
        for part in svg.split("cx=\"").skip(1) {
            let cx: f32 = part.split('"').next().unwrap().parse().unwrap();
            assert!(cx < 210.0, "dot at {cx}");
        }
    }
}
