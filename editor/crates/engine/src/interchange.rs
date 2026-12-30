//! Interchange documents (CMX 3600 EDL, FCP7 XML, FCPXML, OTIO, AAF, OMF) ↔ the session's project.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use filmcraft_interchange::{ExportOptions, Format, ImportOptions};
use filmcraft_project::{BinId, ItemId, ItemKind, MediaRef};
use filmcraft_time::{FrameRate, Tick};

use crate::{EngineError, Result, Session};

/// File extensions of the interchange documents `file.import` reads (lower case). The Media
/// Browser lists the same set.
pub const EXTENSIONS: [&str; 8] = ["edl", "xml", "fcpxml", "otio", "aaf", "omf", "omfi", "prproj"];

/// The interchange format of a file, if it is one (by content, with the extension as a hint).
pub fn detect(path: &str, bytes: &[u8]) -> Option<Format> {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if !ext.as_deref().is_some_and(|e| EXTENSIONS.contains(&e)) {
        return None;
    }
    filmcraft_interchange::detect(bytes, ext.as_deref())
}

/// NTMapp: whether `path` is named as an interchange document ([`EXTENSIONS`]), whatever it holds.
pub fn has_extension(path: &str) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

pub(crate) fn report_json(r: &filmcraft_interchange::Report) -> Vec<String> {
    r.entries.iter().map(|e| if e.count > 1 { format!("{} (×{})", e.message, e.count) } else { e.message.clone() }).collect()
}

/// NTMapp: what is said of the clips that [`filmcraft_interchange::place_channels`] counts.
pub(crate) const PARTED: &str = "a clip that plays its left and right from two sound streams of its file now plays the left one on both sides";

/// NTMapp: tells the user what `report` says of the document `path`: each note in the Events panel, and a
/// message that they are there. Only the command's answer had them, which the menus do not show.
pub(crate) fn tell(s: &mut Session, path: &str, report: &filmcraft_interchange::Report) {
    let notes = report_json(report);
    let file = std::path::Path::new(path).file_name().map_or_else(|| path.into(), |n| n.to_string_lossy());
    match notes.as_slice() {
        [] => {}
        [note] => s.toast(format!("{file}: {note}")),
        _ => {
            for note in &notes {
                s.log.push(crate::panels::Level::Info, "app", format!("{file}: {note}"));
            }
            s.toast(format!("{file}: {} notes on what is not the same in this file; read them in Window > Events", notes.len()));
        }
    }
}

fn is_file_media(item: &filmcraft_project::ProjectItem) -> bool {
    matches!(&item.kind, ItemKind::Media(m) if matches!(m.media, MediaRef::File { .. }))
}

/// Write a file that belongs to a document (embedded audio, captions) without replacing an occupied
/// path; return the path used. A numbered name changes only the file name: the folder keeps its
/// separators as written (`/` or `\`).
fn write_new_beside(s: &Session, path: &str, wav: &[u8]) -> Result<String> {
    let (folder, name) = path.split_at(path.rfind(['/', '\\']).map_or(0, |i| i + 1));
    if matches!(name, "" | "." | "..") {
        return Err(EngineError::Other(format!("{path}: missing file name")));
    }
    let (stem, extension) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for number in 1..=1_000 {
        let candidate = if number == 1 { path.to_owned() } else { format!("{folder}{stem} ({number}){extension}") };
        match s.services.write_file_new(&candidate, wav) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(EngineError::Other(format!("{candidate}: {e}"))),
        }
    }
    Err(EngineError::Other(format!("{path}: no unused file name after 1000 attempts")))
}

/// NTMapp: a document that has been read ([`read`]) and is not in a project yet.
pub(crate) struct Document {
    path: String,
    format: Format,
    name: String,
    fragment: filmcraft_interchange::Imported,
    report: filmcraft_interchange::Report,
}

/// NTMapp: the rate most of the footage has that an EDL names, of the files that are there.
fn footage_rate(s: &Session, path: &str, project: &filmcraft_project::Project) -> Option<FrameRate> {
    // enough to know it by: a list can name hundreds of files on a network share
    const FILES: usize = 8;
    let named = project.items.values().filter_map(|i| match &i.as_media()?.media {
        MediaRef::File { path } => Some(path),
        MediaRef::Generator(_) => None,
    });
    let files = named.filter_map(|media| crate::doc_path::resolve(media, Some(std::path::Path::new(path))).ok());
    let mut rates: Vec<(FrameRate, usize)> = Vec::new();
    for source in files.filter_map(|file| s.media.open_file(&file, &*s.services).ok()).take(FILES) {
        let Some(rate) = source.info().video.as_ref().map(|v| v.frame_rate).filter(|r| FrameRate::COMMON.contains(r)) else { continue };
        match rates.iter_mut().find(|(known, _)| *known == rate) {
            Some((_, files)) => *files += 1,
            None => rates.push((rate, 1)),
        }
    }
    let most = rates.iter().map(|(_, files)| *files).max()?;
    rates.iter().find(|(_, files)| *files == most).map(|(rate, _)| *rate)
}

/// NTMapp: the first half of [`import`]: read the document, and write the sound an AAF or OMF embeds
/// next to it. The project is not touched, so Open Project can do this before it replaces one.
/// `fps` is the rate of an EDL, for a list that does not say it.
pub(crate) fn read(s: &Session, path: &str, bytes: &[u8], format: Format, fps: Option<FrameRate>) -> Result<Document> {
    let p = std::path::Path::new(path);
    // A relative document is taken from the working directory, as `doc_path::resolve` takes it.
    // Its media paths then come out absolute, and following them as paths stored in the document
    // doesn't join its folder a second time (#4001).
    let document = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut opts = ImportOptions {
        base_dir: document.parent().map(|d| d.to_string_lossy().to_string()),
        name: p.file_stem().map(|n| n.to_string_lossy().to_string()),
        edl_frame_rate: fps,
        edl_sequence_rate: s.active_sequence().map(|seq| seq.settings.frame_rate),
        ..Default::default()
    };
    let (mut fragment, report) = match format {
        // AAF / OMF may embed audio: write it next to the document (the media items point there)
        Format::Aaf | Format::Omf => {
            let r = if format == Format::Aaf { filmcraft_interchange::aaf::import(bytes, &opts) } else { filmcraft_interchange::omf::import(bytes, &opts) };
            let (mut fragment, extracted, report) = r.map_err(|e| EngineError::Other(format!("{path}: {e}")))?;
            crate::doc_path::absolutize(&mut fragment.project, Some(path), crate::doc_path::FindMedia::of(s));
            for m in extracted {
                let media = fragment
                    .project
                    .item_mut(m.item)
                    .and_then(|item| item.as_media_mut())
                    .ok_or_else(|| EngineError::Other(format!("{}: embedded audio has no media item", m.path)))?;
                let written_path = write_new_beside(s, &m.path, &m.wav)?;
                if written_path != m.path {
                    media.media = MediaRef::File { path: written_path };
                }
            }
            (fragment, report)
        }
        // NTMapp: with the effects of the clips, which the shared reader leaves to us
        Format::Prproj => {
            let failed = |e: filmcraft_interchange::Error| EngineError::Other(format!("{path}: {e}"));
            let (mut fragment, clips, mut report) = filmcraft_interchange::import_premiere(bytes, &opts).map_err(failed)?;
            crate::prproj_effects::carry(&filmcraft_interchange::premiere_xml_of(bytes).map_err(failed)?, &clips, &mut fragment.project, &mut report);
            (fragment, report)
        }
        _ => {
            let read = |opts: &ImportOptions| filmcraft_interchange::import_with(bytes, format, opts).map_err(|e| EngineError::Other(format!("{path}: {e}")));
            let first = read(&opts)?;
            // A list that does not say its rate is read again at that of its footage.
            opts.edl_media_rate = if format == Format::Edl && fps.is_none() && filmcraft_interchange::edl::rate_is_unknown(bytes) {
                footage_rate(s, path, &first.0.project)
            } else {
                None
            };
            if opts.edl_media_rate.is_some() { read(&opts)? } else { first }
        }
    };
    for item in fragment.project.items.values() {
        if let ItemKind::Sequence(sequence) = &item.kind {
            sequence.settings.validate().map_err(|e| EngineError::Other(format!("{path}: invalid imported sequence settings: {e}")))?;
        }
    }
    crate::doc_path::absolutize(&mut fragment.project, Some(path), crate::doc_path::FindMedia::of(s));
    let name = opts.name.unwrap_or_else(|| format.name().to_string());
    Ok(Document { path: path.to_string(), format, name, fragment, report })
}

/// Import a document: merge its bins, media and sequences into the project and link each media file
/// that exists on disk, as one undo step. Returns the new sequences. The document's items go
/// into `bin` (the Project panel's current bin, as for media files); the root when it is `None`
/// or no longer exists.
pub fn import(s: &mut Session, path: &str, bytes: &[u8], format: Format, bin: Option<BinId>, fps: Option<FrameRate>) -> Result<Value> {
    let document = read(s, path, bytes, format, fps)?;
    place(s, document, bin)
}

/// NTMapp: the second half of [`import`].
pub(crate) fn place(s: &mut Session, document: Document, bin: Option<BinId>) -> Result<Value> {
    let Document { path, format, name, fragment, mut report } = document;
    let path = path.as_str();
    let before: std::collections::HashSet<ItemId> = s.project.items.keys().copied().collect();
    let (media, services) = (s.media.clone(), s.services.clone());
    // The media is linked inside the edit, not in one of its own per file: undo takes the whole
    // import back in one step, and a document with many files leaves the user's history alone.
    let (seqs, linked, mut offline, parted) = s.edit(&format!("Import {name}"), |proj, _| {
        let seqs = filmcraft_interchange::merge_into(proj, fragment, bin);
        let new_media: Vec<(ItemId, String)> = proj
            .items
            .values()
            .filter(|i| !before.contains(&i.id))
            .filter_map(|i| match &i.kind {
                ItemKind::Media(m) => match &m.media {
                    MediaRef::File { path } => Some((i.id, path.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        // The document's media paths are opened as stored paths of the document.
        media.add_stored_paths(new_media.iter().map(|(_, p)| p.clone()), Some(path));
        let mut linked = BTreeMap::new();
        let mut offline = Vec::new();
        let mut parted = 0;
        // Link media: probe each new file-backed item that exists, through the host's reader as a
        // direct import does (only the container index is read now, not the whole file: #461).
        for (id, mpath) in new_media {
            let file = match media.follow(&mpath) {
                Ok(file) => file,
                Err(why) => {
                    log::warn!("{mpath} is not opened: {why}");
                    offline.push(mpath);
                    continue;
                }
            };
            // Only a file that won't open is offline: one whose identity is still loading (the
            // browser) is linked all the same, its identity unknown until the file is next read.
            let Ok((src, record)) = media.open_file_recorded(&file, &*services, crate::media_pool::Identify::IfReadable) else {
                offline.push(mpath);
                continue;
            };
            let info = src.info().clone();
            let rebase = (format == Format::Edl).then_some(info.start_timecode).flatten();
            let rate = info.video.as_ref().map(|v| v.frame_rate);
            if let Some(m) = proj.item_mut(id).and_then(|i| i.as_media_mut()) {
                m.info = info;
                m.offline = false;
                m.identity = record.identity;
                m.last_read = Some(record);
            }
            if let (Some(tc), Some(rate)) = (rebase, rate) {
                filmcraft_interchange::rebase_source_timecode(proj, id, tc, rate);
            }
            // NTMapp: the XML counts the channels through all sound streams of a file
            if format == Format::Fcp7Xml {
                parted += filmcraft_interchange::place_channels(proj, id, |seq| !before.contains(&seq));
            }
            linked.insert(id, (mpath, src));
        }
        // A document that sets only some Motion parameters leaves the others at their "auto"
        // (NaN) defaults. Resolve them as placing a clip does, for every format. The picture size
        // of a media file that wasn't linked is only what the document says (an EDL says nothing:
        // the importer assumes the sequence size), so its clips' anchors stay "auto" until it is.
        proj.resolve_placed_auto_points(|seq| !before.contains(&seq), |source| !is_file_media(source) || linked.contains_key(&source.id));
        Ok((seqs, linked, offline, parted))
    })?;
    report.push_n(filmcraft_interchange::Level::Warning, PARTED, parted);
    s.note_reads(&linked.keys().copied().collect::<Vec<_>>());
    let mut linked_count = 0;
    for (id, (mpath, src)) in linked {
        s.media.insert_file(id, &mpath, src);
        // A file whose picture FilmCraft can't show stays linked, so its sound plays, but its clips
        // show the slate: it is reported with the files that do.
        match s.media.offline_status(id) {
            Some(why) => {
                log::warn!("{mpath} shows no picture: {}", why.error);
                offline.push(mpath);
            }
            None => linked_count += 1,
        }
    }
    if let Some(&first) = seqs.first() {
        s.state.active_sequence = Some(first);
        if !s.state.open_sequences.contains(&first) {
            s.state.open_sequences.push(first);
        }
    }
    tell(s, path, &report);
    Ok(json!({
        "format": format.name(),
        "sequences": seqs.iter().map(|i| i.0).collect::<Vec<_>>(),
        "linkedMedia": linked_count,
        "offlineMedia": offline,
        "report": report_json(&report),
    }))
}

/// `file.exportInterchange {format: "edl"|"xml"|"fcpxml"|"otio"|"aaf"|"omf" = "xml", path, sequence?}`
pub fn export(s: &mut Session, p: &Value) -> Result<Value> {
    export_as(s, p, false)
}

/// NTMapp: `file.exportPremiere {path, sequence?}`: the FCP7 XML of [`export`], with each stereo
/// clip as the pair of linked clip items Premiere Pro reads both channels from, and the sequence's
/// captions beside it ([`write_captions`]).
pub fn export_premiere(s: &mut Session, p: &Value) -> Result<Value> {
    let mut q = p.clone();
    q["format"] = json!("xml");
    export_as(s, &q, true)
}

fn export_as(s: &mut Session, p: &Value, premiere: bool) -> Result<Value> {
    // FCP7 XML only when no format is asked for: a format we don't know is an error, not XML.
    // The names are the documented ones (each format's extension, in either case) and nothing
    // else, so the error can list exactly what is accepted.
    let format = match p.get("format") {
        None | Some(Value::Null) => Format::Fcp7Xml,
        Some(v) => v.as_str().and_then(|name| Format::ALL.into_iter().find(|f| f.extension().eq_ignore_ascii_case(name))).ok_or_else(|| {
            let names: Vec<&str> = Format::ALL.iter().map(|f| f.extension()).collect();
            crate::commands::bad("file.exportInterchange", format!("unknown format {v}: use one of {}", names.join(", ")))
        })?,
    };
    let path = p.get("path").and_then(Value::as_str).ok_or_else(|| EngineError::Other("need `path`".into()))?.to_string();
    let seq = p.get("sequence").and_then(Value::as_u64).map(ItemId).or(s.state.active_sequence).ok_or(EngineError::NoSequence)?;
    let opts = ExportOptions {
        relative_to: std::path::Path::new(&path).parent().map(|d| d.to_string_lossy().to_string()),
        name: s.project.item(seq).map(|i| i.name.clone()),
        ..Default::default()
    };
    // Other apps open the paths the document writes: resolved files, not stored paths.
    let resolved = crate::doc_path::resolved_project(&s.project, |p| s.media.follow(p));
    // NTMapp: the document for Premiere Pro has its own writer
    let written = if premiere {
        filmcraft_interchange::premiere_xml::export(&resolved, seq, &opts)
    } else {
        filmcraft_interchange::export(&resolved, seq, format, &opts)
    };
    let (bytes, mut report) = written.map_err(|e| EngineError::Other(e.to_string()))?;
    s.services.write_file(&path, &bytes).map_err(|e| EngineError::Other(e.to_string()))?;
    let captions = if premiere { write_captions(s, seq, &path, &mut report) } else { Vec::new() };
    tell(s, &path, &report);
    let mut out = json!({"path": path, "bytes": bytes.len(), "report": report_json(&report)});
    if !captions.is_empty() {
        out["captions"] = json!(captions);
    }
    Ok(out)
}

/// NTMapp: the caption tracks of an exported sequence as SRT files beside its XML, which has no
/// place for them: `cut.srt` for `cut.xml`, and `cut - <track>.srt` when there are several. A file
/// that is there already stays, unless it is the same. Returns the files.
fn write_captions(s: &Session, seq: ItemId, xml: &str, report: &mut filmcraft_interchange::Report) -> Vec<String> {
    let tracks: Vec<_> = s.project.sequence(seq).map(|q| q.caption_tracks.iter().filter(|t| !t.captions.is_empty()).collect()).unwrap_or_default();
    let stem = xml.strip_suffix(".xml").unwrap_or(xml);
    let mut files = Vec::new();
    for track in &tracks {
        let document = filmcraft_captions::document_from_track(track, Tick::ZERO);
        let bytes = filmcraft_captions::write(&document, filmcraft_captions::Format::Srt, filmcraft_captions::write_options(true, None));
        // a track's name may hold what a file name cannot
        let name: String = track.name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
        let path = if tracks.len() == 1 { format!("{stem}.srt") } else { format!("{stem} - {}.srt", name.trim()) };
        let same = s.services.read_file(&path).is_ok_and(|there| there == bytes);
        match if same { Ok(path) } else { write_new_beside(s, &path, &bytes) } {
            Ok(path) => {
                report.info(format!("the captions of {} are in {path}: import it in Premiere Pro too", track.name));
                files.push(path);
            }
            Err(e) => report.warn(format!("the captions of {} could not be written beside the XML: {e}", track.name)),
        }
    }
    files
}

#[cfg(test)]
mod embedded_audio_tests {
    use std::collections::HashMap;
    use std::io;
    use std::sync::{Arc, Mutex};

    use crate::{Services, Session};

    use super::write_new_beside;

    #[derive(Default)]
    struct VirtualFiles(Mutex<HashMap<String, Vec<u8>>>);

    impl Services for VirtualFiles {
        fn read_file(&self, path: &str) -> io::Result<Vec<u8>> {
            self.0.lock().unwrap().get(path).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
        }

        fn write_file(&self, path: &str, data: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().insert(path.to_owned(), data.to_vec());
            Ok(())
        }

        fn write_file_new(&self, path: &str, data: &[u8]) -> io::Result<()> {
            let mut files = self.0.lock().unwrap();
            if files.contains_key(path) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            files.insert(path.to_owned(), data.to_vec());
            Ok(())
        }
    }

    #[test]
    fn virtual_extraction_keeps_existing_media() {
        let files = Arc::new(VirtualFiles::default());
        files.0.lock().unwrap().insert("/files/cut Audio.wav".into(), b"first".to_vec());
        files.0.lock().unwrap().insert("/files/cut Audio (2).wav".into(), b"second".to_vec());
        let session = Session::new(files.clone());
        let path = write_new_beside(&session, "/files/cut Audio.wav", b"new audio").unwrap();
        assert_eq!(path, "/files/cut Audio (3).wav");
        let stored = files.0.lock().unwrap();
        assert_eq!(stored["/files/cut Audio.wav"], b"first");
        assert_eq!(stored["/files/cut Audio (2).wav"], b"second");
        assert_eq!(stored["/files/cut Audio (3).wav"], b"new audio");
    }

    #[test]
    fn numbered_names_keep_the_path_separators() {
        for path in ["C:/files/cut Audio.wav", "C:\\files\\cut Audio.wav"] {
            let files = Arc::new(VirtualFiles::default());
            files.0.lock().unwrap().insert(path.into(), b"first".to_vec());
            let session = Session::new(files.clone());
            let numbered = write_new_beside(&session, path, b"new audio").unwrap();
            assert_eq!(numbered, path.replace("cut Audio.wav", "cut Audio (2).wav"));
            assert_eq!(files.0.lock().unwrap()[path], b"first");
        }
    }
}
