//! Pictures the person supplies for the ones their brushes name and don't hold.
//!
//! A Procreate brush may *name* a picture that comes with Procreate (a shape, a grain, a metalness or a
//! roughness) instead of holding it in its file. Such a picture is not in the file, so ours stands in
//! for it, and the import says so. The person can supply the real one: a picture file (PNG or JPEG), or
//! a zip of them, imported with the same button as brushes.
//!
//! What is taken as the same picture is stated, not guessed at: a picture goes to a brush only where
//! the picture's file name is exactly the name the brush gives it (the last part of the brush's name:
//! its folder doesn't count, nor capitals; the ending does). A similar name, or a picture that looks
//! right, is not proof that it is the same picture, so it isn't used; what was supplied and wasn't used
//! is told of, and so is what is still missing.
//!
//! A brush with a supplied picture draws with that picture as if its file had held it (the brush's own
//! inversion of it, its scale and its filtering are kept: they are the brush's, not the picture's). It
//! still names the picture as its file did, so written out again it names the same picture, and it
//! also carries the supplied picture as its own. The supplied picture is kept with the brush in the
//! library, so it stays after the app is closed.
//!
//! The pictures that come with Procreate Pocket can be kept beside the app (the app reads them from
//! the person's copy of Pocket, its .ipa file, one picture at a time): the app says which it holds
//! ([`CanvasSession::set_pocket_pictures`]), an import doesn't tell of a stand-in for one of those,
//! and [`CanvasSession::missing_picture_names`] says which ones the library's brushes still lack, for
//! the app to supply with the same calls a picture file is supplied with.

use std::collections::BTreeMap;
use std::sync::Arc;

use procraft_engine::brush::{Brush, FullGrain, GrainFile, MaterialSource, ShapeFile, Source, StockImage};
use procraft_engine::brushfile::Role;
use procraft_engine::textures::TEXTURE_SIZE;

use crate::brush_files::{ReadBrushes, decode_picture, full_image, gray_square};
use crate::brush_report::{ImportReport, is_plain_preset};
use crate::{CanvasSession, State};

/// The most pictures taken from one zip.
const MOST_PICTURES: usize = 128;

/// The most bytes of one picture (what the pictures of a brush file are held to as well).
const MOST_PICTURE_BYTES: usize = 48 << 20;

/// The most bytes of all the pictures taken from one zip.
const MOST_BYTES: usize = 128 << 20;

/// How many brushes (and pictures) a told account names before "and n more".
const NAMED: usize = 5;

/// The four kinds of picture a brush holds.
const ROLES: [Role; 4] = [Role::Shape, Role::Grain, Role::Metallic, Role::Roughness];

/// One picture the person supplied: its file's name and its bytes (a PNG or a JPEG), and what brushes
/// hold of it once it has been read.
#[derive(Clone)]
pub struct Offered {
    name: String,
    bytes: Arc<[u8]>,
    made: Made,
}

/// A picture as a brush holds a shape, a grain or a material: the small grey square (white takes the
/// paint) and, for a picture larger than that, the picture as large as brushes keep it.
#[derive(Clone)]
struct Prepared {
    /// How many pixels across the picture was (a grain fixed to the canvas goes by it).
    width: u32,
    source: Source,
    full: Option<FullGrain>,
}

/// What reading a picture came to: whether it can be read at all, and what brushes hold of it with the
/// brush's inversion of it as the file gave it and without.
#[derive(Clone, Default)]
struct Made {
    readable: Option<bool>,
    kinds: [Option<Prepared>; 2],
}

impl Offered {
    fn new(name: String, bytes: Arc<[u8]>) -> Offered {
        Offered { name, bytes, made: Made::default() }
    }

    /// The name of the picture's file as it was given: what a brush's name for it has to match.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reads the picture, once, and makes what brushes hold of it for each of `inversions` it hasn't
    /// been made for; false if it can't be read.
    fn make(&mut self, inversions: &[bool]) -> bool {
        if self.made.readable == Some(false) {
            return false;
        }
        let missing = |made: &Made, inverted: bool| made.kinds.get(usize::from(inverted)).is_some_and(Option::is_none);
        if self.made.readable == Some(true) && !inversions.iter().any(|&i| missing(&self.made, i)) {
            return true;
        }
        let Some((w, h, channels, buf)) = decode_picture(&self.bytes) else {
            self.made.readable = Some(false);
            return false;
        };
        self.made.readable = Some(true);
        for &inverted in inversions {
            let Some(slot) = self.made.kinds.get_mut(usize::from(inverted)) else { continue };
            if slot.is_none() {
                *slot = Source::new(gray_square((w, h, channels), &buf, inverted, TEXTURE_SIZE)).map(|source| {
                    Prepared { width: w as u32, source, full: full_image((w, h, channels), &buf, inverted) }
                });
            }
        }
        true
    }

    /// What brushes hold of the picture, with the inversion `inverted` says; none if it can't be read.
    fn prepared(&mut self, inverted: bool) -> Option<Prepared> {
        self.make(&[inverted]);
        self.made.kinds.get(usize::from(inverted)).cloned().flatten()
    }
}

/// The name a picture is matched by: the last part of its path, in lower case. (A brush names a picture
/// that comes with Procreate as a path, "Procreate_Library/Kombu_Shape.png"; a file the person picks
/// has its name alone.)
pub(crate) fn key_of(name: &str) -> String {
    last_part(name).trim().to_lowercase()
}

/// The last part of a path, as it was written.
pub(crate) fn last_part(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// Whether `bytes` start as a PNG or a JPEG does.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// Whether an entry of a zip is a picture a person put there: named as one, and not the clutter a
/// system leaves in a zip (a folder's own entry, a resource fork, a hidden file).
fn is_picture_entry(name: &str) -> bool {
    let file = last_part(name);
    let ending = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    !name.ends_with('/')
        && !name.starts_with("__MACOSX/")
        && !file.starts_with('.')
        && matches!(ending.as_deref(), Some("png" | "jpg" | "jpeg"))
}

/// The pictures in a file the person chose, called `file_name` (if known): the file itself if it is a
/// picture, or the pictures in it if it is a zip of them. None if it is neither. (Another kind of file
/// is read as brushes before this is asked.)
pub(crate) fn read(bytes: &[u8], file_name: &str) -> Option<ReadBrushes> {
    if is_picture(bytes) {
        let offered = vec![Offered::new(last_part(file_name).trim().to_owned(), bytes.into())];
        return Some(ReadBrushes::Pictures { offered, left_out: Vec::new() });
    }
    let zip = procraft_engine::zip::ZipReader::new(bytes)?;
    let mut offered: Vec<Offered> = Vec::new();
    let mut left_out = Vec::new();
    let mut total = 0usize;
    for name in zip.names().filter(|n| is_picture_entry(n)) {
        let file = last_part(name).to_owned();
        let size = zip.size(name).unwrap_or(usize::MAX);
        let why = if offered.len() >= MOST_PICTURES {
            Some(format!("more than {MOST_PICTURES} pictures in the zip"))
        } else if size > MOST_PICTURE_BYTES {
            Some("too large".to_owned())
        } else if total.saturating_add(size) > MOST_BYTES {
            Some("more pictures than can be held at once".to_owned())
        } else if offered.iter().any(|o| key_of(&o.name) == key_of(&file)) {
            Some("another picture in the zip has this file name: the first is used".to_owned())
        } else {
            None
        };
        if let Some(why) = why {
            left_out.push(format!("{file} ({why})"));
            continue;
        }
        match zip.read(name).filter(|data| is_picture(data)) {
            Some(data) => {
                total += data.len();
                offered.push(Offered::new(file, data.into()));
            }
            None => left_out.push(format!("{file} (not a PNG or JPEG picture)")),
        }
    }
    (!offered.is_empty() || !left_out.is_empty()).then_some(ReadBrushes::Pictures { offered, left_out })
}

fn stock_of(brush: &Brush, role: Role) -> Option<&StockImage> {
    match role {
        Role::Shape => brush.stock.shape.as_ref(),
        Role::Grain => brush.stock.grain.as_ref(),
        Role::Metallic => brush.stock.metallic.as_ref(),
        Role::Roughness => brush.stock.roughness.as_ref(),
    }
}

fn stock_mut(brush: &mut Brush, role: Role) -> Option<&mut StockImage> {
    match role {
        Role::Shape => brush.stock.shape.as_mut(),
        Role::Grain => brush.stock.grain.as_mut(),
        Role::Metallic => brush.stock.metallic.as_mut(),
        Role::Roughness => brush.stock.roughness.as_mut(),
    }
}

/// Where a copy of a brush is as pictures are given: the library's own, or one it keeps set aside to
/// reset to (which goes back to the pictures the brush has, not to the stand-ins).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Copy {
    Live,
    Aside,
}

/// `f` on `brush`, its dual brush's second and, where it keeps one, the copy it is set aside to reset to
/// (and that copy's second), each with whether it is a second and where the copy is.
fn each_copy(brush: &mut Brush, copy: Copy, f: &mut dyn FnMut(&mut Brush, bool, Copy)) {
    f(brush, false, copy);
    if let Some(second) = brush.secondary.as_deref_mut() {
        f(second, true, copy);
    }
    if copy == Copy::Live
        && let Some(reset) = brush.reset_point.as_mut()
    {
        each_copy(&mut reset.brush, Copy::Aside, f);
    }
}

/// `made` as the picture of `brush`'s `role`, as if its file had held it (`second`: the brush is a dual
/// brush's second).
fn give(brush: &mut Brush, role: Role, made: &Prepared, second: bool) {
    let unit = brush.size_unit();
    let source = made.source.clone();
    match role {
        Role::Shape => {
            brush.shape.image = None;
            brush.shape_file = made.full.clone().map(|full| ShapeFile { source: source.id, full });
            brush.shape.source = Some(source);
        }
        Role::Grain => {
            brush.grain.image = None;
            // (a second's grain goes on stamp by stamp, so by the grain's own tile)
            brush.grain_file =
                (!second).then(|| GrainFile { source: source.id, width: made.width, full: made.full.clone() });
            brush.grain.source = Some(source);
        }
        Role::Metallic => brush.metallic = MaterialSource { image: None, source: Some(source) },
        Role::Roughness => brush.roughness = MaterialSource { image: None, source: Some(source) },
    }
    // a round tip's size is counted in another unit than a picture's: the file's sizes are the same
    // number of units, so the pixels follow the unit
    let after = brush.size_unit();
    if unit > 0.0 && (after - unit).abs() > 1e-4 {
        let ratio = after / unit;
        brush.max_size *= ratio;
        brush.min_size *= ratio;
    }
    if let Some(stock) = stock_mut(brush, role) {
        stock.supplied = true;
    }
}

/// What became of one supplied picture.
enum Outcome {
    /// Brushes of the library took it: each brush's name, the kind of picture it took, and whether it
    /// was the brush's dual brush's second.
    Used(Vec<(String, Role, bool)>),
    /// No brush names a picture with this file name.
    Unnamed,
    /// It can't be read as a picture.
    Unreadable,
}

impl CanvasSession {
    /// Makes what the brushes that name the pictures of `offered` hold of them: a long call, for the
    /// import's own thread, so that `supply_pictures` (on the interface's) has only to give them. The
    /// library is looked at for a moment only; reading the pictures goes on without it.
    pub(crate) fn prepare_pictures(&self, offered: &mut [Offered]) {
        let wanted = self.shared.lock().pictures_wanted(offered);
        for (offer, inversions) in offered.iter_mut().zip(wanted) {
            if !inversions.is_empty() {
                offer.make(&inversions);
            }
        }
    }
}

#[uniffi::export]
impl CanvasSession {
    /// Says which pictures that come with Procreate Pocket are kept beside the app (their file names,
    /// as they are kept): an import is not told to draw with a stand-in for one of them, because the
    /// app supplies it to the brushes right after (see [`CanvasSession::missing_picture_names`]).
    /// Replaces what was said before.
    pub fn set_pocket_pictures(&self, names: Vec<String>) {
        self.shared.lock().pocket_pictures = names.iter().map(|name| key_of(name)).collect();
    }

    /// The file names the library's brushes name pictures by and don't hold (see
    /// [`State::missing_pictures`]), each once, in the library's order: what to supply them under.
    pub fn missing_picture_names(&self) -> Vec<String> {
        self.shared.lock().missing_pictures().into_iter().map(|(name, _)| name).collect()
    }
}

impl State {
    /// What an import's `report` tells, without the stand-ins for pictures that are kept beside the app
    /// (see [`CanvasSession::set_pocket_pictures`]); none if nothing is left to tell.
    pub(crate) fn import_told(&self, report: Option<ImportReport>) -> Option<String> {
        let mut report = report?;
        report.without_held(&|name| self.pocket_pictures.contains(&key_of(name)));
        report.told()
    }

    /// The pictures the library's brushes name and don't hold, and aren't plain presets (a round tip
    /// of some hardness, no grain: ours draws the same plain thing): for each, the file name to
    /// supply it under (the last part of the name, as the first brush to name it gives it) and the
    /// brushes that name it, once each, in the library's order.
    pub(crate) fn missing_pictures(&self) -> Vec<(String, Vec<String>)> {
        let mut found: Vec<(String, String, Vec<String>)> = Vec::new();
        let mut note = |brush: &Brush, role: Role| {
            let Some(stock) = stock_of(brush, role).filter(|s| !s.supplied && !is_plain_preset(&s.name)) else {
                return;
            };
            let key = key_of(&stock.name);
            let at = match found.iter().position(|(k, ..)| *k == key) {
                Some(at) => at,
                None => {
                    found.push((key, last_part(&stock.name).trim().to_owned(), Vec::new()));
                    found.len() - 1
                }
            };
            if let Some((_, _, brushes)) = found.get_mut(at)
                && !brushes.contains(&brush.name)
            {
                brushes.push(brush.name.clone());
            }
        };
        for set in &self.library {
            for brush in &set.brushes {
                for role in ROLES {
                    note(brush, role);
                    if let Some(second) = brush.secondary.as_deref() {
                        note(second, role);
                    }
                }
            }
        }
        found.into_iter().map(|(_, name, brushes)| (name, brushes)).collect()
    }

    /// For each of `offered`, which inversions of it the library's brushes want (as the files they
    /// came from have them): a quick look, so that the pictures can be made without the library held.
    pub(crate) fn pictures_wanted(&self, offered: &[Offered]) -> Vec<Vec<bool>> {
        offered
            .iter()
            .map(|offer| {
                let key = key_of(&offer.name);
                let mut wanted = [false; 2];
                let mut seen = |brush: &Brush| {
                    for role in ROLES {
                        let stock = stock_of(brush, role).filter(|s| key_of(&s.name) == key);
                        if let Some(slot) = stock.and_then(|s| wanted.get_mut(usize::from(s.inverted))) {
                            *slot = true;
                        }
                    }
                };
                for brush in self.library.iter().flat_map(|set| &set.brushes) {
                    seen(brush);
                    if let Some(second) = brush.secondary.as_deref() {
                        seen(second);
                    }
                }
                [false, true].into_iter().filter(|&i| wanted.get(usize::from(i)) == Some(&true)).collect()
            })
            .collect()
    }

    /// Gives the brushes of the library the pictures of `offered` that they name (see the module's
    /// words), and says what came of it: which pictures went to which brushes, which went to none, and
    /// which pictures the brushes name and still lack.
    pub(crate) fn supply_pictures(&mut self, offered: &mut [Offered], left_out: &[String]) -> String {
        let mut outcomes: Vec<(String, Outcome)> = Vec::new();
        for offer in offered.iter_mut() {
            let key = key_of(&offer.name);
            let mut taken: Vec<(String, Role, bool)> = Vec::new();
            let mut unreadable = false;
            let mut studio = self.studio.take();
            {
                let mut give_to = |brush: &mut Brush, second: bool, copy: Copy| {
                    for role in ROLES {
                        let Some(inverted) =
                            stock_of(brush, role).filter(|s| key_of(&s.name) == key).map(|s| s.inverted)
                        else {
                            continue;
                        };
                        let Some(made) = offer.prepared(inverted) else {
                            unreadable = true;
                            continue;
                        };
                        give(brush, role, &made, second);
                        if copy == Copy::Live {
                            taken.push((brush.name.clone(), role, second));
                        }
                    }
                };
                for set in &mut self.library {
                    for brush in &mut set.brushes {
                        each_copy(brush, Copy::Live, &mut give_to);
                    }
                }
                // (a brush being edited, as it was before: ending the studio without keeping puts it back)
                if let Some((_, before)) = studio.as_mut() {
                    each_copy(before, Copy::Aside, &mut give_to);
                }
            }
            self.studio = studio;
            let outcome = if unreadable {
                Outcome::Unreadable
            } else if taken.is_empty() {
                Outcome::Unnamed
            } else {
                Outcome::Used(taken)
            };
            outcomes.push((offer.name.clone(), outcome));
        }
        // what was given is kept in the grain store, as a brush file's pictures are, so that brushes hold
        // only which picture
        let mut store = std::mem::take(&mut self.grain_store);
        for brush in self.library.iter_mut().flat_map(|set| set.brushes.iter_mut()) {
            store.take(brush);
            if let Some(reset) = brush.reset_point.as_mut() {
                store.take(&mut reset.brush);
            }
        }
        if let Some((_, before)) = self.studio.as_mut() {
            store.take(before);
        }
        self.grain_store = store;
        let missing = self.missing_pictures();
        let told = told(&outcomes, left_out, &missing);
        for line in told.lines().filter(|l| !l.trim().is_empty()) {
            log::info!("supplied pictures: {line}");
        }
        for (name, brushes) in &missing {
            log::info!("supplied pictures: still missing {name}, named by {}", brushes.join(", "));
        }
        told
    }
}

/// The account of a supply for the person: a few short paragraphs (it goes in an alert).
fn told(outcomes: &[(String, Outcome)], left_out: &[String], missing: &[(String, Vec<String>)]) -> String {
    let quoted = |s: &str| format!("\u{201c}{s}\u{201d}");
    let and_more = |total: usize, named: usize| {
        if total > named { format!(" and {} more", total - named) } else { String::new() }
    };
    let mut parts: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let (mut unnamed, mut unreadable) = (0usize, 0usize);
    for (name, outcome) in outcomes {
        match outcome {
            Outcome::Used(brushes) => {
                let mut by_brush: BTreeMap<&str, Vec<String>> = BTreeMap::new();
                let mut order: Vec<&str> = Vec::new();
                for (brush, role, second) in brushes {
                    let label =
                        if *second { format!("{} of its dual brush", role.label()) } else { role.label().to_owned() };
                    let kinds = by_brush.entry(brush.as_str()).or_default();
                    if kinds.is_empty() {
                        order.push(brush.as_str());
                    }
                    if !kinds.contains(&label) {
                        kinds.push(label);
                    }
                }
                let named: Vec<String> = order
                    .iter()
                    .take(NAMED)
                    .map(|b| format!("{} ({})", quoted(b), by_brush.get(b).map(|k| k.join(", ")).unwrap_or_default()))
                    .collect();
                let count = order.len();
                lines.push(format!(
                    "{} is now used by {count} brush{}: {}{}.",
                    quoted(name),
                    if count == 1 { "" } else { "es" },
                    named.join(", "),
                    and_more(count, NAMED)
                ));
            }
            Outcome::Unnamed => unnamed += 1,
            Outcome::Unreadable => unreadable += 1,
        }
    }
    // (a long list is cut: the log has every picture)
    const PICTURES: usize = 6;
    let used = lines.len();
    lines.truncate(PICTURES);
    if used > PICTURES {
        lines.push(format!("and {} more pictures were used.", used - PICTURES));
    }
    if !lines.is_empty() {
        parts.push(lines.join("\n"));
    }
    for (what, count) in [("unnamed", unnamed), ("unreadable", unreadable)] {
        if count == 0 {
            continue;
        }
        let names: Vec<String> = outcomes
            .iter()
            .filter(|(_, o)| matches!((what, o), ("unnamed", Outcome::Unnamed) | ("unreadable", Outcome::Unreadable)))
            .take(NAMED)
            .map(|(n, _)| if n.is_empty() { "(a picture without a file name)".to_owned() } else { quoted(n) })
            .collect();
        let list = format!("{}{}", names.join(", "), and_more(count, NAMED));
        if what == "unnamed" {
            parts.push(format!(
                "Not used, because no brush names a picture with this file name: {list}. A picture is used only where its file name is exactly the one a brush gives it (the folder and capitals don't matter; a similar name isn't taken as the same picture)."
            ));
        } else {
            parts.push(format!("Not used, because it can't be read as a PNG or JPEG picture: {list}."));
        }
    }
    if !left_out.is_empty() {
        let named: Vec<&str> = left_out.iter().take(NAMED).map(String::as_str).collect();
        parts.push(format!("Left out of the zip: {}{}.", named.join(", "), and_more(left_out.len(), NAMED)));
    }
    if missing.is_empty() {
        parts.push("Every picture your brushes name and their files don't hold has now been supplied.".to_owned());
    } else {
        let named: Vec<String> = missing
            .iter()
            .take(NAMED + 1)
            .map(|(name, brushes)| {
                format!("{name} ({} brush{})", brushes.len(), if brushes.len() == 1 { "" } else { "es" })
            })
            .collect();
        parts.push(format!(
            "Still missing (the brushes name them; their files don't hold them): {}{}. A stand-in is drawn for each until its picture is supplied.",
            named.join(", "),
            and_more(missing.len(), NAMED + 1)
        ));
    }
    parts.push("The Share log in the app's menu has every detail.".to_owned());
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CanvasSession;
    use crate::brush_files::sized_gray_png;
    use procraft_engine::brush::{StockImage, StockImages};
    use procraft_engine::brushfile::{self, Pictures};
    use procraft_engine::textures::shape;

    /// A grey picture `side` square: a gradient across it, so no two pictures of different tilt agree.
    fn picture(side: u32, tilt: u32) -> Vec<u8> {
        let pixels: Vec<u8> =
            (0..side * side).map(|i| (((i % side) * tilt + (i / side) * (255 - tilt)) / side % 256) as u8).collect();
        sized_gray_png(side, side, &pixels)
    }

    fn stock(name: &str, inverted: bool) -> Option<StockImage> {
        Some(StockImage::named(name, inverted))
    }

    /// The pictures a brush file holds of a brush: a picture of its own as its (unused: the brush
    /// names stock pictures) shape file, and the same for a dual brush's second.
    fn pictures_of<'a>(brush: &Brush, shape: &'a [u8]) -> Pictures<'a> {
        Pictures {
            shape_png: shape,
            grain_png: None,
            metallic_png: None,
            roughness_png: None,
            thumbnail_png: b"thumb",
            author_png: None,
            signature_png: None,
            secondary: brush.secondary.as_ref().map(|second| Box::new(pictures_of(second, shape))),
        }
    }

    /// A set file "Sample" of `brushes`.
    fn sample_set(brushes: &[Brush]) -> Vec<u8> {
        let shape = picture(64, 100);
        let list: Vec<(&Brush, &str, Pictures<'_>)> = brushes.iter().map(|b| (b, "", pictures_of(b, &shape))).collect();
        brushfile::write_set("Sample", &list, |i| format!("BRUSH-{i}"))
    }

    fn named(name: &str, shape: Option<StockImage>, grain: Option<StockImage>) -> Brush {
        Brush { name: name.into(), stock: StockImages { shape, grain, ..Default::default() }, ..Brush::round_pen() }
    }

    /// A session with the brushes of `sample_set(brushes)` imported (as a set at the top).
    fn session_with(brushes: &[Brush]) -> std::sync::Arc<CanvasSession> {
        let s = CanvasSession::new(64, 64);
        let file = sample_set(brushes);
        assert!(s.import_any_brushes(file, Some("Sample.brushset".into()), 0).is_some());
        s
    }

    fn library(s: &CanvasSession) -> Vec<Brush> {
        s.shared.lock().library.first().map(|set| set.brushes.clone()).unwrap_or_default()
    }

    fn by_name<'a>(brushes: &'a [Brush], name: &str) -> &'a Brush {
        brushes.iter().find(|b| b.name == name).unwrap_or_else(|| panic!("a brush called {name}"))
    }

    #[test]
    fn a_picture_goes_to_the_brushes_that_name_it_and_to_no_other() {
        let s = session_with(&[
            named(
                "Kombu",
                stock("Procreate_Library/Kombu_Shape.png", true),
                stock("Procreate_Library/Kombu_Grain.png", false),
            ),
            named("Kombu Two", stock("Procreate_Library/Kombu_Shape.png", false), None),
            named("Other", stock("Procreate_Library/Other_Shape.png", false), None),
            named("Plain", None, None),
        ]);
        let before = library(&s);
        assert!(by_name(&before, "Kombu").stock.shape.as_ref().is_some_and(|s| !s.supplied));
        assert!(by_name(&before, "Kombu").shape.source.is_some() || by_name(&before, "Kombu").shape.image.is_some());
        // supplied under a name that differs in capitals only, from a folder of the phone's
        let png = picture(512, 40);
        assert_eq!(s.import_any_brushes(png.clone(), Some("kombu_shape.PNG".into()), 0), None);
        let after = library(&s);
        let said = s.take_import_report().expect("what came of it is told");
        assert!(said.contains("is now used by 2 brushes"), "{said}");
        assert!(said.contains("Kombu_Grain.png (1 brush)"), "the grain is still missing: {said}");
        assert!(said.contains("Other_Shape.png (1 brush)"), "{said}");
        for name in ["Kombu", "Kombu Two"] {
            let b = by_name(&after, name);
            let stock = b.stock.shape.as_ref().expect("it still names the picture");
            assert!(stock.supplied, "{name}");
            assert_eq!(
                stock.name,
                by_name(&before, name).stock.shape.as_ref().map(|s| s.name.clone()).unwrap_or_default()
            );
            assert_eq!(b.shape.image, None, "{name}: no stand-in shape from our own set");
            let source = b.shape.source.as_ref().expect("the picture itself");
            // the picture as an in-file picture of the brush's own inversion would be
            let (w, h, ch, buf) = decode_picture(&png).expect("a picture");
            let inverted = stock.inverted;
            assert_eq!(
                source.pixels.as_slice(),
                gray_square((w, h, ch), &buf, inverted, TEXTURE_SIZE).as_slice(),
                "{name} holds the picture, inverted as its own file says ({inverted})"
            );
            // and its larger image, as a file's picture would have
            let full = b.shape_file_now().expect("a 512 picture is kept at its own size");
            assert_eq!(full.full.side, 512);
        }
        // the brushes that don't name it are as they were (all of them, every field)
        assert_eq!(by_name(&after, "Other"), by_name(&before, "Other"));
        assert_eq!(by_name(&after, "Plain"), by_name(&before, "Plain"));
        // the grain of the one that names a grain is still a stand-in
        let kombu = by_name(&after, "Kombu");
        assert!(kombu.stock.grain.as_ref().is_some_and(|s| !s.supplied));
        assert_eq!(kombu.grain, by_name(&before, "Kombu").grain);
    }

    #[test]
    fn a_similar_name_is_not_taken_for_the_same_picture() {
        let s = session_with(&[named("Kombu", stock("Procreate_Library/Kombu_Shape.png", false), None)]);
        let before = library(&s);
        for name in [
            "Kombu_Shape.jpg",
            "Kombu_Shape (1).png",
            "Kombu_Shape-1.png",
            "Kombu.png",
            "Shape.png",
            "xKombu_Shape.png",
        ] {
            assert_eq!(s.import_any_brushes(picture(256, 90), Some(name.into()), 0), None, "{name}");
            let said = s.take_import_report().expect("told");
            assert!(said.contains("no brush names a picture with this file name"), "{name}: {said}");
            assert!(said.contains("Kombu_Shape.png (1 brush)"), "still missing: {said}");
            assert_eq!(library(&s), before, "{name} changed a brush");
        }
        // a file without a name can't be matched, and says so
        assert_eq!(s.import_any_brushes(picture(256, 90), None, 0), None);
        assert!(s.take_import_report().expect("told").contains("a picture without a file name"));
        assert_eq!(library(&s), before);
    }

    #[test]
    fn a_picture_that_cant_be_read_changes_nothing_and_says_so() {
        let s = session_with(&[named("Kombu", stock("Procreate_Library/Kombu_Shape.png", false), None)]);
        let before = library(&s);
        // a PNG that stops short
        let mut cut = picture(256, 90);
        cut.truncate(cut.len() / 3);
        assert_eq!(s.import_any_brushes(cut, Some("Kombu_Shape.png".into()), 0), None);
        let said = s.take_import_report().expect("told");
        assert!(said.contains("can't be read as a PNG or JPEG picture"), "{said}");
        assert_eq!(library(&s), before);
        assert!(by_name(&library(&s), "Kombu").stock.shape.as_ref().is_some_and(|s| !s.supplied));
    }

    #[test]
    fn a_zip_of_pictures_supplies_each_by_its_own_name() {
        use procraft_engine::zip::ZipWriter;
        let s = session_with(&[
            named("A", stock("Procreate_Library/A_Shape.png", false), stock("B_Grain.jpg", false)),
            named("B", stock("Procreate_Library/B_Shape.png", true), None),
        ]);
        let mut zip = ZipWriter::new();
        zip.add("Pictures/A_Shape.png", &picture(256, 10));
        zip.add("Pictures/b_grain.JPG", &picture(256, 20));
        zip.add("Pictures/B_Shape.png", &picture(256, 30));
        // clutter a system leaves, and things that aren't pictures
        zip.add("__MACOSX/Pictures/._A_Shape.png", b"junk");
        zip.add("Pictures/", b"");
        zip.add("Pictures/notes.txt", b"hello");
        zip.add("Pictures/Unwanted.png", &picture(256, 50));
        let said = {
            assert_eq!(s.import_any_brushes(zip.finish(), Some("pictures.zip".into()), 0), None);
            s.take_import_report().expect("told")
        };
        // (the grain "b_grain.JPG" is a PNG's bytes under a JPEG's name: pictures are told by their contents)
        let after = library(&s);
        assert!(said.contains("\u{201c}A_Shape.png\u{201d} is now used by 1 brush"), "{said}");
        assert!(said.contains("\u{201c}B_Shape.png\u{201d} is now used by 1 brush"), "{said}");
        assert!(said.contains("\u{201c}b_grain.JPG\u{201d} is now used by 1 brush"), "{said}");
        assert!(said.contains("\u{201c}Unwanted.png\u{201d}"), "a picture no brush names is told of: {said}");
        assert!(
            said.contains("Every picture your brushes name and their files don't hold has now been supplied."),
            "{said}"
        );
        assert!(by_name(&after, "A").stock.grain.as_ref().is_some_and(|g| g.supplied));
        assert!(by_name(&after, "B").stock.shape.as_ref().is_some_and(|g| g.supplied));
    }

    #[test]
    fn a_zip_with_no_pictures_and_no_brushes_holds_nothing() {
        use procraft_engine::zip::ZipWriter;
        let mut zip = ZipWriter::new();
        zip.add("notes.txt", b"hello");
        assert!(crate::read_any_brushes(&zip.finish(), Some("notes.zip".into())).is_none());
        assert!(crate::read_any_brushes(b"not anything", Some("x.bin".into())).is_none());
    }

    #[test]
    fn a_supplied_picture_stays_after_the_library_is_kept_and_read_again() {
        let s = session_with(&[
            named(
                "Kombu",
                stock("Procreate_Library/Kombu_Shape.png", true),
                stock("Procreate_Library/Kombu_Grain.png", false),
            ),
            named("Waiting", stock("Procreate_Library/Wait_Shape.png", false), None),
        ]);
        s.import_any_brushes(picture(512, 40), Some("Kombu_Shape.png".into()), 0);
        s.import_any_brushes(picture(1024, 70), Some("Kombu_Grain.png".into()), 0);
        let before = library(&s);
        let kept = s.saved_brush_library();
        let s2 = CanvasSession::new(64, 64);
        assert!(s2.load_brush_library(kept), "the library comes back");
        let after = s2.shared.lock().library.iter().flat_map(|set| set.brushes.clone()).collect::<Vec<_>>();
        let back = by_name(&after, "Kombu");
        let was = by_name(&before, "Kombu");
        assert!(back.stock.shape.as_ref().is_some_and(|s| s.supplied && s.inverted));
        assert!(back.stock.grain.as_ref().is_some_and(|s| s.supplied));
        assert_eq!(back.shape.source, was.shape.source, "the supplied shape, not a stand-in");
        assert_eq!(back.grain.source, was.grain.source, "the supplied grain, not a stand-in");
        assert_eq!(back.shape.image, None);
        assert_eq!(back.grain.image, None);
        assert_eq!(
            back.shape_file_now().map(|f| (f.full.id, f.full.side)),
            was.shape_file_now().map(|f| (f.full.id, f.full.side))
        );
        assert_eq!(back.grain_file_now().map(|f| f.width), Some(1024));
        // a brush still waiting for its picture comes back with its stand-in, not called supplied
        let waiting = by_name(&after, "Waiting");
        assert!(waiting.stock.shape.as_ref().is_some_and(|s| !s.supplied));
        assert_eq!(waiting.shape, by_name(&before, "Waiting").shape);
    }

    #[test]
    fn supplied_again_a_picture_replaces_the_one_before() {
        let s = session_with(&[named("Kombu", stock("Kombu_Shape.png", false), None)]);
        s.import_any_brushes(picture(256, 10), Some("Kombu_Shape.png".into()), 0);
        let first = by_name(&library(&s), "Kombu").shape.source.clone();
        s.import_any_brushes(picture(256, 200), Some("Kombu_Shape.png".into()), 0);
        let second = by_name(&library(&s), "Kombu").shape.source.clone();
        assert!(first.is_some() && second.is_some());
        assert_ne!(first, second);
        // the same picture again changes nothing
        s.import_any_brushes(picture(256, 200), Some("Kombu_Shape.png".into()), 0);
        assert_eq!(by_name(&library(&s), "Kombu").shape.source, second);
    }

    #[test]
    fn a_round_tips_sizes_follow_its_picture_in_the_pictures_unit() {
        // "Brush-Hard" is a round tip of ours (a plain preset), 0.8157 of its square; its picture is the whole square
        let s = session_with(&[named("Hard", stock("Procreate_Library/Hard-Round.png", false), None)]);
        let before = by_name(&library(&s), "Hard").clone();
        assert!(before.round_tip(), "its stand-in is the round tip");
        let units = (before.max_size / before.size_unit(), before.min_size / before.size_unit());
        s.import_any_brushes(picture(256, 128), Some("Hard-Round.png".into()), 0);
        let after = by_name(&library(&s), "Hard").clone();
        assert!(!after.round_tip());
        assert!(after.size_unit() > before.size_unit());
        let now = (after.max_size / after.size_unit(), after.min_size / after.size_unit());
        assert!((units.0 - now.0).abs() < 1e-3 && (units.1 - now.1).abs() < 1e-3, "{units:?} {now:?}");
    }

    #[test]
    fn a_brush_set_aside_to_reset_to_takes_the_picture_too() {
        let s = session_with(&[named("Kombu", stock("Kombu_Shape.png", false), None)]);
        {
            let mut st = s.shared.lock();
            let brush = st.library.first_mut().and_then(|set| set.brushes.first_mut()).expect("a brush");
            brush.reset_point = Some(procraft_engine::brush::ResetPoint::of(&brush.clone(), 0));
        }
        s.import_any_brushes(picture(256, 60), Some("Kombu_Shape.png".into()), 0);
        let brush = by_name(&library(&s), "Kombu").clone();
        let reset = brush.reset_point.expect("still set aside");
        assert_eq!(reset.brush.shape.source, brush.shape.source, "resetting doesn't bring the stand-in back");
        assert!(reset.brush.stock.shape.as_ref().is_some_and(|s| s.supplied));
    }

    #[test]
    fn a_dual_brushs_second_takes_a_picture_for_its_own_grain_stamp_by_stamp() {
        let mut brush = named("Dual", stock("A_Shape.png", false), None);
        brush.secondary = Some(Box::new(named("Second", stock("B_Shape.png", false), stock("B_Grain.png", false))));
        let s = session_with(&[brush]);
        s.import_any_brushes(picture(256, 60), Some("B_Grain.png".into()), 0);
        s.import_any_brushes(picture(256, 90), Some("B_Shape.png".into()), 0);
        let after = by_name(&library(&s), "Dual").clone();
        let second = after.secondary.as_deref().expect("a second");
        assert!(second.stock.grain.as_ref().is_some_and(|g| g.supplied));
        assert!(second.stock.shape.as_ref().is_some_and(|g| g.supplied));
        assert!(second.grain.source.is_some());
        assert!(second.grain_file.is_none(), "a second's grain goes stamp by stamp, as its file's would");
        // the brush itself still waits for its own
        assert!(after.stock.shape.as_ref().is_some_and(|g| !g.supplied));
    }

    #[test]
    fn written_out_a_brush_names_the_picture_as_its_file_did_and_carries_the_picture() {
        let s = session_with(&[named("Kombu", stock("Procreate_Library/Kombu_Shape.png", true), None)]);
        s.import_any_brushes(picture(512, 40), Some("Kombu_Shape.png".into()), 0);
        let file = s.brush_as_file(0, 0).expect("a brush file");
        let read = brushfile::read(&file).expect("it reads");
        assert_eq!(
            read.shape,
            brushfile::Texture::Stock { name: "Procreate_Library/Kombu_Shape.png".into(), inverted: true },
            "it names the picture as its file did"
        );
        let zip = procraft_engine::zip::ZipReader::new(&file).expect("a zip");
        let carried = zip.read("Shape.png").expect("the picture it carries");
        assert_eq!(crate::brush_files::decode_picture(&carried).map(|(w, h, ..)| (w, h)), Some((512, 512)));
    }

    #[test]
    fn a_plain_picture_file_isnt_read_as_a_brush() {
        // a PNG is not a Krita preset, a Photoshop brush or a Clip Studio tool
        let read = crate::read_any_brushes(&picture(256, 90), Some("Kombu_Shape.png".into()));
        assert!(matches!(read, Some(ReadBrushes::Pictures { ref offered, .. }) if offered.len() == 1));
        let read = crate::read_any_brushes(&picture(256, 90), Some("Kombu_Shape.jpg".into()));
        assert!(matches!(read, Some(ReadBrushes::Pictures { .. })));
    }

    #[test]
    fn the_names_of_the_pictures_brushes_lack_are_listed_once_each_with_the_brushes_that_name_them() {
        let mut dual = named("Dual", stock("Procreate_Library/A_Shape.png", false), None);
        dual.secondary = Some(Box::new(named("Second", stock("a_shape.png", true), None)));
        let s = session_with(&[
            dual,
            named("B", stock("Procreate_Library/B_Shape.png", false), stock("Brush-Preset-Hard.png", false)),
            named("C", stock("Brush-Preset-Blank.png", false), None),
        ]);
        let missing = s.shared.lock().missing_pictures();
        let names: Vec<&str> = missing.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["A_Shape.png", "B_Shape.png"], "plain presets are not missing");
        assert_eq!(missing[0].1, ["Dual", "Second"]);
        let _ = shape::SOFT_ROUND;
    }

    #[test]
    fn pictures_kept_beside_the_app_are_not_told_of_as_stand_ins() {
        let brushes = [
            named(
                "Kombu",
                stock("Procreate_Library/Kombu_Shape.png", false),
                stock("Procreate_Library/Kombu_Grain.png", false),
            ),
            named("Other", stock("Procreate_Library/Other_Shape.png", false), None),
        ];
        let import = |kept: &[&str]| {
            let s = CanvasSession::new(64, 64);
            s.set_pocket_pictures(kept.iter().map(|n| (*n).to_owned()).collect());
            assert!(s.import_any_brushes(sample_set(&brushes), Some("Sample.brushset".into()), 0).is_some());
            let said = s.take_import_report();
            (s, said)
        };
        // none kept: the import tells of the stand-ins
        let (s, said) = import(&[]);
        let said = said.expect("told");
        assert!(said.contains("Kombu_Shape.png") && said.contains("Other_Shape.png"), "{said}");
        assert_eq!(s.missing_picture_names(), ["Kombu_Shape.png", "Kombu_Grain.png", "Other_Shape.png"]);
        // two kept (a name's capitals and folder don't matter): only the third is told of
        let (s, said) = import(&["KOMBU_SHAPE.png", "pictures/Kombu_Grain.png"]);
        let said = said.expect("the third is still told");
        assert!(said.contains("Other_Shape.png") && !said.contains("Kombu_"), "{said}");
        // the library still lacks all three: the app supplies the kept ones next
        assert_eq!(s.missing_picture_names().len(), 3);
        // all kept: nothing is told of stand-ins
        let (_, said) = import(&["Kombu_Shape.png", "Kombu_Grain.png", "Other_Shape.png"]);
        assert!(said.is_none_or(|t| !t.contains("stand-in") && !t.contains("Other_Shape")), "told of a kept picture");
    }

    #[test]
    fn a_picture_is_supplied_by_the_calls_the_app_makes_one_picture_at_a_time() {
        let s = session_with(&[named(
            "Kombu",
            stock("Procreate_Library/Kombu_Shape.png", false),
            stock("Procreate_Library/Kombu_Grain.png", true),
        )]);
        for (name, tilt) in [("Kombu_Shape.png", 30), ("Kombu_Grain.png", 60)] {
            assert!(s.missing_picture_names().iter().any(|n| n == name), "{name} is wanted");
            let read = crate::read_brushes(picture(300, tilt), Some(name.into())).expect("a picture");
            s.make_engine_brushes(read.clone());
            assert_eq!(s.add_brushes_read(read, 0), None, "no brush is added");
            assert!(s.take_import_report().is_some());
        }
        assert!(s.missing_picture_names().is_empty(), "both were given");
        let kombu = library(&s).into_iter().next().expect("the brush");
        assert!(kombu.stock.shape.as_ref().is_some_and(|g| g.supplied));
        assert!(kombu.stock.grain.as_ref().is_some_and(|g| g.supplied));
    }
}
