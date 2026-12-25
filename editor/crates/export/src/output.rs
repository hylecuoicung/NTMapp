use super::format::ExportSettings;
use super::staged::{self, Staged};
use super::{Arc, ExportError, Mutex, Ordering, PoisonError, Progress, Result, Write, movie_date, pcm};

/// Receives in-memory export output: `(path, bytes)` per finished file.
#[derive(Clone)]
pub struct OutputSink(pub Arc<dyn Fn(&str, Vec<u8>) -> std::io::Result<()> + Send + Sync>);

impl std::fmt::Debug for OutputSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutputSink")
    }
}

/// How an audio-only export codes its samples.
pub(crate) enum AudioWriter {
    Pcm(pcm::PcmContainer),
    Flac(Box<craft_audio::flac::Encoder>),
}

/// An export's output file: on disk, or in memory for an [`OutputSink`].
pub(crate) enum Out {
    /// NTMapp: with the place a temporary file takes once it is complete ([`Staged`]). After the
    /// file, which is closed before `Staged` removes it.
    File(std::io::BufWriter<std::fs::File>, Option<Staged>),
    Mem(std::io::Cursor<Vec<u8>>),
}

impl Out {
    pub(crate) fn create(settings: &ExportSettings) -> Result<Out> {
        if let Some(file) = &settings.output_file {
            let file = file.try_clone().map_err(|e| ExportError::Io(e.to_string()))?;
            return Ok(Out::File(std::io::BufWriter::new(file), None));
        }
        Out::create_path(settings, &settings.path)
    }

    /// An output file at `path` (OP-Atom exports write several).
    pub(crate) fn create_path(settings: &ExportSettings, path: &str) -> Result<Out> {
        if settings.sink.is_some() {
            return Ok(Out::Mem(std::io::Cursor::new(Vec::new())));
        }
        if path == settings.path
            && let Some(file) = &settings.output_file
        {
            let file = file.try_clone().map_err(|e| ExportError::Io(e.to_string()))?;
            return Ok(Out::File(std::io::BufWriter::new(file), None));
        }
        let read = settings.format.is_mp4_with(settings.effective_multiplexer());
        // NTMapp: written beside `path`, which keeps an earlier file until this one is complete
        let (f, staged) = match staged::replaceable(path) {
            Some(target) => {
                staged::clear_left_over(&target);
                // read back to find where a movie holds its dates (`finish_movie`)
                let dated = settings.created.is_some() && matches!(settings.format.extension(), "mp4" | "mov" | "m4a");
                Staged::create(target, read || dated).map(|(f, staged)| (f, Some(staged)))
            }
            None => std::fs::OpenOptions::new().read(read).write(true).create(true).truncate(true).open(path).map(|f| (f, None)),
        }
        .map_err(|e| ExportError::Io(format!("{path}: {e}")))?;
        Ok(Out::File(std::io::BufWriter::new(f), staged))
    }

    /// NTMapp: everything is written: have it all in the file, so that what can still fail does so
    /// before the first of several files takes its place.
    pub(crate) fn complete(&mut self) -> Result<()> {
        let Out::File(w, staged) = self else { return Ok(()) };
        w.flush().and_then(|()| staged.as_ref().map_or(Ok(()), |s| s.complete(w.get_ref()))).map_err(|e| ExportError::Io(e.to_string()))
    }

    /// Flush (and hand in-memory output to the sink); returns the file size.
    pub(crate) fn finish(mut self, settings: &ExportSettings, progress: &Progress) -> Result<u64> {
        self.complete()?;
        not_cancelled(progress)?;
        self.put(settings, &settings.path)
    }

    /// NTMapp: [`Out::finish`] of an MPEG-4 or QuickTime file, which says when it was made.
    pub(crate) fn finish_movie(mut self, settings: &ExportSettings, progress: &Progress) -> Result<u64> {
        if let Some(date) = settings.created {
            movie_date::write_date(&mut self, date).map_err(|e| ExportError::Io(e.to_string()))?;
        }
        self.finish(settings, progress)
    }

    /// NTMapp: put the [complete](Out::complete) output in its place at `path`.
    pub(crate) fn put(self, settings: &ExportSettings, path: &str) -> Result<u64> {
        match self {
            Out::File(w, staged) => {
                // closed before it is moved: Windows moves no open file
                drop(w);
                staged.map_or(Ok(()), Staged::put)?;
                Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
            }
            Out::Mem(c) => write_output(settings, path, c.into_inner()),
        }
    }
}

/// NTMapp: an error once the export is cancelled. Asked again right before a file takes its place: the
/// last steps of a big movie take minutes, and a cancelled export keeps the earlier file to the end.
pub(crate) fn not_cancelled(progress: &Progress) -> Result<()> {
    if progress.cancel.load(Ordering::Relaxed) { Err(ExportError::Cancelled) } else { Ok(()) }
}

/// Whether `path` still names the open `file` (the same device and inode). Another process can
/// replace a reserved output's directory entry while the handle stays open; a write through the
/// handle then lands in a file nobody can reach. Where the identity cannot be read (non-Unix
/// targets) this says yes, as an unchecked write did before.
pub fn path_is_file(path: &str, file: &std::fs::File) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(path), file.metadata()) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, file);
        true
    }
}

/// Write one finished output file (to the sink when there is one); returns its size.
pub(crate) fn write_output(settings: &ExportSettings, path: &str, data: Vec<u8>) -> Result<u64> {
    let n = data.len() as u64;
    match (&settings.sink, &settings.output_file) {
        (Some(sink), _) => (sink.0)(path, data),
        // the primary file was reserved and opened by the caller: write through that handle, as
        // reopening the path would follow whatever replaced the entry in the meantime
        (None, Some(file)) if path == settings.path => (|| {
            let mut f = file.try_clone()?;
            f.set_len(0)?;
            std::io::Seek::rewind(&mut f)?;
            f.write_all(&data)?;
            f.flush()?;
            if path_is_file(path, &f) {
                Ok(())
            } else {
                Err(std::io::Error::other(format!("{path} was replaced while the export was written; the export was not saved there")))
            }
        })(),
        // NTMapp: a file already at `path` stays until this one is complete
        (None, _) => match staged::replaceable(path) {
            Some(target) => return Staged::holding(target, &data).map_err(|e| ExportError::Io(format!("{path}: {e}")))?.put().map(|()| n),
            None => std::fs::write(path, &data),
        },
    }
    .map_err(|e| ExportError::Io(e.to_string()))?;
    Ok(n)
}

/// NTMapp: write [`ExportSettings::side_files`], now that the export itself is in place.
pub(crate) fn write_side_files(settings: &ExportSettings) -> Result<()> {
    settings.side_files.iter().try_for_each(|(path, data)| write_output(settings, path, data.to_vec()).map(|_| ()))
}

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Out::File(w, _) => w.write(buf),
            Out::Mem(w) => w.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Out::File(w, _) => w.flush(),
            Out::Mem(w) => w.flush(),
        }
    }
}

impl std::io::Seek for Out {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            Out::File(w, _) => w.seek(pos),
            Out::Mem(w) => w.seek(pos),
        }
    }
}

impl std::io::Read for Out {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Out::File(w, _) => {
                // Fast-start muxing reads media back to shift it in place. Commit buffered
                // writes before reading through the same file handle and cursor.
                w.flush()?;
                std::io::Read::read(w.get_mut(), buf)
            }
            Out::Mem(w) => std::io::Read::read(w, buf),
        }
    }
}

/// An in-memory writer that stays reachable after the encoder that owns a clone is dropped.
#[derive(Clone, Default)]
pub(crate) struct SharedBuf(pub(crate) Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// NTMapp: an export cancelled while its last step runs keeps the earlier file and leaves nothing.
    #[test]
    fn an_export_cancelled_at_the_last_step_keeps_the_earlier_file() {
        let dir = std::env::temp_dir().join(format!("fc-cancelled-late-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.wav");
        std::fs::write(&path, b"earlier").unwrap();
        let settings = ExportSettings { path: path.to_string_lossy().into_owned(), format: crate::Format::Wav, ..Default::default() };
        let progress = Progress::default();
        let export = || {
            let mut out = Out::create(&settings).unwrap();
            out.write_all(b"new").unwrap();
            out
        };
        let out = export();
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(matches!(out.finish(&settings, &progress), Err(ExportError::Cancelled)));
        assert_eq!(std::fs::read(&path).unwrap(), b"earlier");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside it");
        progress.cancel.store(false, Ordering::Relaxed);
        assert_eq!(export().finish(&settings, &progress).unwrap(), 3);
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_displaced_reservation_is_an_error_and_the_replacement_is_kept() {
        let dir = std::env::temp_dir().join(format!("fc-displaced-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.gif");
        let path_str = path.to_string_lossy().into_owned();
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
        assert!(path_is_file(&path_str, &file));
        let settings = ExportSettings { path: path_str.clone(), output_file: Some(Arc::new(file)), ..Default::default() };
        assert_eq!(write_output(&settings, &path_str, b"gif".to_vec()).unwrap(), 3);
        assert_eq!(std::fs::read(&path).unwrap(), b"gif");
        // another process replaces the entry
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"theirs").unwrap();
        assert!(write_output(&settings, &path_str, b"gif".to_vec()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
