//! NTMapp: how an export replaces an earlier file (upstream issue #2793). It writes to a temporary
//! file beside the target, which takes the target's name once it is complete. An export that fails,
//! is cancelled or panics removes its temporary file: the earlier file stays as it was, and no half
//! file is left under the name that was asked for.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::{ExportError, Result};

/// What a temporary file's name ends in: no media extension, so nothing takes it for a finished file.
const PART: &str = ".part";
/// Most bytes of the target's name kept in the temporary one, which has to fit in 255.
const MAX_NAME: usize = 200;
/// Most symbolic links followed from one path, the limit Linux uses.
const MAX_LINKS: usize = 40;

/// A file on its way to `target`, written under a name of its own beside it. Dropped before
/// [`Staged::put`] it is removed, so close the file first.
pub(crate) struct Staged {
    /// Empty once there is nothing left to remove.
    temp: PathBuf,
    target: PathBuf,
}

impl Staged {
    /// Begin the file for `target` ([`replaceable`]).
    pub(crate) fn create(target: PathBuf, read: bool) -> io::Result<(File, Staged)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let start = temp_start(&target);
        for _ in 0..1000 {
            let temp = target.with_file_name(format!("{start}{}-{}{PART}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match OpenOptions::new().read(read).write(true).create_new(true).open(&temp) {
                Ok(file) => {
                    // held while the file is open, so that `clear_left_over` can tell it from one
                    // whose export was killed; a file system without locks has none cleared
                    let _ = file.try_lock();
                    return Ok((file, Staged { temp, target }));
                }
                // left by a program that had this process id
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("too many unfinished exports beside it"))
    }

    /// A complete file with `data` for `target`, not at its place yet.
    pub(crate) fn holding(target: PathBuf, data: &[u8]) -> io::Result<Staged> {
        let (mut file, staged) = Staged::create(target, false)?;
        // closed before `staged` can remove it
        let written = file.write_all(data);
        staged.take_permissions(&file);
        drop(file);
        written.map(|()| staged)
    }

    /// `file` is complete. One that replaces another goes to the disk before the other goes away: a
    /// power cut right after the export would otherwise leave neither. File systems that cannot say
    /// when a file is there (some network shares) are taken at their word.
    pub(crate) fn complete(&self, file: &File) -> io::Result<()> {
        if !self.target.exists() {
            return Ok(());
        }
        self.take_permissions(file);
        match file.sync_all() {
            // macOS reports a share that has no sync as error 45, a kind of its own
            Err(e)
                if !matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput)
                    && !(cfg!(target_os = "macos") && e.raw_os_error() == Some(45)) =>
            {
                Err(e)
            }
            _ => Ok(()),
        }
    }

    /// Give `file` the access rights of the file it replaces, as writing over that one kept them.
    fn take_permissions(&self, file: &File) {
        if let Ok(earlier) = std::fs::metadata(&self.target) {
            let _ = file.set_permissions(earlier.permissions());
        }
    }

    /// Put the closed file in its place. When it cannot replace the one that is there, it stays
    /// beside it under a free name, which the error gives: a whole export is not thrown away.
    pub(crate) fn put(mut self) -> Result<()> {
        let temp = std::mem::take(&mut self.temp);
        let Err(why) = replace(&temp, &self.target) else { return Ok(()) };
        let free = free_name(&self.target).filter(|free| std::fs::rename(&temp, free).is_ok());
        let kept = free.unwrap_or(temp);
        Err(ExportError::Io(format!("{} could not be replaced ({why}); the finished export is {}", self.target.display(), kept.display())))
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.temp.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.temp);
        }
    }
}

/// The file an export to `path` replaces or creates: where `path` leads, as a link there stays a
/// link. `None` when something else is there (a device, a pipe, a folder): that is opened itself.
pub(crate) fn replaceable(path: &str) -> Option<PathBuf> {
    let mut target = PathBuf::from(path);
    for _ in 0..MAX_LINKS {
        let Ok(next) = std::fs::read_link(&target) else { break };
        // a relative one starts at the link's folder; `join` keeps an absolute one
        target = target.parent().unwrap_or(Path::new("")).join(next);
    }
    std::fs::metadata(&target).map_or(true, |m| m.is_file()).then_some(target)
}

/// An error when the file at `path` may not be written, so that an export is refused before it
/// renders and not after. The rename at the end needs the folder's permission only.
pub(crate) fn check_writable(path: &str) -> Result<()> {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Ok(());
    }
    OpenOptions::new().write(true).open(path).map(|_| ()).map_err(|e| ExportError::Io(format!("{path}: {e}")))
}

/// Remove what earlier exports to `target` left beside it when they were killed: nobody holds those
/// files any more. One written just now may not have been locked yet.
pub(crate) fn clear_left_over(target: &Path) {
    let start = temp_start(target);
    let folder = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let tag = name.to_str().and_then(|n| n.strip_prefix(start.as_str())).and_then(|n| n.strip_suffix(PART)).and_then(|n| n.split_once('-'));
        let old = || entry.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(10))));
        let free = || File::open(entry.path()).is_ok_and(|f| f.try_lock().is_ok());
        if tag.is_some_and(|(process, n)| digits(process) && digits(n)) && old() && free() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The start of the temporary names of an export to `target`: hidden where a leading dot does that.
fn temp_start(target: &Path) -> String {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    format!(".{}.", &name[..name.floor_char_boundary(MAX_NAME)])
}

/// Move the finished `from` over `to`.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    // Windows: a virus scanner may hold a file for a moment after it was closed
    let mut tries = if cfg!(windows) { 10 } else { 0 };
    let why = loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if tries == 0 => break e,
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
        tries -= 1;
    };
    // Windows: a file another program has open, as a player that still shows the last export, can be
    // written although it cannot be replaced. The new one is whole by now and goes over it at once.
    if copy_over(from, to).is_err() {
        return Err(why);
    }
    let _ = std::fs::remove_file(from);
    Ok(())
}

/// Write the bytes of `from` over those of the file `to`.
fn copy_over(from: &Path, to: &Path) -> io::Result<()> {
    let mut from = File::open(from)?;
    let mut to = OpenOptions::new().write(true).open(to)?;
    let n = io::copy(&mut from, &mut to)?;
    to.set_len(n)
}

/// `clip.mp4` → the first of `clip_2.mp4`, `clip_3.mp4`, … that no file has.
fn free_name(target: &Path) -> Option<PathBuf> {
    let stem = target.file_stem()?.to_string_lossy();
    let ext = target.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..1000).map(|n| target.with_file_name(format!("{stem}_{n}{ext}"))).find(|p| std::fs::symlink_metadata(p).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("filmcraft-staged-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn the_earlier_file_goes_only_when_the_new_one_is_put_in_its_place() {
        let d = folder("put");
        let target = d.join("clip.mp4");
        std::fs::write(&target, b"earlier").unwrap();
        // given up half way
        let (mut file, staged) = Staged::create(target.clone(), true).unwrap();
        file.write_all(b"hal").unwrap();
        assert_eq!(names(&d).len(), 2);
        drop(file);
        drop(staged);
        assert_eq!((names(&d), std::fs::read(&target).unwrap()), (vec!["clip.mp4".to_string()], b"earlier".to_vec()));
        // complete
        let staged = Staged::holding(target.clone(), b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"earlier");
        staged.put().unwrap();
        assert_eq!((names(&d), std::fs::read(&target).unwrap()), (vec!["clip.mp4".to_string()], b"new".to_vec()));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Where the file at the target cannot be replaced (here a folder is in its place by then), the
    /// finished one is kept under a name that can be used and the error gives it.
    #[test]
    fn a_finished_export_that_cannot_take_its_place_is_kept() {
        let d = folder("kept");
        let target = d.join("clip.mp4");
        std::fs::write(d.join("clip_2.mp4"), b"taken").unwrap();
        let staged = Staged::holding(target.clone(), b"new").unwrap();
        std::fs::create_dir_all(target.join("inside")).unwrap();
        let why = staged.put().unwrap_err().to_string();
        assert!(why.contains("clip_3.mp4"), "{why}");
        assert_eq!(std::fs::read(d.join("clip_3.mp4")).unwrap(), b"new");
        assert_eq!(names(&d), ["clip.mp4", "clip_2.mp4", "clip_3.mp4"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_what_killed_exports_to_the_same_name_left_is_cleared() {
        let d = folder("left-over");
        let target = d.join("clip.mp4");
        let (running, staged) = Staged::create(target.clone(), true).unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        let left = |name: &str| {
            let file = File::create(d.join(name)).unwrap();
            file.set_modified(long_ago).unwrap();
        };
        for name in [".clip.mp4.1-0.part", ".clip.mp4.mine.part", ".other.mp4.1-0.part", "clip.mp4"] {
            left(name);
        }
        // one of a running export, although nothing was written to it for a while
        running.set_modified(long_ago).unwrap();
        clear_left_over(&target);
        let now = names(&d);
        assert_eq!(now.len(), 4, "{now:?}");
        assert!(!now.contains(&".clip.mp4.1-0.part".to_string()), "{now:?}");
        drop(running);
        staged.put().unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_of_the_greatest_length_can_be_exported_to() {
        let d = folder("long");
        for name in [format!("{}.mp4", "a".repeat(251)), format!("{}.mp4", "é".repeat(125))] {
            Staged::holding(d.join(&name), b"new").unwrap().put().unwrap();
            assert_eq!(std::fs::read(d.join(&name)).unwrap(), b"new");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_a_link_and_its_file_keeps_its_access_rights() {
        use std::os::unix::fs::PermissionsExt;
        let d = folder("link");
        std::fs::create_dir(d.join("renders")).unwrap();
        let file = d.join("renders").join("final.mp4");
        std::fs::write(&file, b"earlier").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = d.join("clip.mp4");
        std::os::unix::fs::symlink("renders/final.mp4", &link).unwrap();
        let target = replaceable(&link.to_string_lossy()).unwrap();
        assert_eq!(target, file);
        Staged::holding(target, b"new").unwrap().put().unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read(&link).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // what is no file is not replaced
        assert!(replaceable("/dev/null").is_none() && replaceable(&d.to_string_lossy()).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
