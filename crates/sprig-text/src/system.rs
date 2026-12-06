//! The fonts installed on the machine, found by family name as a browser finds them: the font directories are
//! read once, on the first look up, and only each file's table directory and its `name`, `OS/2`, `head` and
//! `fvar` tables are read then. A family's files are read whole when a page first uses it.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::FaceInfo;

/// A face in an installed font file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Installed {
    pub path: PathBuf,
    /// Its index in a collection; 0 in a single font.
    pub index: u32,
    pub info: FaceInfo,
}

/// Installed faces by family name, lowercase.
#[derive(Debug, Default)]
pub(crate) struct Fonts {
    families: HashMap<String, Vec<Installed>>,
}

/// How deep the font directories are searched.
const MOST_DEPTH: usize = 8;

impl Fonts {
    /// The machine's fonts, read on the first call.
    pub fn installed() -> &'static Fonts {
        static FONTS: OnceLock<Fonts> = OnceLock::new();
        FONTS.get_or_init(|| Fonts::scan(&font_dirs()))
    }

    /// The fonts in `dirs` and the directories in them.
    pub fn scan(dirs: &[PathBuf]) -> Fonts {
        let mut fonts = Fonts::default();
        let mut files = Vec::new();
        for dir in dirs {
            collect(dir, 0, &mut files);
        }
        files.sort();
        files.dedup();
        for path in files {
            let Ok(mut file) = File::open(&path) else { continue };
            for (index, names, info) in describe(&mut file) {
                for name in names {
                    let faces = fonts.families.entry(name).or_default();
                    let face = Installed {
                        path: path.clone(),
                        index,
                        info,
                    };
                    if !faces.contains(&face) {
                        faces.push(face);
                    }
                }
            }
        }
        fonts
    }

    /// The installed faces of `family`, any case.
    pub fn faces(&self, family: &str) -> &[Installed] {
        let family = family.trim().to_lowercase();
        self.families.get(&family).map_or(&[], Vec::as_slice)
    }
}

/// Where this platform keeps fonts, the system's and the user's.
fn font_dirs() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(windows) {
        dirs.extend(env("WINDIR").or_else(|| env("SystemRoot")).map(|w| w.join("Fonts")));
        dirs.extend(env("LOCALAPPDATA").map(|l| l.join("Microsoft").join("Windows").join("Fonts")));
    } else if cfg!(target_os = "macos") {
        dirs.extend(["/System/Library/Fonts", "/Library/Fonts", "/Network/Library/Fonts"].map(PathBuf::from));
        dirs.extend(env("HOME").map(|h| h.join("Library").join("Fonts")));
    } else {
        let home = env("HOME");
        dirs.extend(
            env("XDG_DATA_HOME")
                .or_else(|| home.as_ref().map(|h| h.join(".local").join("share")))
                .map(|d| d.join("fonts")),
        );
        dirs.extend(home.map(|h| h.join(".fonts")));
        let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let data = if data.is_empty() {
            "/usr/local/share:/usr/share"
        } else {
            &data
        };
        dirs.extend(
            data.split(':')
                .filter(|d| !d.is_empty())
                .map(|d| Path::new(d).join("fonts")),
        );
    }
    dirs
}

/// Adds the font files under `dir` to `files`.
fn collect(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
            if depth < MOST_DEPTH {
                collect(&path, depth + 1, files);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["ttf", "otf", "ttc", "otc"].iter().any(|x| e.eq_ignore_ascii_case(x)))
        {
            files.push(path);
        }
    }
}

/// Reads parts of a font file.
pub(crate) trait Source {
    /// `len` bytes at `offset`, or `None` past the end.
    fn at(&mut self, offset: u32, len: u32) -> Option<Vec<u8>>;
}

impl Source for File {
    fn at(&mut self, offset: u32, len: u32) -> Option<Vec<u8>> {
        // No table this reads is near this long; a larger length is a broken file.
        if len > 1 << 20 {
            return None;
        }
        self.seek(SeekFrom::Start(u64::from(offset))).ok()?;
        let mut buf = vec![0; len as usize];
        self.read_exact(&mut buf).ok()?;
        Some(buf)
    }
}

impl Source for &[u8] {
    fn at(&mut self, offset: u32, len: u32) -> Option<Vec<u8>> {
        let start = offset as usize;
        self.get(start..start.checked_add(len as usize)?).map(<[u8]>::to_vec)
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// The faces in a font file: for each, its index, its family names (lowercase) and what it is. A file that isn't
/// an OpenType font or collection has none.
pub(crate) fn describe(src: &mut impl Source) -> Vec<(u32, Vec<String>, FaceInfo)> {
    let Some(head) = src.at(0, 12) else { return Vec::new() };
    let offsets = match &head[..4] {
        b"ttcf" => {
            let count = u32_at(&head, 8).unwrap_or(0).min(256);
            match src.at(12, count * 4) {
                Some(b) => (0..count as usize).filter_map(|i| u32_at(&b, i * 4)).collect(),
                None => Vec::new(),
            }
        }
        [0, 1, 0, 0] | b"OTTO" | b"true" => vec![0],
        _ => Vec::new(),
    };
    offsets
        .into_iter()
        .enumerate()
        .filter_map(|(index, offset)| {
            let (names, info) = describe_face(src, offset)?;
            Some((index as u32, names, info))
        })
        .collect()
}

/// The family names and what the face at `offset` is.
fn describe_face(src: &mut impl Source, offset: u32) -> Option<(Vec<String>, FaceInfo)> {
    let header = src.at(offset, 12)?;
    let count = u32::from(u16_at(&header, 4)?);
    let records = src.at(offset.checked_add(12)?, count * 16)?;
    let mut table = |tag: &[u8; 4]| -> Option<Vec<u8>> {
        let i = (0..count as usize).find(|&i| &records[i * 16..i * 16 + 4] == tag)?;
        src.at(u32_at(&records, i * 16 + 8)?, u32_at(&records, i * 16 + 12)?)
    };
    let names = family_names(&table(b"name")?);
    if names.is_empty() {
        return None;
    }
    let mut info = FaceInfo::default();
    if let Some(os2) = table(b"OS/2") {
        let weight = u16_at(&os2, 4).unwrap_or(400);
        // Some old fonts give weights on a 1 to 9 scale.
        info.weight = if weight < 10 { weight * 100 } else { weight }.clamp(1, 1000);
        let selection = u16_at(&os2, 62).unwrap_or(0);
        // Italic, or oblique.
        info.italic = selection & 1 != 0 || selection & (1 << 9) != 0;
    } else if let Some(head) = table(b"head") {
        let style = u16_at(&head, 44).unwrap_or(0);
        info.weight = if style & 1 != 0 { 700 } else { 400 };
        info.italic = style & 2 != 0;
    }
    if let Some(fvar) = table(b"fvar") {
        info.variable_weight = weight_axis(&fvar);
    }
    Some((names, info))
}

/// A `wght` axis's range, from an `fvar` table.
fn weight_axis(fvar: &[u8]) -> Option<(u16, u16)> {
    let start = usize::from(u16_at(fvar, 4)?);
    let count = usize::from(u16_at(fvar, 8)?);
    let size = usize::from(u16_at(fvar, 10)?);
    (0..count).find_map(|i| {
        let axis = start + i * size;
        if fvar.get(axis..axis + 4)? != b"wght" {
            return None;
        }
        let fixed = |at: usize| u32_at(fvar, at).map(|v| (v as i32 >> 16).clamp(1, 1000) as u16);
        Some((fixed(axis + 4)?, fixed(axis + 12)?))
    })
}

/// The family names in a `name` table, lowercase: the typographic family (16) and the family (1), in every
/// language given, so that `Segoe UI` finds Segoe UI Semibold as well as `Segoe UI Semibold` does.
fn family_names(name: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let (Some(count), Some(strings)) = (u16_at(name, 2), u16_at(name, 4)) else {
        return names;
    };
    for i in 0..usize::from(count) {
        let r = 6 + i * 12;
        let field = |k: usize| u16_at(name, r + k * 2);
        let (Some(platform), Some(encoding), Some(id), Some(len), Some(at)) =
            (field(0), field(1), field(3), field(4), field(5))
        else {
            break;
        };
        if id != 1 && id != 16 {
            continue;
        }
        let start = usize::from(strings) + usize::from(at);
        let Some(bytes) = name.get(start..start + usize::from(len)) else {
            continue;
        };
        let text = match (platform, encoding) {
            // Unicode, or Windows' Unicode encodings: UTF-16, big-endian.
            (0, _) | (3, 0 | 1 | 10) => {
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_be_bytes(c))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            // Mac Roman: its ASCII half, which is what family names use.
            (1, 0) if bytes.is_ascii() => bytes.iter().map(|&b| b as char).collect(),
            _ => continue,
        };
        let text = text.trim().to_lowercase();
        if !text.is_empty() && !names.contains(&text) {
            names.push(text);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_the_built_in_fonts() {
        let faces = describe(&mut &crate::INTER[..]);
        assert_eq!(faces.len(), 1);
        let (index, names, info) = &faces[0];
        assert_eq!(*index, 0);
        assert!(names.iter().any(|n| n.starts_with("inter")), "{names:?}");
        assert_eq!((info.italic, info.variable_weight), (false, Some((100, 900))));
        let italic = describe(&mut &crate::INTER_ITALIC[..]);
        assert!(italic[0].2.italic);
    }

    #[test]
    fn turns_away_what_isnt_a_font() {
        assert!(describe(&mut &b"not a font at all"[..]).is_empty());
        assert!(describe(&mut &[0u8, 1, 0, 0, 0, 200][..]).is_empty());
        // A table directory that runs past the end.
        assert!(describe(&mut &crate::INTER[..40]).is_empty());
    }

    #[test]
    fn finds_fonts_in_directories_by_family() {
        let dir = std::env::temp_dir().join(format!("sprig-fonts-{}", std::process::id()));
        let nested = dir.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.join("Inter.TTF"), crate::INTER).unwrap();
        std::fs::write(nested.join("Inter-Italic.otf"), crate::INTER_ITALIC).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a font").unwrap();
        std::fs::write(dir.join("broken.ttf"), "not a font").unwrap();
        let fonts = Fonts::scan(std::slice::from_ref(&dir));
        let (_, names, _) = &describe(&mut &crate::INTER[..])[0];
        let faces = fonts.faces(&names[0].to_uppercase());
        assert_eq!(faces.len(), 2, "{faces:?}");
        assert!(faces.iter().any(|f| f.info.italic) && faces.iter().any(|f| !f.info.italic));
        assert!(fonts.faces("no such family").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
