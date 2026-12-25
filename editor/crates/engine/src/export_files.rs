//! NTMapp: the files an export writes against those that are there already: which of them it would
//! replace, and that none of them is media of the project (upstream issue #2793).
//!
//! An image sequence has thousands of stills and a project thousands of items, often on a network
//! share where every question takes its time. So the stills are looked up in one reading of their
//! folder, and only the media that has the name of one of the files is looked at on the disk.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use filmcraft_media::MediaKind;
use filmcraft_media::sequence::Numbered;
use filmcraft_project::{MediaRef, Project};

use crate::{EngineError, Result, Session};

/// Most files that are asked about one by one, without reading their folder.
const FEW: usize = 8;

/// Those of `files` that are there: the export replaces them. An error when one of them is media in
/// the project now or in the version `project` of it: the export would replace the footage it is made
/// from.
pub(crate) fn replaced(s: &Session, project: &Project, files: Vec<String>) -> Result<Vec<String>> {
    if s.services.export_in_memory() {
        return Ok(Vec::new());
    }
    let there = Existing::of(files, FEW);
    let now: &Project = &s.project;
    let versions = [Some(project), Some(now).filter(|now| !std::ptr::eq(*now, project))];
    match versions.into_iter().flatten().find_map(|project| there.used_in(s, project)) {
        Some((file, name)) => Err(EngineError::Other(format!(
            "{file} is used in this project as “{name}”: exporting there would replace the project's own media. Choose another file name."
        ))),
        None => Ok(there.files.into_iter().map(|f| f.file).collect()),
    }
}

/// A file that is there.
#[derive(Debug, PartialEq)]
struct There {
    /// As the export names it.
    file: String,
    /// Where it leads ([`real`]).
    at: String,
    /// The folder it is named in ([`real`]).
    folder: String,
}

/// Those of an export's files that are there.
struct Existing {
    files: Vec<There>,
    /// Places in `files` by [`name`]: the name the export gives and that of the file it leads to.
    by_name: HashMap<String, Vec<usize>>,
}

impl Existing {
    /// Look for `files`, one by one when there are at most `few`.
    fn of(files: Vec<String>, few: usize) -> Existing {
        let read = files.len() > few;
        let mut folders: HashMap<PathBuf, Folder> = HashMap::new();
        let files: Vec<There> = files
            .into_iter()
            .filter_map(|file| {
                let path = Path::new(&file);
                let folder = folders.entry(folder_of(path)).or_insert_with_key(|folder| Folder::of(folder, read));
                let at = match path.file_name().filter(|name| folder.plain.contains(*name)) {
                    Some(name) => spelled(Path::new(&folder.at).join(name)),
                    None if path.exists() => real(path),
                    None => return None,
                };
                let folder = folder.at.clone();
                Some(There { file, at, folder })
            })
            .collect();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, there) in files.iter().enumerate() {
            let (named, leads_to) = (name(&there.file), name(&there.at));
            if leads_to != named {
                by_name.entry(leads_to).or_default().push(i);
            }
            by_name.entry(named).or_default().push(i);
        }
        Existing { files, by_name }
    }

    /// One of these files that is the media or the proxy of an item of `project`, and that item's name.
    fn used_in(&self, s: &Session, project: &Project) -> Option<(&str, String)> {
        if self.files.is_empty() {
            return None;
        }
        project.items.values().find_map(|item| {
            let m = item.as_media()?;
            let path = |media: &MediaRef| match media {
                MediaRef::File { path } => Some(s.media.follow(path).unwrap_or_else(|_| path.clone())),
                MediaRef::Generator(_) => None,
            };
            let sequence = m.info.kind == MediaKind::ImageSequence;
            let read = m.last_read.as_ref().map(|r| r.file.as_str());
            let media = path(&m.media).and_then(|p| self.same(&p, read).or_else(|| self.still_of(&p).filter(|_| sequence)));
            let there = media.or_else(|| m.proxy.as_ref().and_then(path).and_then(|p| self.same(&p, None)))?;
            Some((there.file.as_str(), item.name.clone()))
        })
    }

    /// The one that is the file at `path`, last read under the name `read`.
    fn same(&self, path: &str, read: Option<&str>) -> Option<&There> {
        let names = [Some(name(path)), read.map(name)];
        let mut called = names.iter().flatten().filter_map(|n| self.by_name.get(n)).flatten().filter_map(|i| self.files.get(*i)).peekable();
        called.peek()?;
        let at = real(Path::new(path));
        called.find(|there| there.at == at)
    }

    /// The one that is a frame of the image sequence starting with `first`: a project stores the first
    /// still only, and every later number beside it is a frame.
    fn still_of(&self, first: &str) -> Option<&There> {
        let numbered = Numbered::parse(first)?;
        let is_later = |there: &&There| numbered.number_of(file_name(&there.file)).is_some_and(|n| n >= numbered.number);
        let mut later = self.files.iter().filter(is_later).peekable();
        later.peek()?;
        let folder = real(&folder_of(Path::new(first)));
        later.find(|there| there.folder == folder)
    }
}

/// A folder an export writes to.
struct Folder {
    /// Where it is ([`real`]).
    at: String,
    /// The files in it that are no links, when it was read.
    plain: std::collections::HashSet<OsString>,
}

impl Folder {
    fn of(folder: &Path, read: bool) -> Folder {
        let entries = read.then(|| std::fs::read_dir(folder).ok()).flatten().into_iter().flatten().flatten();
        let plain = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name()).collect();
        Folder { at: real(folder), plain }
    }
}

/// Where a path leads, in the file system's own spelling; its text where the drive cannot tell (some RAM
/// disks).
fn real(path: &Path) -> String {
    spelled(std::fs::canonicalize(path).or_else(|_| std::path::absolute(path)).unwrap_or_else(|_| path.to_path_buf()))
}

/// A real path as text that can be compared.
fn spelled(path: PathBuf) -> String {
    let path = path.to_string_lossy().into_owned();
    if cfg!(windows) { path.to_lowercase() } else { path }
}

/// The folder part of a path; `.` for a bare name.
fn folder_of(path: &Path) -> PathBuf {
    path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A file's name, to find those that may be the same file.
fn name(path: &str) -> String {
    file_name(path).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long sequence, looked up in one reading of its folder, is found the way each still is alone.
    #[test]
    fn many_files_are_found_as_each_of_them_is_alone() {
        let dir = std::env::temp_dir().join(format!("filmcraft-export-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        for n in 0..20 {
            std::fs::write(dir.join(format!("Shot{n:03}.png")), b"still").unwrap();
        }
        let _ = std::fs::remove_file(dir.join("Shot007.png"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("Shot001.png"), dir.join("Shot020.png")).unwrap();
        let mut files: Vec<String> = (0..25).map(|n| dir.join(format!("Shot{n:03}.png")).to_string_lossy().into_owned()).collect();
        files.push(dir.join("inner/../Shot003.png").to_string_lossy().into_owned());
        files.push(dir.join("inner").to_string_lossy().into_owned());
        let (at_once, alone) = (Existing::of(files.clone(), 0), Existing::of(files, usize::MAX));
        assert_eq!(at_once.files, alone.files);
        assert_eq!(at_once.by_name, alone.by_name);
        assert_eq!(at_once.files.len(), 19 + usize::from(cfg!(unix)) + 2);
        let first = dir.join("Shot002.png").to_string_lossy().into_owned();
        assert!(at_once.still_of(&first).is_some_and(|there| there.file.ends_with("Shot002.png")));
        assert!(at_once.still_of(&dir.join("inner/Shot002.png").to_string_lossy()).is_none(), "another folder");
        assert!(at_once.same(&first, None).is_some() && at_once.same(&dir.join("Shot007.png").to_string_lossy(), None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
