//! What importing a brush file came to, in words for the person who chose it: which brushes came in,
//! which came in with something standing in for what the file doesn't hold (a picture that comes with
//! the app that made it), which didn't come in and why. No brush is dropped, and no picture swapped
//! for ours, without it being said.

use procraft_engine::brush::{Brush, GrainFile};
use procraft_engine::brushfile::{self, BrushFile, Failure, Problem, Role, Texture};
use procraft_engine::textures::TEXTURE_SIZE;

/// One thing about an imported brush that isn't as its file has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A picture that comes with the app that made the file, and that the file doesn't hold: ours
    /// stands in for it, so the brush draws differently from the original.
    StandIn(Role, String),
    /// A plain picture that comes with the app that made the file (a round tip of some hardness,
    /// no grain at all): drawn as the same plain thing here.
    Preset(Role, String),
    /// The file's own picture can't be read as an image: ours stands in.
    Unusable(Role),
    /// The file's picture was left out: it is past the limits, or damaged.
    Refused(Role, Failure),
    /// The file's picture is larger than brush pictures are kept: its longer side, and what it is
    /// kept at.
    Reduced(Role, u32, u32),
    /// The dual brush's files wouldn't read: the brush has no second.
    NoSecond(Failure),
    /// A setting that is past what this app's control for it holds: held at the control's end, so
    /// the brush draws less of it than the file asks for. The file's key for it, the number the file
    /// holds and the number it is held at.
    Held { key: String, file: String, held: String },
}

impl Note {
    /// Whether the brush draws differently from the file's because of it (a plain preset, or a
    /// picture kept at a smaller size, is not as much).
    pub fn approximates(&self) -> bool {
        !matches!(self, Note::Preset(..) | Note::Reduced(..) | Note::Held { .. })
    }

    /// Whether a setting is held at the end of its control (the brush draws it less than the file
    /// asks for, but with every picture it has).
    pub fn limits(&self) -> bool {
        matches!(self, Note::Held { .. })
    }

    fn text(&self) -> String {
        match self {
            Note::StandIn(role, name) => format!(
                "the {} \u{201c}{name}\u{201d} comes with Procreate and isn't in the file: a stand-in is drawn",
                role.label()
            ),
            Note::Preset(role, name) => {
                format!(
                    "the {} \u{201c}{name}\u{201d} is one of Procreate's plain presets: drawn as ours",
                    role.label()
                )
            }
            Note::Unusable(role) => {
                format!("the {} picture in the file can't be read as an image: a stand-in is drawn", role.label())
            }
            Note::Refused(role, why) => {
                format!("the {} picture in the file was left out: {}", role.label(), why.text())
            }
            Note::Reduced(role, from, to) => {
                format!("the {} picture is {from} px across and kept at {to} px", role.label())
            }
            Note::NoSecond(why) => format!("its dual brush was left out: {}", why.text()),
            Note::Held { key, file, held } => {
                format!("{key} is {file} in the file, past the end of this app's control for it: held at {held}")
            }
        }
    }
}

/// What is off about one imported brush.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrushReport {
    pub name: String,
    /// About the brush itself.
    pub notes: Vec<Note>,
    /// About its dual brush's pictures.
    pub second: Vec<Note>,
}

impl BrushReport {
    /// Whether the brush (or its second) draws differently from the file's.
    pub fn approximated(&self) -> bool {
        self.notes.iter().chain(&self.second).any(Note::approximates)
    }

    /// Whether a setting of the brush (or its second) is held at the end of its control.
    pub fn limited(&self) -> bool {
        self.notes.iter().chain(&self.second).any(Note::limits)
    }
}

/// What importing a set file came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub set: String,
    /// How many brushes the set's list names (each once).
    pub listed: usize,
    /// The brushes that came in, in the list's order, with what is off about each.
    pub brushes: Vec<BrushReport>,
    /// The brushes of the list that didn't come in: their place in the list (from 1), their folder
    /// and why.
    pub failed: Vec<(usize, String, Failure)>,
    /// Folders the list names more than once.
    pub repeated: Vec<String>,
    /// Folders of the file holding a brush that the list doesn't name (not brought in).
    pub unlisted: Vec<String>,
    /// Entries of the file that share a name with another (the first is read).
    pub repeated_entries: usize,
    /// Settings the file holds that nothing here reads and that couldn't be kept either, and how many
    /// of the brushes hold each: these are lost.
    pub unread: Vec<(String, usize)>,
    /// Settings the file holds that no control here is for: kept with the brush and written out with
    /// it again, but drawing nothing here (a barrel roll's response, say, which a pen without one never
    /// gives); and how many of the brushes hold each.
    pub carried: Vec<(String, usize)>,
}

impl ImportReport {
    /// How many of the imported brushes draw with something standing in for what their files hold (or
    /// have no second brush).
    pub fn approximated(&self) -> usize {
        self.brushes.iter().filter(|b| b.approximated()).count()
    }

    /// How many of the imported brushes have a setting held at the end of its control.
    pub fn limited(&self) -> usize {
        self.brushes.iter().filter(|b| b.limited()).count()
    }

    /// The pictures the imported brushes name and their file doesn't hold, each once: the file name it
    /// would be supplied under (the last part of the name, as the first brush to name it gives it) and
    /// how many brushes name it. A picture is supplied by importing a file with exactly that name (see
    /// `supplied_pictures.rs`), so these are the names to look for.
    pub fn missing_pictures(&self) -> Vec<(String, usize)> {
        use crate::supplied_pictures::{key_of, last_part};
        let mut found: Vec<(String, String, usize)> = Vec::new();
        for brush in &self.brushes {
            let mut once: Vec<String> = Vec::new();
            for note in brush.notes.iter().chain(brush.second.iter()) {
                let Note::StandIn(_, name) = note else { continue };
                let key = key_of(name);
                if once.contains(&key) {
                    continue;
                }
                once.push(key.clone());
                match found.iter_mut().find(|(k, ..)| *k == key) {
                    Some((_, _, count)) => *count += 1,
                    None => found.push((key, last_part(name).trim().to_owned(), 1)),
                }
            }
        }
        found.into_iter().map(|(_, name, count)| (name, count)).collect()
    }

    /// Takes out of the report the stand-ins for pictures `held` says are at hand (by the name a brush
    /// gives the picture): they are given to the brushes right after the import, so they are not
    /// something to tell of.
    pub(crate) fn without_held(&mut self, held: &dyn Fn(&str) -> bool) {
        for brush in &mut self.brushes {
            for notes in [&mut brush.notes, &mut brush.second] {
                notes.retain(|note| !matches!(note, Note::StandIn(_, name) if held(name)));
            }
        }
    }

    /// Whether there is anything to tell the person: a brush that didn't come in or was changed.
    pub fn worth_telling(&self) -> bool {
        !self.failed.is_empty()
            || self.approximated() > 0
            || self.limited() > 0
            || self.brushes.is_empty()
            || !self.repeated.is_empty()
    }

    /// The opening lines of the account for the person: how many came in, which didn't, how many
    /// were drawn with a stand-in.
    fn account(&self) -> Vec<String> {
        let set = if self.set.trim().is_empty() {
            "The set".to_owned()
        } else {
            format!("\u{201c}{}\u{201d}", self.set.trim())
        };
        let mut parts = Vec::new();
        if self.brushes.is_empty() {
            parts.push(format!("None of {set}'s {} brushes could be read.", self.listed));
        } else {
            parts.push(format!(
                "{set}: {} of {} brushes imported.",
                self.brushes.len(),
                self.listed.max(self.brushes.len())
            ));
        }
        if !self.failed.is_empty() {
            let places: Vec<String> = self.failed.iter().take(4).map(|(at, _, _)| format!("#{at}")).collect();
            let more = self.failed.len().saturating_sub(places.len());
            let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
            parts.push(format!(
                "{} couldn't be read (place {}{tail} in its list).",
                self.failed.len(),
                places.join(", ")
            ));
        }
        let approximated = self.approximated();
        match approximated {
            0 => {}
            1 => parts.push(
                "1 uses pictures the file doesn't hold (they come with Procreate), so ours stand in and it will look different."
                    .to_owned(),
            ),
            n => parts.push(format!(
                "{n} use pictures the file doesn't hold (they come with Procreate), so ours stand in and they will look different."
            )),
        }
        match self.limited() {
            0 => {}
            1 => parts.push(
                "1 asks for a setting past the end of this app's control for it, so it is held at that end and it may look different."
                    .to_owned(),
            ),
            n => parts.push(format!(
                "{n} ask for a setting past the end of this app's control for it, so it is held at that end and they may look different."
            )),
        }
        parts
    }

    /// The short account for the person (a line or two), if there is anything to tell.
    pub fn summary(&self) -> Option<String> {
        if !self.worth_telling() {
            return None;
        }
        let mut parts = self.account();
        parts.push("The Share log in the app's menu has the details.".to_owned());
        Some(parts.join(" "))
    }

    /// The account the person is shown, if there is anything to tell: a few short paragraphs (it
    /// goes in an alert), naming the brushes that draw with a stand-in and why the others didn't
    /// come in. Each picture is in the log ([`ImportReport::lines`]).
    pub fn told(&self) -> Option<String> {
        if !self.worth_telling() {
            return None;
        }
        /// How many brushes are named before "and n more".
        const NAMED: usize = 5;
        /// How many that didn't come in are given a reason.
        const WHY: usize = 3;
        let and_more = |total: usize, named: usize| {
            if total > named { format!(" and {} more", total - named) } else { String::new() }
        };
        let mut parts = vec![self.account().join(" ")];
        let stood_in: Vec<String> =
            self.brushes.iter().filter(|b| b.approximated()).map(|b| format!("\u{201c}{}\u{201d}", b.name)).collect();
        if !stood_in.is_empty() {
            let named: Vec<&str> = stood_in.iter().take(NAMED).map(String::as_str).collect();
            parts.push(format!("Drawn with stand-ins: {}{}.", named.join(", "), and_more(stood_in.len(), NAMED)));
        }
        let missing = self.missing_pictures();
        if !missing.is_empty() {
            let list: Vec<String> = missing
                .iter()
                .take(NAMED + 1)
                .map(|(name, count)| format!("{name} ({count} brush{})", if *count == 1 { "" } else { "es" }))
                .collect();
            parts.push(format!(
                "Pictures the file names and doesn't hold: {}{}. To use the real ones, import each picture file (or a zip of them) with the same Import button; a picture goes to the brushes that name a picture with exactly its file name.",
                list.join(", "),
                and_more(missing.len(), NAMED + 1)
            ));
        }
        let held: Vec<String> =
            self.brushes.iter().filter(|b| b.limited()).map(|b| format!("\u{201c}{}\u{201d}", b.name)).collect();
        if !held.is_empty() {
            let named: Vec<&str> = held.iter().take(NAMED).map(String::as_str).collect();
            parts.push(format!(
                "Settings held at the end of a control: {}{}.",
                named.join(", "),
                and_more(held.len(), NAMED)
            ));
        }
        if !self.failed.is_empty() {
            let why: Vec<String> =
                self.failed.iter().take(WHY).map(|(at, _, why)| format!("#{at} ({})", why.text())).collect();
            parts.push(format!("Not imported: {}{}.", why.join(", "), and_more(self.failed.len(), WHY)));
        }
        parts.push("The Share log in the app's menu has every detail.".to_owned());
        Some(parts.join("\n\n"))
    }

    /// The full account, a line each, for the app's log.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "brush import \u{201c}{}\u{201d}: {} of {} listed brushes read, {} approximated, {} with a setting held at a control's end, {} not read",
            self.set,
            self.brushes.len(),
            self.listed,
            self.approximated(),
            self.limited(),
            self.failed.len()
        )];
        for (at, folder, why) in &self.failed {
            lines.push(format!("  not imported: brush {at} of the list (folder {folder}): {}", why.text()));
        }
        for folder in &self.repeated {
            lines.push(format!("  the set's list names folder {folder} more than once: read once"));
        }
        if !self.unlisted.is_empty() {
            lines.push(format!(
                "  {} folder(s) of the file hold a brush the set's list doesn't name (not imported): {}",
                self.unlisted.len(),
                self.unlisted.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        if self.repeated_entries > 0 {
            lines.push(format!(
                "  {} entries of the file share a name with an earlier one: the first is read",
                self.repeated_entries
            ));
        }
        for brush in &self.brushes {
            for note in &brush.notes {
                lines.push(format!("  {}: {}", brush.name, note.text()));
            }
            for note in &brush.second {
                lines.push(format!("  {} (its dual brush): {}", brush.name, note.text()));
            }
        }
        let missing = self.missing_pictures();
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|(name, n)| format!("{name} ({n})")).collect();
            lines.push(format!(
                "  pictures the brushes name and the file doesn't hold (supply one by importing a picture file with exactly this name; brushes naming each): {}",
                list.join(", ")
            ));
        }
        if !self.carried.is_empty() {
            let list: Vec<String> = self.carried.iter().map(|(k, n)| format!("{k} ({n})")).collect();
            lines.push(format!(
                "  settings in the file that no control here is for (kept with each brush and written out with it again; they draw nothing here; brushes holding each): {}",
                list.join(", ")
            ));
        }
        if !self.unread.is_empty() {
            let list: Vec<String> = self.unread.iter().map(|(k, n)| format!("{k} ({n})")).collect();
            lines.push(format!(
                "  settings in the file that this app neither reads nor keeps, so they are lost (brushes holding each): {}",
                list.join(", ")
            ));
        }
        lines
    }
}

/// A number for the person: three places at most, no trailing zeros.
fn number(v: f64) -> String {
    let text = format!("{v:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The stock pictures of Procreate that are plain: a round tip at some hardness, or no picture at all.
/// (Ours draws each as the same plain thing; it is any other picture of Procreate's that stands in.)
pub(crate) fn is_plain_preset(name: &str) -> bool {
    let file = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s);
    matches!(
        stem,
        "brush-preset-blank"
            | "brush-preset-hard"
            | "brush-preset-medium-hard"
            | "brush-preset-medium"
            | "brush-preset-soft"
            | "brush-preset-ultra-soft"
    )
}

/// What the image bytes' own header says its width and height are, without decoding it.
pub(crate) fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    if let Ok(reader) = decoder.read_info() {
        let info = reader.info();
        return Some((info.width, info.height));
    }
    image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg).into_dimensions().ok()
}

/// The notes of one texture of a brush: `drawn` says whether the brush has what the image gave it
/// (its source, or a stock stand-in's), and `kept` the side its full image was kept at (if it was).
fn texture_notes(role: Role, texture: &Texture, drawn: bool, kept: Option<u32>, problems: &[Problem]) -> Vec<Note> {
    let mut notes = Vec::new();
    for problem in problems {
        if let Problem::Image(r, why) = problem
            && *r == role
        {
            notes.push(Note::Refused(role, *why));
        }
    }
    match texture {
        Texture::None => {}
        Texture::Stock { name, .. } => {
            // the file's picture that wouldn't read already has its note; the stock name is what stands in
            if is_plain_preset(name) {
                notes.push(Note::Preset(role, name.clone()));
            } else {
                notes.push(Note::StandIn(role, name.clone()));
            }
        }
        Texture::Image { bytes, .. } => {
            if !drawn {
                notes.push(Note::Unusable(role));
            } else if let Some((w, h)) = picture_size(bytes) {
                let longest = w.max(h);
                let held = kept.unwrap_or(TEXTURE_SIZE as u32);
                if longest > held && longest > TEXTURE_SIZE as u32 {
                    notes.push(Note::Reduced(role, longest, held));
                }
            }
        }
    }
    notes
}

/// What is off about `brush`, made of `file`.
pub(crate) fn report_for(file: &BrushFile, brush: &Brush) -> BrushReport {
    let side = |g: Option<&GrainFile>| g.and_then(|g| g.full.as_ref()).map(|f| f.side);
    let mut notes = Vec::new();
    notes.extend(texture_notes(
        Role::Shape,
        &file.shape,
        brush.shape.source.is_some(),
        brush.shape_file.as_ref().map(|f| f.full.side),
        &file.problems,
    ));
    notes.extend(texture_notes(
        Role::Grain,
        &file.grain,
        brush.grain.source.is_some(),
        side(brush.grain_file.as_ref()),
        &file.problems,
    ));
    notes.extend(texture_notes(Role::Metallic, &file.metallic, brush.metallic.source.is_some(), None, &file.problems));
    notes.extend(texture_notes(
        Role::Roughness,
        &file.roughness,
        brush.roughness.source.is_some(),
        None,
        &file.problems,
    ));
    for problem in &file.problems {
        if let Problem::Second(why) = problem {
            notes.push(Note::NoSecond(*why));
        }
    }
    // (what the control holds is what the brush draws: a file's number past its end is told of)
    for (control, value) in &file.settings {
        if let Some(held) = brushfile::held_at_the_end(control, *value) {
            notes.push(Note::Held { key: held.key.to_owned(), file: number(held.file), held: number(held.held) });
        }
    }
    let second = match (&file.secondary, &brush.secondary) {
        (Some(file), Some(brush)) => report_for(file, brush).notes,
        _ => Vec::new(),
    };
    BrushReport { name: brush.name.clone(), notes, second }
}

/// The settings (by name) that nothing here reads, from the list of each brush file's, each with how
/// many of the files hold it.
pub(crate) fn unread_settings<'a>(keys_of_each: impl Iterator<Item = &'a Vec<String>>) -> Vec<(String, usize)> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for keys in keys_of_each {
        for key in keys {
            *counts.entry(key.clone()).or_default() += 1;
        }
    }
    counts.into_iter().collect()
}
