//! Fetches box art and instruction booklets from a public bucket (Cloudflare R2).
//!
//! The bucket mirrors the card layout, so every asset is stored under the path it will occupy
//! on the device:
//!
//! - `Boxes/<platform>/<stem>-{front,side,back,flap}.png`
//! - `Manuals/<platform>/<stem>/<stem>_page_<N>_image_1.png`
//!
//! There is no manifest yet; a missing object (HTTP 404) means "the bucket does not have it".
//! Network access is injected so the logic can be tested without a connection.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;

use slot_store::{box_art, box_art_file, box_art_path, manual_pages, Cart, Platform, MANUALS_DIR};

use super::jobs::ArtEvent;
use super::make;
use crate::update::{self, UpdateFail};

pub const CONF: &str = "Config/bucket.conf";
pub const DEFAULT_BASE: &str = "https://pub-117d43a4fe594e54a66de4e87c58c95b.r2.dev/";
const THREADS: usize = 3;
const ATTEMPTS: u32 = 3;
const MAX_PAGES: u64 = 400;
const BOX_ANGLES: [&str; 4] = ["front", "side", "back", "flap"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BucketKind {
    Boxes,
    Manuals,
}

/// `Ok(None)` means the bucket answered that the object does not exist.
pub type Fetch<'a> = dyn Fn(&str) -> Result<Option<Vec<u8>>, UpdateFail> + Sync + 'a;

/// The bucket's base URL, from `url=` in `Config/bucket.conf`, always ending in a slash.
pub fn base_url(root: &Path) -> String {
    let configured = std::fs::read_to_string(root.join(CONF))
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("url=")
                    .map(|v| v.trim().to_string())
            })
        })
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
    let mut base = configured.unwrap_or_else(|| DEFAULT_BASE.to_string());
    if !base.ends_with('/') {
        base.push('/');
    }
    base
}

fn escape(segment: &str) -> String {
    segment
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn box_url(base: &str, platform: Platform, stem: &str, angle: &str) -> String {
    let name = escape(&format!("{stem}-{angle}.png"));
    format!("{base}Boxes/{}/{name}", platform.dir_name())
}

pub fn page_url(base: &str, platform: Platform, stem: &str, page: u64) -> String {
    let name = escape(&format!("{stem}_page_{page}_image_1.png"));
    format!(
        "{base}{MANUALS_DIR}/{}/{}/{name}",
        platform.dir_name(),
        escape(stem)
    )
}

fn manual_dir(root: &Path, cart: &Cart) -> PathBuf {
    root.join(MANUALS_DIR)
        .join(cart.platform.dir_name())
        .join(&cart.stem)
}

fn has_back(root: &Path, cart: &Cart) -> bool {
    box_art_file(root, cart, "back").is_some() || box_art_file(root, cart, "texture").is_some()
}

pub fn wants_box(root: &Path, cart: &Cart) -> bool {
    box_art(root, cart).is_none() || !has_back(root, cart)
}

/// Booklets live inside the box, so only games with a box are offered one.
pub fn wants_manual(root: &Path, cart: &Cart) -> bool {
    box_art(root, cart).is_some() && manual_pages(root, cart).is_ok_and(|pages| pages.is_empty())
}

pub fn wanting(root: &Path, kind: BucketKind) -> Vec<Cart> {
    slot_store::scan(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|cart| match kind {
            BucketKind::Boxes => wants_box(root, cart),
            BucketKind::Manuals => wants_manual(root, cart),
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Landed,
    Kept,
    Missed,
    Lost(UpdateFail),
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let png = make::as_png(bytes)?;
    png.starts_with(b"\x89PNG\r\n\x1a\n")
        .then(|| png.into_owned())
}

fn is_lost(fail: &UpdateFail) -> bool {
    matches!(
        fail,
        UpdateFail::Offline | UpdateFail::Clock | UpdateFail::NoWifi
    )
}

pub fn fetch_box(root: &Path, cart: &Cart, base: &str, fetch: &Fetch) -> Outcome {
    let fresh = box_art(root, cart).is_none();
    let mut landed = false;
    for angle in BOX_ANGLES {
        let path = box_art_path(root, cart, angle);
        if box_art_file(root, cart, angle).is_some() {
            continue;
        }
        if angle == "flap" && !fresh {
            continue;
        }
        if angle == "back" && box_art_file(root, cart, "texture").is_some() {
            continue;
        }
        let url = box_url(base, cart.platform, &cart.stem, angle);
        let bytes = match fetch(&url) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                if angle == "front" {
                    break;
                }
                continue;
            }
            Err(e) if is_lost(&e) => return Outcome::Lost(e),
            Err(_) => continue,
        };
        let Some(png) = png(&bytes) else { continue };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        landed |= make::write_replacing(&path, &png).is_ok();
    }
    match (landed, box_art(root, cart).is_some()) {
        (true, _) => Outcome::Landed,
        (false, true) => Outcome::Kept,
        (false, false) => Outcome::Missed,
    }
}

fn part_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

pub fn fetch_manual(root: &Path, cart: &Cart, base: &str, fetch: &Fetch) -> Outcome {
    let dir = manual_dir(root, cart);
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let cleanup = |staged: &[(PathBuf, PathBuf)]| {
        for (part, _) in staged {
            let _ = std::fs::remove_file(part);
        }
    };
    // Exporters differ on whether the first page is 0 or 1, so try 0 first.
    let mut page = 0;
    while page < MAX_PAGES {
        let url = page_url(base, cart.platform, &cart.stem, page);
        let bytes = match fetch(&url) {
            Ok(Some(bytes)) => bytes,
            Ok(None) if page == 0 => {
                page = 1;
                continue;
            }
            Ok(None) => break,
            Err(e) if is_lost(&e) => {
                cleanup(&staged);
                return Outcome::Lost(e);
            }
            Err(_) => break,
        };
        let Some(png) = png(&bytes) else {
            // A page we cannot read makes the booklet unusable, so keep none of it.
            cleanup(&staged);
            return Outcome::Missed;
        };
        let name = format!("{}_page_{page}_image_1.png", cart.stem);
        let target = dir.join(name);
        let part = part_name(&target);
        let wrote = std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&part, &png).is_ok();
        if !wrote {
            let _ = std::fs::remove_file(&part);
            cleanup(&staged);
            return Outcome::Missed;
        }
        staged.push((part, target));
        page += 1;
    }
    if staged.is_empty() {
        return Outcome::Missed;
    }
    for (part, target) in &staged {
        if std::fs::rename(part, target).is_err() {
            cleanup(&staged);
            for (_, target) in &staged {
                let _ = std::fs::remove_file(target);
            }
            return Outcome::Missed;
        }
    }
    Outcome::Landed
}

pub fn fetch_one(root: &Path, kind: BucketKind, cart: &Cart, base: &str, fetch: &Fetch) -> Outcome {
    match kind {
        BucketKind::Boxes => fetch_box(root, cart, base, fetch),
        BucketKind::Manuals => fetch_manual(root, cart, base, fetch),
    }
}

/// Fetches every game that lacks `kind`, emitting the same events as the label fetcher.
pub fn fetch_bucket_with(
    root: &Path,
    kind: BucketKind,
    base: &str,
    fetch: &Fetch,
    cancelled: &(dyn Fn() -> bool + Sync),
    emit: &mut dyn FnMut(ArtEvent),
) {
    let carts = wanting(root, kind);
    emit(ArtEvent::Counted(carts.len()));
    let next = AtomicUsize::new(0);
    let lost = AtomicBool::new(false);
    let (tx, rx) = channel::<(Cart, Outcome)>();
    let (mut landed, mut missed) = (0, Vec::new());
    let mut failed = None;
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            let (tx, carts, next, lost) = (tx.clone(), &carts, &next, &lost);
            scope.spawn(move || loop {
                if cancelled() || lost.load(Ordering::SeqCst) {
                    return;
                }
                let Some(cart) = carts.get(next.fetch_add(1, Ordering::SeqCst)).cloned() else {
                    return;
                };
                let outcome = fetch_one(root, kind, &cart, base, fetch);
                if matches!(outcome, Outcome::Lost(_)) {
                    lost.store(true, Ordering::SeqCst);
                }
                if tx.send((cart, outcome)).is_err() {
                    return;
                }
            });
        }
        drop(tx);
        for (cart, outcome) in rx {
            match outcome {
                Outcome::Landed => {
                    landed += 1;
                    let (stem, platform) = (cart.stem, cart.platform);
                    emit(match kind {
                        BucketKind::Boxes => ArtEvent::BoxLanded { stem, platform },
                        BucketKind::Manuals => ArtEvent::ManualLanded { stem, platform },
                    });
                }
                Outcome::Kept => {}
                Outcome::Missed => {
                    missed.push(cart.stem.clone());
                    emit(ArtEvent::Missed { stem: cart.stem });
                }
                Outcome::Lost(e) => failed = Some(e),
            }
        }
    });
    match failed {
        Some(e) => emit(ArtEvent::Failed(e)),
        None => emit(ArtEvent::Done { landed, missed }),
    }
}

/// Downloads one object, retrying connectivity failures before giving up.
pub fn get(agent: &ureq::Agent, url: &str) -> Result<Option<Vec<u8>>, UpdateFail> {
    let mut last = UpdateFail::Offline;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(400 * u64::from(attempt)));
        }
        let response = match agent.get(url).call() {
            Ok(response) => response,
            Err(ureq::Error::StatusCode(404 | 410)) => return Ok(None),
            Err(ureq::Error::StatusCode(_)) => return Err(UpdateFail::Download),
            Err(e) => {
                last = update::request_fail(&e);
                if last == UpdateFail::Clock {
                    return Err(last);
                }
                continue;
            }
        };
        let mut body = Vec::new();
        let read = response
            .into_body()
            .into_with_config()
            .limit(update::DOWNLOAD_LIMIT)
            .reader()
            .read_to_end(&mut body);
        match read {
            Ok(_) => return Ok(Some(body)),
            Err(_) => last = UpdateFail::Offline,
        }
    }
    Err(last)
}

pub fn agent() -> ureq::Agent {
    update::agent(update::DOWNLOAD_TIMEOUT)
}
