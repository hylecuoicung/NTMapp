//! NTMapp: how an export replaces an earlier file (upstream issue #2793). It writes to a temporary
//! file beside the target, which takes the target's name once it is complete. An export that fails,
//! is cancelled or panics removes its temporary file: the earlier file stays as it was, and no half
//! file is left under the name that was asked for.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use rayon::prelude::*;

use super::{ExportError, Result};

/// What a temporary file's name ends in: no media extension, so nothing takes it for a finished file.
const PART: &str = ".part";
/// Most bytes of the target's name kept in the temporary one, which has to fit in 255.
const MAX_NAME: usize = 200;
/// Most symbolic links followed from one path, the limit Linux uses.
const MAX_LINKS: usize = 40;
/// How long Windows is asked again for a finished file's place: a virus scanner or a sync program may
/// hold it, or the file it replaces, for a while after it was closed.
const PATIENCE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(10) };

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
    /// beside it under a free name, which the error gives: a whole export is not thrown away, and
    /// the earlier file is never written over in place, which an interruption would leave half new.
    pub(crate) fn put(self) -> Result<()> {
        self.put_unless(&AtomicBool::new(false))
    }

    /// [`Staged::put`] for each of `files`. One that cannot take its place keeps none of the others
    /// from theirs, and after it the others are not waited for.
    pub(crate) fn put_all(files: Vec<Staged>) -> Result<()> {
        let given_up = AtomicBool::new(false);
        let put: Vec<Result<()>> = files.into_par_iter().map(|file| file.put_unless(&given_up)).collect();
        put.into_iter().collect()
    }

    /// [`Staged::put`], which waits for the place unless `given_up`, and says there when it did.
    fn put_unless(mut self, given_up: &AtomicBool) -> Result<()> {
        let temp = std::mem::take(&mut self.temp);
        let there = std::fs::symlink_metadata(&self.target).is_ok();
        let Err(why) = place(&temp, &self.target, there, given_up) else { return Ok(()) };
        let free = free_name(&self.target).filter(|free| std::fs::rename(&temp, free).or_else(|_| copy_new(&temp, free)).is_ok());
        let kept = free.unwrap_or(temp);
        let failed = if there { "could not be replaced" } else { "could not be written" };
        Err(ExportError::Io(format!("{} {failed} ({why}); the finished export is {}", self.target.display(), kept.display())))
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
/// renders and not after. The rename at the end needs the folder's permission only. NTMapp: a file that
/// another program has open is no reason: it may be closed by then, and if not the export is kept beside it.
pub(crate) fn check_writable(path: &str) -> Result<()> {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Ok(());
    }
    match OpenOptions::new().write(true).open(path) {
        Err(e) if !in_use(&e) => Err(ExportError::Io(format!("{path}: {e}"))),
        _ => Ok(()),
    }
}

/// Whether `e` says that another program has the file open and does not share it (Windows'
/// ERROR_SHARING_VIOLATION).
fn in_use(e: &io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(32)
}

/// Whether another program has the file at `path` open in a way that keeps it from being replaced, as
/// a player does that still shows the last export. Only Windows knows this.
#[cfg(windows)]
pub fn is_held(path: &str) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    /// The right that replacing a file takes (`DELETE`). Asking for it deletes nothing.
    const REPLACE: u32 = 0x0001_0000;
    OpenOptions::new().access_mode(REPLACE).open(path).is_err_and(|e| in_use(&e))
}

/// Whether another program keeps the file at `path` from being replaced: never here, where an open
/// file can be.
#[cfg(not(windows))]
pub fn is_held(_path: &str) -> bool {
    false
}

/// Remove what earlier exports to `target` left beside it when they were killed.
pub(crate) fn clear_left_over(target: &Path) {
    let name = target_name(target);
    clear(target.parent(), |of| of == name);
}

/// [`clear_left_over`] for every still of an image sequence exported to `path`
/// ([`crate::image_sequence_path`]), whatever its number, in one reading of the folder.
pub(crate) fn clear_left_over_stills(path: &str) {
    let first = PathBuf::from(crate::image_sequence_path(path, 0, 1));
    let (Some(stem), Some(ext)) = (Path::new(path).file_stem(), first.extension()) else { return };
    let (stem, ext) = (stem.to_string_lossy(), format!(".{}", ext.to_string_lossy()));
    clear(first.parent(), |of| of.strip_prefix(&*stem).and_then(|rest| rest.strip_suffix(ext.as_str())).is_some_and(digits));
}

/// Remove from `folder` the temporary files of killed exports to the names `ours` picks. An export
/// keeps at least one of its files locked while it runs, so a process with none locked has ended, and
/// nobody will want the others it left. One written just now may not have been locked yet.
fn clear(folder: Option<&Path>, ours: impl Fn(&str) -> bool) {
    let folder = folder.filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut left = Vec::new();
    let mut running = HashSet::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let tag = name.to_str().and_then(|n| n.strip_prefix('.')).and_then(|n| n.strip_suffix(PART)).and_then(|n| n.rsplit_once('.'));
        let Some((of, (process, n))) = tag.and_then(|(of, tag)| Some((of, tag.split_once('-')?))) else { continue };
        if !digits(process) || !digits(n) || !ours(of) {
            continue;
        }
        let old = entry.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(10))));
        if old && File::open(entry.path()).is_ok_and(|f| f.try_lock().is_ok()) {
            left.push((process.to_owned(), entry.path()));
        } else {
            running.insert(process.to_owned());
        }
    }
    for (_, path) in left.iter().filter(|(process, _)| !running.contains(process)) {
        let _ = std::fs::remove_file(path);
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// The start of the temporary names of an export to `target`: hidden where a leading dot does that.
fn temp_start(target: &Path) -> String {
    format!(".{}.", target_name(target))
}

/// As much of `target`'s name as its temporary ones hold.
fn target_name(target: &Path) -> String {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    name[..name.floor_char_boundary(MAX_NAME)].to_owned()
}

/// Give the finished `from` the name `to`. It takes the place of a file that is `there` in one step
/// or not at all.
fn place(from: &Path, to: &Path, there: bool, given_up: &AtomicBool) -> io::Result<()> {
    // with nothing there, `from` alone can be held, and it can be copied all the same
    let patience = if there { PATIENCE } else { PATIENCE / 10 };
    let start = web_time::Instant::now();
    let why = loop {
        let why = match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(why) => why,
        };
        let refused = !there && why.kind() == io::ErrorKind::PermissionDenied;
        if cfg!(not(windows)) || refused || given_up.load(Ordering::Relaxed) || start.elapsed() >= patience {
            break why;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    given_up.store(true, Ordering::Relaxed);
    // some shares let a file be made but not renamed
    copy_new(from, to).map_err(|_| why)
}

/// Copy `from` to `to`, where there must be no file yet, and remove it. A copy that fails leaves
/// nothing at `to`.
fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let mut whole = File::open(from)?;
    let mut copy = OpenOptions::new().write(true).create_new(true).open(to)?;
    let copied = io::copy(&mut whole, &mut copy);
    drop((whole, copy));
    let _ = std::fs::remove_file(if copied.is_ok() { from } else { to });
    copied.map(|_| ())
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
    fn the_stills_a_killed_export_left_are_cleared_and_those_of_a_running_one_stay() {
        let d = folder("left-stills");
        let left = |name: &str| {
            let file = File::create(d.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
            file
        };
        for name in [".shot000.png.1-0.part", ".shot0012.png.1-1.part", ".shots000.png.1-2.part", ".shot.png.1-3.part", ".shot000.jpg.1-4.part", "shot000.png"]
        {
            left(name);
        }
        // one still of another process is held open: that export goes on, and so do its other stills
        let running = left(".shot000.png.2-0.part");
        running.try_lock().unwrap();
        left(".shot001.png.2-1.part");
        clear_left_over_stills(&d.join("shot.png").to_string_lossy());
        let kept = [".shot.png.1-3.part", ".shot000.jpg.1-4.part", ".shot000.png.2-0.part", ".shot001.png.2-1.part", ".shots000.png.1-2.part", "shot000.png"];
        assert_eq!(names(&d), kept);
        drop(running);
        clear_left_over_stills(&d.join("shot.png").to_string_lossy());
        assert_eq!(names(&d), [".shot.png.1-3.part", ".shot000.jpg.1-4.part", ".shots000.png.1-2.part", "shot000.png"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Where a file can be made but not renamed (some shares), the copy takes the name that was asked
    /// for, and never that of a file that is there.
    #[test]
    fn a_file_that_cannot_be_renamed_is_copied_where_nothing_is_lost() {
        let d = folder("copy");
        let (part, target) = (d.join("part"), d.join("clip.mp4"));
        std::fs::write(&part, b"new").unwrap();
        std::fs::write(&target, b"earlier").unwrap();
        assert!(copy_new(&part, &target).is_err());
        assert_eq!((std::fs::read(&part).unwrap(), std::fs::read(&target).unwrap()), (b"new".to_vec(), b"earlier".to_vec()));
        std::fs::remove_file(&target).unwrap();
        copy_new(&part, &target).unwrap();
        assert_eq!((names(&d), std::fs::read(&target).unwrap()), (vec!["clip.mp4".to_string()], b"new".to_vec()));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A player that still shows the last export keeps it from being replaced: the earlier file stays
    /// whole and the new one is kept beside it.
    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_not_written_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = folder("held");
        let target = d.join("clip.mp4");
        std::fs::write(&target, b"earlier").unwrap();
        // others may read and write it, but not take it away
        let player = OpenOptions::new().read(true).share_mode(1 | 2).open(&target).unwrap();
        assert!(is_held(&target.to_string_lossy()));
        let why = Staged::holding(target.clone(), b"new").unwrap().put().unwrap_err().to_string();
        assert!(why.contains("could not be replaced") && why.contains("clip_2.mp4"), "{why}");
        assert_eq!((std::fs::read(&target).unwrap(), std::fs::read(d.join("clip_2.mp4")).unwrap()), (b"earlier".to_vec(), b"new".to_vec()));
        drop(player);
        assert!(!is_held(&target.to_string_lossy()));
        Staged::holding(target.clone(), b"new").unwrap().put().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A player that shares the last export for reading only had the next one refused before it began,
    /// although the question promises it beside the old one.
    #[cfg(windows)]
    #[test]
    fn an_export_to_a_file_shared_for_reading_only_is_kept_beside_it() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = folder("read-only-share");
        let target = d.join("clip.wav");
        std::fs::write(&target, b"earlier").unwrap();
        let path = target.to_string_lossy().into_owned();
        let (p, seq, sources) = crate::tests::project();
        let settings = crate::ExportSettings { format: crate::Format::Wav, path: path.clone(), ..Default::default() };
        let export = || crate::export(&p, seq, &settings, &sources, &crate::Progress::default());
        let player = OpenOptions::new().read(true).share_mode(1).open(&target).unwrap();
        assert!(is_held(&path));
        check_writable(&path).unwrap();
        let why = export().unwrap_err().to_string();
        assert!(why.contains("could not be replaced") && why.contains("clip_2.wav"), "{why}");
        assert_eq!(std::fs::read(&target).unwrap(), b"earlier");
        assert!(std::fs::read(d.join("clip_2.wav")).unwrap().starts_with(b"RIFF"));
        drop(player);
        // one that may not be written is refused as before
        let protect = |on: bool| {
            let mut rights = std::fs::metadata(&target).unwrap().permissions();
            rights.set_readonly(on);
            std::fs::set_permissions(&target, rights).unwrap();
        };
        protect(true);
        assert!(check_writable(&path).is_err() && export().is_err());
        assert_eq!(names(&d), ["clip.wav", "clip_2.wav"]);
        protect(false);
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
