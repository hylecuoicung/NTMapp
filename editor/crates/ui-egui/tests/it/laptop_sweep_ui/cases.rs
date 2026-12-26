//! The dialogs, prompts and popovers of the app: for each the project it needs, the way that opens it, and how to find it.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use egui_kittest::HarnessBuilder;
use filmcraft_engine::project::{ItemId, ItemKind, Label, MediaIdentity, MediaRef, TrackItem};
use filmcraft_engine::{Job, JobKind, Session};
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::ai_connect::{self, AiApp};
use filmcraft_ui_egui::dock::PanelKind;
use filmcraft_ui_egui::state::MonitorChoice;
use serde_json::{Value, json};

use super::look::{Look, Scope, roll_to};
use super::{Laptop, ROOMY, Size};
use crate::support::{Drive, builder, demo_session};

/// What the key of a button ends in that leaves a dialog unanswered, and of its default button; the first one a dialog
/// has counts. The updater's dialogs, About and the recovery offer have no keys and go by their buttons' names.
const WAY_OUT: [&str; 5] = ["cancel", "close", "dismiss", "keepWorking", "cancelEdit"];
const WAY_OUT_NAMES: [&str; 5] = ["Cancel", "Close", "Not Now", "Later", "OK"];
const DEFAULT: [&str; 9] = ["ok", "apply", "create", "export", "go", "link", "save", "dontSave", "keepWorking"];
const DEFAULT_NAMES: [&str; 4] = ["Recover", "Update and Restart", "Download", "OK"];
/// The keys, or the names without a key, of the buttons beside a default way out that Enter leaves alone: they do something
/// else than answer the dialog, or something that takes a click.
const TOOLS: [&str; 6] = ["palette.add", "systemInfo.copy", "jobDialog.quit", "aiConnect.replace", "workspaces.edit.delete", "Check Again"];

/// What opens a dialog.
#[derive(Clone, Copy)]
enum Open {
    /// A menu command.
    Menu(&'static str),
    /// A menu command with parameters.
    With(&'static str, fn(&mut Laptop) -> Value),
    /// A click, or what the app does by itself.
    By(fn(&mut Laptop)),
}

/// A dialog, prompt or popover of the sweep.
#[derive(Clone, Copy)]
pub struct Case {
    /// Its name in a list of faults and of its picture.
    pub name: &'static str,
    /// Its automation key, or the name it is announced by; empty for the one on top.
    mark: &'static str,
    open: Open,
    session: fn(&Path) -> Session,
    /// Makes its command available; before every opening.
    ready: fn(&mut Laptop),
    /// It needs the panels of a workspace in the window: a click on one opens it.
    panels: bool,
    /// It opens with a click on something a small window has no room for: the window gets small once it is open.
    roomy: bool,
    /// Frames as far apart as a display's, for a double-click.
    slow: bool,
    /// Its controls work at once, as those of a panel do: Escape only closes it.
    pub live: bool,
    /// What the key of its default button ends in, when that is none of [`DEFAULT`].
    yes: Option<&'static str>,
    /// The control that shows once all of it is there, in one that opens before it knows what to say.
    whole: Option<&'static str>,
    /// Ends what keeps it open once its way out was clicked.
    end: fn(&mut Laptop),
    /// Why Enter is not pressed in it.
    pub no_enter: Option<&'static str>,
    /// Why Escape does not close it.
    pub no_escape: Option<&'static str>,
    /// Why Tab does not go round its controls.
    pub no_tab: Option<&'static str>,
    /// Why Space does not play once it is closed.
    pub no_space: Option<&'static str>,
}

fn case(name: &'static str, mark: &'static str, open: Open) -> Case {
    let panels = matches!(open, Open::By(_));
    Case {
        name,
        mark,
        open,
        session: demo,
        ready: |_| {},
        panels,
        roomy: false,
        slow: false,
        live: false,
        yes: None,
        whole: None,
        end: |_| {},
        no_enter: None,
        no_escape: None,
        no_tab: None,
        no_space: None,
    }
}

fn menu(name: &'static str, mark: &'static str, command: &'static str) -> Case {
    case(name, mark, Open::Menu(command))
}

fn with(name: &'static str, mark: &'static str, command: &'static str, params: fn(&mut Laptop) -> Value) -> Case {
    case(name, mark, Open::With(command, params))
}

fn by(name: &'static str, mark: &'static str, open: fn(&mut Laptop)) -> Case {
    case(name, mark, Open::By(open))
}

impl Case {
    fn on(mut self, session: fn(&Path) -> Session) -> Self {
        self.session = session;
        self
    }

    fn ready(mut self, ready: fn(&mut Laptop)) -> Self {
        self.ready = ready;
        self
    }

    fn panels(mut self, needed: bool) -> Self {
        self.panels = needed;
        self
    }

    fn roomy(mut self) -> Self {
        self.roomy = true;
        self
    }

    fn slow(mut self) -> Self {
        self.slow = true;
        self
    }

    fn live(mut self) -> Self {
        self.live = true;
        self
    }

    fn yes(mut self, part: &'static str) -> Self {
        self.yes = Some(part);
        self
    }

    fn whole(mut self, control: &'static str) -> Self {
        self.whole = Some(control);
        self
    }

    fn end(mut self, end: fn(&mut Laptop)) -> Self {
        self.end = end;
        self
    }

    fn no_enter(mut self, why: &'static str) -> Self {
        self.no_enter = Some(why);
        self
    }

    fn no_escape(mut self, why: &'static str) -> Self {
        self.no_escape = Some(why);
        self
    }

    fn no_tab(mut self, why: &'static str) -> Self {
        self.no_tab = Some(why);
        self
    }

    fn no_space(mut self, why: &'static str) -> Self {
        self.no_space = Some(why);
        self
    }

    /// The menu command that opens it.
    pub fn command(&self) -> Option<&'static str> {
        match self.open {
            Open::Menu(command) | Open::With(command, _) => Some(command),
            Open::By(_) => None,
        }
    }

    /// The app on the project the case needs; `drawn` for one that is to render pictures.
    pub fn launch(&self, size: Size, drawn: bool) -> Laptop {
        if drawn { Laptop::on(self.session, self.builder().wgpu(), size) } else { self.launch_over(PanelKind::Info, size) }
    }

    /// The same with `panel` in the window, or with all of a workspace when the case needs those.
    pub fn launch_over(&self, panel: PanelKind, size: Size) -> Laptop {
        Laptop::showing((!self.panels).then_some(panel), self.session, self.builder(), size)
    }

    /// The same with a whole workspace, as a user has it.
    pub fn launch_in_a_workspace(&self, size: Size) -> Laptop {
        Laptop::showing(None, self.session, self.builder(), size)
    }

    fn builder(&self) -> HarnessBuilder<FilmcraftApp> {
        if self.slow { builder().with_step_dt(1.0 / 60.0) } else { builder() }
    }

    /// Opens it in a window of `size`; the reason when it does not open.
    pub fn open(&self, d: &mut Laptop, size: Size) -> Result<(), String> {
        d.resize(if self.roomy { ROOMY } else { size });
        if self.find(&d.look()).is_none() {
            (self.ready)(d);
            match self.open {
                Open::Menu(command) => invoke(d, command, json!({}))?,
                Open::With(command, params) => {
                    let params = params(d);
                    invoke(d, command, params)?;
                }
                Open::By(open) => open(d),
            }
        }
        // some are made by a thread
        for _ in 0..200 {
            if self.find(&d.look()).is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            d.frames(1);
        }
        if let Some(control) = self.whole
            && self.find(&d.look()).is_some()
        {
            d.wait_for(control);
        }
        if self.roomy {
            d.resize(size);
        }
        d.rest_pointer();
        d.frames(2);
        if self.find(&d.look()).is_some() {
            return Ok(());
        }
        let look = d.look();
        let others: Vec<String> = look.dialogs().into_iter().map(|dialog| look.describe(dialog)).collect();
        Err(format!("it does not open (open: {others:?}; the status line says {:?})", d.app().ui.status))
    }

    /// Its node, while it is open.
    pub fn find(&self, look: &Look) -> Option<NodeKey> {
        let mut dialogs = look.dialogs();
        if self.mark.is_empty() {
            return dialogs.pop();
        }
        dialogs.into_iter().rfind(|dialog| look.key(*dialog) == self.mark || look.name(*dialog) == self.mark)
    }

    /// Whether it holds the window until it is answered, as a popover does not.
    pub fn is_modal(&self, look: &Look) -> bool {
        self.find(look).is_some_and(|dialog| look.tree.is_modal(dialog))
    }

    /// Its button that leaves it unanswered: Cancel, or Close in one that only tells something.
    pub fn way_out(&self, look: &Look) -> Option<NodeKey> {
        button(look, self.find(look)?, &WAY_OUT, &WAY_OUT_NAMES)
    }

    /// Its button that Enter runs: its OK, or its Close when it has no other.
    pub fn default_button(&self, look: &Look) -> Option<NodeKey> {
        let parts = self.yes.as_slice();
        button(look, self.find(look)?, if parts.is_empty() { &DEFAULT } else { parts }, &DEFAULT_NAMES).or_else(|| self.way_out(look))
    }

    /// A button beside its way out, in one with no other default button that the sweep knows: it may be that.
    pub fn unknown_button(&self, look: &Look) -> Option<NodeKey> {
        let out = self.way_out(look).filter(|out| self.default_button(look) == Some(*out))?;
        let row = look.full(out).center().y;
        let known = |node: NodeKey| TOOLS.contains(&if look.key(node).is_empty() { look.name(node) } else { look.key(node) });
        let beside = |node: &NodeKey| *node != out && (look.full(*node).center().y - row).abs() < 4.0 && !known(*node);
        buttons(look, self.find(look)?).into_iter().find(beside)
    }

    /// Clicks its way out, or presses Escape in one without; whether it closed.
    pub fn leave(&self, d: &mut Laptop) -> bool {
        let look = d.look();
        if self.find(&look).is_none() {
            return true;
        }
        match self.way_out(&look) {
            Some(button) => d.click_at(look.full(button).center()),
            None => d.press("Escape"),
        }
        self.finish(d);
        self.find(&d.look()).is_none()
    }

    /// Ends what may go on after its way out was clicked.
    pub fn finish(&self, d: &mut Laptop) {
        (self.end)(d);
        d.frames(2);
    }
}

fn invoke(d: &mut Laptop, command: &str, params: Value) -> Result<(), String> {
    let answer = d.call("ui.menu.invoke", json!({"id": command, "params": params}));
    d.frames(3);
    if answer["ok"] == json!(true) { Ok(()) } else { Err(format!("{command} is refused: {}", answer["error"])) }
}

fn buttons(look: &Look, dialog: NodeKey) -> Vec<NodeKey> {
    look.under(dialog).into_iter().filter(|node| matches!(look.kind(*node), Some(Kind::Button | Kind::DefaultButton))).collect()
}

/// The first button of `dialog` whose key ends in one of `parts`, or that has no key and one of `names`.
fn button(look: &Look, dialog: NodeKey, parts: &[&str], names: &[&str]) -> Option<NodeKey> {
    let buttons = buttons(look, dialog);
    let part = |node: NodeKey| look.key(node).strip_prefix(look.key(dialog)).and_then(|rest| rest.strip_prefix('.'));
    let keyed = parts.iter().find_map(|wanted| buttons.iter().copied().find(|node| part(*node) == Some(*wanted)));
    keyed.or_else(|| names.iter().find_map(|name| buttons.iter().copied().rfind(|node| look.key(*node).is_empty() && look.name(*node) == *name)))
}

impl Laptop {
    /// The project item called `name`.
    fn item(&mut self, name: &str) -> u64 {
        self.app().session.project.items.values().find(|item| item.name == name).unwrap_or_else(|| panic!("no item {name}")).id.0
    }

    /// Clip `index` of V1.
    pub fn video(&mut self, index: usize) -> TrackItem {
        self.app().session.active_sequence().unwrap().video_tracks[0].items[index].clone()
    }

    /// Clip `index` of A1.
    pub fn audio(&mut self, index: usize) -> TrackItem {
        self.app().session.active_sequence().unwrap().audio_tracks[0].items[index].clone()
    }

    /// Selects `clip` alone, with the playhead in its middle.
    pub fn select(&mut self, clip: &TrackItem) {
        self.exec("playhead.set", json!({"time": clip.start.0 + clip.duration.0 / 2}));
        self.exec("timeline.select", json!({"clips": [clip.id.0]}));
    }

    /// Selects the project items called `names`.
    fn pick(&mut self, names: &[&str]) {
        let items: Vec<u64> = names.iter().map(|name| self.item(name)).collect();
        self.exec("project.select", json!({"items": items}));
    }

    pub fn workspace(&mut self, name: &str) {
        self.ok("ui.set", json!({"workspace": name}));
        self.frames(3);
    }

    /// A change that Undo and the question to save know of.
    fn change(&mut self) {
        if !self.app().session.is_dirty() {
            self.exec("sequence.addTracks", json!({}));
        }
    }

    /// A path in the case's own folder.
    fn path(&self, name: &str) -> String {
        self.dir.path().join(name).to_string_lossy().into_owned()
    }

    /// The middle of the element keyed `id`.
    pub fn middle(&mut self, id: &str) -> (f64, f64) {
        let [x, y, width, height] = self.expect_rect(id);
        (x + width / 2.0, y + height / 2.0)
    }
}

/// The demo project, saved in the case's folder.
pub fn demo(dir: &Path) -> Session {
    let mut session = demo_session();
    session.execute("file.saveAs", json!({"path": dir.join("Laptop.fcproj")})).expect("the demo project is saved");
    session
}

/// The demo project with an effect and a changed Rotation on its first clip.
fn with_effects(dir: &Path) -> Session {
    let mut session = demo(dir);
    let clip = session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    session.execute("effects.setParam", json!({"clip": clip, "effect": "motion", "param": "rotation", "value": 45.0})).unwrap();
    session.execute("effects.apply", json!({"clips": [clip], "effect": "gaussian_blur"})).unwrap();
    session
}

/// Shows `panel` as well as the one the window has, for a dialog that opens from it.
fn show_panel(d: &mut Laptop, panel: PanelKind) {
    d.ok("ui.panel.show", json!({"panel": panel.id()}));
    d.frames(3);
}

pub fn select_first_clip(d: &mut Laptop) {
    let clip = d.video(0);
    d.select(&clip);
}

pub fn select_first_sound(d: &mut Laptop) {
    let clip = d.audio(0);
    d.select(&clip);
}

fn pick_footage(d: &mut Laptop) {
    d.pick(&["Ocean_Sunset.mp4"]);
}

fn pick_two(d: &mut Laptop) {
    d.pick(&["Ocean_Sunset.mp4", "Misty_Forest.mp4"]);
}

/// Gives the first sound clip the words `said`, each with the tenths of the clip where it starts and ends: a sequence has
/// the words that its clips play.
fn say(d: &mut Laptop, said: &[(&str, i64, i64)]) {
    let clip = d.audio(0);
    let at = |tenths: i64| clip.source_in.0 + clip.duration.0 / 10 * tenths;
    let words: Vec<Value> = said.iter().map(|(text, from, to)| json!({"text": text, "start": at(*from), "end": at(*to), "speaker": 0})).collect();
    d.exec("transcript.set", json!({"item": clip.item.0, "transcript": {"language": "en", "words": words}}));
}

/// Cuts the director's calls out of a take, as an AI app does it: the command has no window of its own, and marks its cuts.
pub fn trim_takes(d: &mut Laptop) {
    say(d, &[("Action", 1, 2), ("Ocean", 3, 4), ("waves", 5, 6), ("Cut", 8, 9)]);
    d.exec("transcript.trimTakes", json!({"marker": "Check the cut"}));
}

/// The dialogs that change or name clips.
pub fn clips() -> Vec<Case> {
    vec![
        menu("Paste Attributes", "pasteAttributes", "edit.pasteAttributes").on(with_effects).ready(|d| {
            select_first_clip(d);
            d.exec("edit.copy", json!({}));
            let other = d.video(2);
            d.select(&other);
        }),
        menu("Remove Attributes", "removeAttributes", "edit.removeAttributes").on(with_effects).ready(select_first_clip),
        menu("Nested Sequence Name", "nest", "clip.nest").ready(select_first_clip),
        menu("Make Subclip", "makeSubclip", "clip.makeSubclip").ready(|d| {
            let item = d.item("Ocean_Sunset.mp4");
            d.exec("source.open", json!({"item": item}));
        }),
        menu("Edit Subclip", "editSubclip", "clip.editSubclip")
            .on(|dir| {
                let mut session = demo(dir);
                let item = session.project.items.values().find(|item| item.name == "Ocean_Sunset.mp4").unwrap().id.0;
                session.execute("clip.makeSubclip", json!({"item": item, "startFrame": 10, "endFrame": 40, "name": "Waves"})).unwrap();
                session
            })
            .ready(|d| d.pick(&["Waves"])),
        menu("Audio Channels", "audioChannels", "clip.audioChannels").ready(pick_footage),
        menu("Modify Timecode", "timecode", "clip.modifyTimecode").ready(pick_footage),
        menu("Frame Hold Options", "frameHold", "clip.frameHoldOptions").ready(select_first_clip),
        menu("Field Options", "fieldOptions", "clip.fieldOptions").ready(select_first_clip),
        menu("Speed and Duration", "speedDuration", "clip.speedDuration").ready(select_first_clip),
        menu("Rename", "rename", "clip.rename").ready(select_first_clip),
        menu("Audio Gain", "audioGain", "clip.audioGain").ready(select_first_sound),
        menu("Scene Edit Detection", "sceneDetect", "clip.sceneEditDetection").ready(select_first_clip),
        menu("Remix Properties", "remixProperties", "clip.remix.properties")
            .on(|_| crate::remix_ui::session().0)
            .ready(|d| {
                d.call("ui.menu.invoke", json!({"id": "clip.remix.enable"}));
            })
            .no_enter("Enter ends the typing of a duration to compare the cuts it gives, as remix_ui.rs has it"),
        menu("Clip Mismatch Warning", "clipMismatch", "source.overwrite").ready(|d| {
            d.exec("file.newSequence", json!({"name": "Empty", "width": 1280, "height": 720, "fps": 25}));
            let item = d.item("Ocean_Sunset.mp4");
            d.exec("source.open", json!({"item": item}));
        }),
        by("Transition Duration", "transitionDuration", |d| {
            let sequence = d.exec("sequence.inspect", json!({}));
            let transitions = sequence["video"].as_array().unwrap().iter().flat_map(|track| track["transitions"].as_array().unwrap());
            let id = transitions.filter(|x| x["from"].is_u64() && x["to"].is_u64()).map(|x| x["id"].as_u64().unwrap()).next().unwrap();
            let (x, y) = d.middle(&format!("timeline.transition.{id}"));
            d.ok("ui.click", json!({"x": x, "y": y, "count": 2}));
            d.frames(4);
        })
        .roomy()
        .slow(),
    ]
}

/// The dialogs of the project, its files and its panel.
pub fn project() -> Vec<Case> {
    vec![
        menu("New Project", "newProject", "file.newProject"),
        by("Save Before a New Project", "newProject.save", |d| {
            if !d.has("newProject.create") {
                d.menu("file.newProject");
            }
            d.click("newProject.create");
        })
        .panels(false)
        .ready(Laptop::change),
        menu("New Offline File", "offlineFile", "file.newOfflineFile"),
        // with the words the Project panel is searched for: it is refused without any
        menu("New Search Bin", "searchBin", "file.newSearchBin").ready(|d| d.app().ui.project_panel.main.search = "ocean".to_owned()),
        menu("New Color Matte", "colorMatte", "file.newColorMatte"),
        by("Color of a Form", "formColor", |d| {
            if !d.has("colorMatte.color") {
                d.menu("file.newColorMatte");
            }
            d.click("colorMatte.color");
        })
        .panels(false),
        menu("Color Matte", "matteColor", "project.matteColor")
            .on(|dir| {
                let mut session = demo(dir);
                session.execute("file.newColorMatte", json!({"color": "#408080", "name": "Teal"})).unwrap();
                session
            })
            .ready(|d| d.pick(&["Teal"])),
        menu("Project Settings General", "projectSettings", "file.projectSettings.general"),
        menu("Project Settings Scratch Disks", "projectSettings", "file.projectSettings.scratchDisks"),
        menu("Project Settings Ingest", "projectSettings", "project.ingestSettings"),
        menu("Save as Template", "saveTemplate", "file.saveAsTemplate"),
        menu("Find", "find", "edit.find"),
        menu("Properties", "properties", "file.mediaProperties").ready(pick_footage),
        menu("Metadata Display", "projectDialog", "projectPanel.metadataDisplay"),
        menu("Save View Preset", "projectDialog", "projectPanel.saveViewPresetAs"),
        menu("Manage View Presets", "projectDialog", "projectPanel.manageViewPresets")
            .no_enter("Enter is Rename, for the preset chosen in its list; the demo project has none, and Done only closes it"),
        menu("Freeform Options", "projectDialog", "projectPanel.freeformOptions"),
        with("Save Arrangement", "projectDialog", "projectPanel.saveArrangement", |d| json!({"bin": d.app().session.project.root.id.0, "width": 400.0})),
        menu("Media Browser Columns", "mediaBrowser.columns", "mediaBrowser.menu.editColumns"),
        menu("Save Workspace", "workspaces.save", "window.workspace.saveAs"),
        menu("Edit Workspaces", "workspaces.edit", "window.workspace.edit"),
        menu("Delete Redoable Actions", "history.deleteRedoable", "history.deleteRedoable").ready(|d| {
            d.exec("sequence.addTracks", json!({}));
            d.exec("edit.undo", json!({}));
        }),
    ]
}

/// The dialogs about the files behind the clips.
pub fn media() -> Vec<Case> {
    vec![
        // only a file can go offline, and the footage of the demo project is generated
        menu("Make Offline", "makeOffline", "media.makeOffline").on(with_movie).ready(|d| d.pick(&["movie.mov"])),
        menu("Create Proxies", "proxies", "media.createProxies").on(with_movie).ready(|d| d.pick(&["movie.mov"])),
        menu("Link Media", "linkMedia", "media.linkMedia").on(with_missing_media).no_enter(NO_FILE_YET),
        by("Link Media After a Search", "linkMedia", |d| {
            d.ok("ui.menu.invoke", json!({"id": "media.linkMedia"}));
            d.frames(3);
            let dialog = d.ok("ui.inspect", json!({}))["dialogs"][0]["id"].clone();
            let folder = d.dir.path().join(CARDS).to_string_lossy().into_owned();
            d.ok("ui.dialog.set", json!({"dialog": dialog, "field": "folder", "value": folder}));
            d.click("linkMedia.search");
        })
        .on(with_found_media)
        .panels(false)
        .no_enter(NO_FILE_YET),
        by("Review Script Marks", "linkMedia.scriptMarks", |d| {
            if !d.has("linkMedia.cancel") {
                d.menu("media.linkMedia");
            }
            let (item, found) = (d.item(MOVIE), d.path("Other/movie.mov"));
            let ctx = d.harness.ctx.clone();
            let params = json!({"item": item, "force": true, "relinkOthers": false});
            filmcraft_ui_egui::panels::media_dialogs::locate_answered(&ctx, params, found).expect("Link Media is open");
            d.frames(4);
        })
        .on(with_moved_movie)
        .panels(false),
        menu("Project Manager", "pm", "file.projectManager"),
        menu("Interpret Footage", "colorDialog", "clip.interpretFootage").ready(pick_footage),
        menu("Source Settings", "sourceSettings", "clip.sourceSettings").on(with_movie).ready(|d| d.pick(&["movie.mov"])),
        menu("Update Metadata", "updateMetadata", "clip.updateMetadata").on(with_movie).ready(|d| d.pick(&["movie.mov"])),
        menu("Edit Offline", "editOffline", "clip.editOffline")
            .on(|dir| {
                let mut session = demo(dir);
                session.execute("file.newOfflineFile", json!({"fileName": "A001_C003.mov", "tapeName": "A001", "seconds": 4.0, "audio": false})).unwrap();
                session
            })
            .ready(|d| d.pick(&["A001_C003.mov"])),
        menu("Automate to Sequence", "automate", "clip.automateToSequence").ready(|d| {
            d.exec("file.newSequence", json!({"name": "Auto"}));
            // something to play once the dialog is closed
            let item = d.item("Ocean_Sunset.mp4");
            d.exec("timeline.place", json!({"item": item, "time": 0}));
            pick_two(d);
        }),
    ]
}

const MOVIE: &str = "movie.mov";
const NO_FILE_YET: &str = "its Link is off until a file is chosen for the clip";

/// The demo project with a movie file of its own beside the generated footage.
fn with_movie(dir: &Path) -> Session {
    let movie = dir.join(MOVIE);
    crate::media_ui::make_movie(&movie, filmcraft_media::DemoScene::OceanSunset, 160, 90, 12);
    let mut session = demo(dir);
    session.execute("file.import", json!({"paths": [movie]})).expect("the movie is imported");
    session
}

/// The same project once its movie is gone, with a mark of a script on it; another movie of its name lies in a folder `Other`.
fn with_moved_movie(dir: &Path) -> Session {
    let mut session = with_movie(dir);
    let movie = session.project.items.values().find(|item| item.name == MOVIE).unwrap().id.0;
    mark_script(&mut session, movie);
    session.execute("file.save", json!({})).unwrap();
    // the file cannot be moved on Windows while the session reads it
    drop(session);
    std::fs::rename(dir.join(MOVIE), dir.join("moved.mov")).unwrap();
    std::fs::create_dir(dir.join("Other")).unwrap();
    crate::media_ui::make_movie(&dir.join("Other").join(MOVIE), filmcraft_media::DemoScene::Dunes, 160, 90, 12);
    let mut session = Session::default();
    session.execute("file.open", json!({"path": dir.join("Laptop.fcproj")})).expect("the project opens without its movie");
    session
}

/// Imports a script and marks its first line as said at the start of `clip`.
fn mark_script(session: &mut Session, clip: u64) {
    let script = session.execute("script.importText", json!({"name": SCRIPT, "text": VOWS})).unwrap()["item"].clone();
    let line = session.execute("script.inspect", json!({"item": script})).unwrap()["document"]["lines"][0]["id"].clone();
    let take = session.execute("script.addTake", json!({"item": script, "source": clip, "startLine": line, "endLine": line})).unwrap()["take"].clone();
    session.execute("script.addMark", json!({"item": script, "take": take, "line": line, "sourceTime": 0})).unwrap();
}

/// The demo project with twelve clips whose files are gone, deep in folders with long names.
fn with_missing_media(dir: &Path) -> Session {
    let mut session = demo(dir);
    let mut project = (*session.project).clone();
    let template = project.items.values().find_map(|item| item.as_media()).unwrap().clone();
    for n in 1..=12 {
        let mut media = template.clone();
        media.media = MediaRef::File { path: format!("/missing/{}/A{n:03}_C001_1224AB.mov", "Wedding of Linh and Minh, camera A/".repeat(4)) };
        media.offline = true;
        let id = project.add_item(&format!("A{n:03}_C001_1224AB.mov"), Label::Iris, ItemKind::Media(Box::new(media)), None);
        session.offline.missing.push(id);
    }
    session.project = Arc::new(project);
    session
}

/// The folder of the found files, in that of the case.
const CARDS: &str = "Cards";

/// The same project, with files of the first clip's name on eight cards.
fn with_found_media(dir: &Path) -> Session {
    for n in 1..=8 {
        let card = dir.join(CARDS).join(format!("Card {n}, Wedding in the Old Town, Second Camera"));
        std::fs::create_dir_all(&card).unwrap();
        std::fs::write(card.join("A001_C001_1224AB.mov"), "not a movie").unwrap();
    }
    with_missing_media(dir)
}

/// The dialogs of sequences, tracks and several cameras.
pub fn sequences() -> Vec<Case> {
    vec![
        menu("New Sequence", "sequenceSettings", "file.newSequence"),
        menu("Sequence Settings", "sequenceSettings", "sequence.settings"),
        menu("Sequence Color Management", "colorDialog", "sequence.colorSettings"),
        menu("Add Tracks", "addTracks", "sequence.addTracks"),
        menu("Delete Tracks", "deleteTracks", "sequence.deleteTracks"),
        menu("Normalize Mix Track", "normalizeMix", "sequence.normalizeMixTrack"),
        menu("Simplify Sequence", "simplify", "sequence.simplify"),
        menu("Transcribe Sequence", "transcribe", "sequence.transcribe").ready(|d| {
            // a build for tests has no speech recognition of its own
            let transcript = craft_asr::transcribe::Transcript::default();
            d.app().session.transcriber = Some(Arc::new(craft_asr::transcribe::FixedTranscriber { transcript, id: "test".into() }));
        }),
        menu("Create Multi-Camera Sequence", "mcam", "clip.createMulticam").ready(pick_two),
        menu("Synchronize Clips", "sync", "clip.synchronize").ready(|d| {
            let clips = [d.video(0).id.0, d.audio(1).id.0];
            d.exec("timeline.select", json!({"clips": clips}));
        }),
        menu("Merge Clips", "merge", "clip.mergeClips").ready(pick_two),
        menu("Edit Cameras", "editCameras", "multicam.editCamerasDialog").on(|_| crate::multicam_ui::many_angle_session().0),
        menu("Voice-Over Record Settings", "voiceover", "voiceover.settingsDialog"),
    ]
}

/// The dialogs of captions, titles, markers and guides.
pub fn text() -> Vec<Case> {
    vec![
        by("Save Caption Style Preset", "text.captions.style.preset", |d| {
            d.click("text.tab.Captions");
            d.click("text.captions.style.menu");
            d.click("text.captions.style.preset.openSave");
        })
        .ready(|d| {
            d.workspace("Captions and Graphics");
            if d.app().session.active_sequence().unwrap().caption_tracks.is_empty() {
                d.exec("captions.newTrack", json!({"format": "Subtitle"}));
                d.frames(3);
            }
        })
        .roomy(),
        menu("Caption Export", "captionExport", "captions.export").ready(|d| {
            // refused where a caption stands there already
            d.call("engine.execute", json!({"command": "captions.add", "params": {"text": "Ocean at sunset", "seconds": 1.0}}));
        }),
        by("Caption Export Warnings", "captionExport.warnings", |d| {
            let (path, warnings) = (d.path("Laptop.srt"), long_warnings());
            d.app().ui.caption_export_warnings = Some(filmcraft_ui_egui::panels::caption_export::ExportWarnings { path, warnings });
            d.frames(3);
        })
        .panels(false),
        by("Caption Import Warnings", "captionImport.warnings", |d| {
            let (path, warnings) = (d.path("Laptop.srt"), long_warnings());
            d.app().ui.caption_import_warnings = Some(filmcraft_ui_egui::panels::caption_import::ImportWarnings { path, warnings });
            d.frames(3);
        })
        .panels(false),
        menu("Transcript Export", "transcriptExport", "transcript.export").ready(|d| say(d, &[("Ocean", 1, 4), ("waves", 5, 9)])),
        by("Text Properties", "graphics.textProperties", |d| d.click("graphics.textProperties"))
            .ready(|d| {
                d.workspace("Captions and Graphics");
                select_title(d);
                d.frames(4);
            })
            .roomy(),
        // it hangs from its well, and goes when that is out of view: so not in a window that gets small after it is open
        by("Fill Color of a Title", "", |d| click_in(d, PanelKind::EssentialGraphics, "graphics.prop.fill_color"))
            .ready(|d| {
                d.workspace("Captions and Graphics");
                select_title(d);
                d.frames(4);
            })
            .live(),
        menu("Export as Graphics Template", "exportTemplate", "file.exportGraphicsTemplate").ready(select_title),
        menu("Replace Fonts", "replaceFonts", "file.replaceFonts").ready(select_title),
        menu("Add Flash Cue Marker", "flashCue", "markers.addFlashCue"),
        with("Marker Properties", "markerProperties", "markers.properties", |d| {
            let marker = d.exec("markers.add", json!({"frame": 30, "name": "Review"}))["marker"].clone();
            json!({"marker": marker})
        }),
        by("Color of a Marker", "markerColor", |d| {
            if !d.has("markerProperties.addColor") {
                let marker = d.exec("markers.add", json!({"frame": 30, "name": "Review"}))["marker"].clone();
                d.ok("ui.menu.invoke", json!({"id": "markers.properties", "params": {"marker": marker}}));
                d.frames(3);
            }
            d.click("markerProperties.addColor");
        })
        .panels(false)
        .yes("add"),
        menu("Add Guide", "guides.add", "view.addGuide"),
        menu("Save Guides as Template", "guides.save", "view.guideTemplates.save").ready(add_guide),
        menu("Manage Guides", "guides.manage", "view.guideTemplates.manage").ready(|d| {
            add_guide(d);
            d.call("ui.menu.invoke", json!({"id": "view.guideTemplates.save", "params": {"name": "Thirds"}}));
        }),
        menu("Full Screen on Monitor", "monitorFullScreen", "view.monitorFullScreen")
            .ready(|_| {
                let display = |index: usize, name: &str| {
                    let left = 1920 * i32::try_from(index).unwrap();
                    MonitorChoice { index, name: name.to_owned(), width: 1920, height: 1080, x: left, y: 0, primary: index == 0 }
                };
                filmcraft_ui_egui::panels::keyboard::set_displays_for_test(Some(Ok(vec![display(0, "Laptop"), display(1, "Projector")])));
            })
            .no_enter("it opens a window on another display"),
    ]
}

/// More warnings than fit a dialog at once, some of them long.
fn long_warnings() -> Vec<String> {
    let line = |n| format!("Line {n}: the caption “Welcome to the wedding of Linh and Minh” ends after the next one starts and was made shorter");
    (1..=24).map(line).collect()
}

/// Clicks the control `key` of `panel` once the wheel has brought it into view.
fn click_in(d: &mut Laptop, panel: PanelKind, key: &str) {
    let panel = format!("panel.{}", panel.id());
    let control = d.look().keyed(key).unwrap_or_else(|| panic!("no {key} in {panel}"));
    roll_to(d, &Scope { root: &|look| look.keyed(&panel), wanted: &|_, _| true }, control.raw());
    d.click(key);
}

/// Selects a title clip, made on the first call.
pub fn select_title(d: &mut Laptop) {
    let time = d.video(0).start.0;
    let title =
        d.app().session.active_sequence().unwrap().video_tracks.iter().flat_map(|track| &track.items).find(|item| item.name == "Title").map(|item| item.id.0);
    let title = title.unwrap_or_else(|| d.exec("graphics.newText", json!({"text": "Title", "time": time}))["clip"].as_u64().unwrap());
    d.exec("timeline.select", json!({"clips": [title]}));
}

fn add_guide(d: &mut Laptop) {
    d.ok("ui.menu.invoke", json!({"id": "view.addGuide", "params": {"monitor": "program", "orientation": "vertical", "position": 640}}));
    d.frames(2);
}

const EDITOR_ENTER: &str = "an editor that floats beside the clip and follows the selection, with nothing to confirm";
const EDITOR_ESCAPE: &str = "Escape is the app's while the editor floats beside it; its Close button closes it";

/// The demo project with `effect` on the first strip of the mixer.
fn with_insert(dir: &Path, effect: &str) -> Session {
    let mut session = demo(dir);
    session.execute("mixer.addInsert", json!({"strip": "A1", "effect": effect})).unwrap();
    session
}

/// The windows of the effects' own settings: each kind of them, and of the plain list of settings the longest ones.
pub fn editors() -> Vec<Case> {
    let editor = |name, mark, session: fn(&Path) -> Session| {
        let open = |d: &mut Laptop| {
            if !d.has("mixer.A1.fx.0") {
                d.click("mixer.showEffects");
            }
            d.click("mixer.A1.fx.0");
            d.click("mixer.A1.fx.0.edit");
        };
        let ready = |d: &mut Laptop| show_panel(d, PanelKind::AudioTrackMixer);
        by(name, mark, open).on(session).panels(false).ready(ready).roomy().live().no_enter(EDITOR_ENTER).no_escape(EDITOR_ESCAPE)
    };
    vec![
        editor("Graphic Equalizer", "fxEditor.graphic_eq_30", |dir| with_insert(dir, "graphic_eq_30")),
        editor("Dynamics", "fxEditor.dynamics_rack", |dir| with_insert(dir, "dynamics_rack")),
        editor("Multiband Compressor", "fxEditor.multiband_compressor", |dir| with_insert(dir, "multiband_compressor")),
        editor("Multitap Delay", "fxEditor.multitap_delay", |dir| with_insert(dir, "multitap_delay")),
        editor("Notch Filter", "fxEditor.notch", |dir| with_insert(dir, "notch")),
        by("Parametric Equalizer", "fxEditor.parametric_eq", |d| {
            if d.app().session.state.linked_selection {
                d.exec("sequence.linkedSelection", json!({"on": false}));
            }
            select_first_sound(d);
            d.frames(3);
            for effect in ["volume", "channel_volume", "panner"] {
                d.click(&format!("effectControls.effect.{effect}.twirl"));
            }
            d.click("effectControls.effect.parametric_eq.edit");
        })
        .on(|dir| {
            let mut session = demo(dir);
            let clip = session.active_sequence().unwrap().audio_tracks[0].items[0].id.0;
            session.execute("effects.apply", json!({"clips": [clip], "effect": "parametric_eq"})).unwrap();
            session
        })
        .panels(false)
        .ready(|d| show_panel(d, PanelKind::EffectControls))
        .roomy()
        .live()
        .no_enter(EDITOR_ENTER)
        .no_escape(EDITOR_ESCAPE),
    ]
}

/// The other dialogs and popovers of effects, colours, tracks and scripts.
pub fn effects() -> Vec<Case> {
    vec![
        by("Save Effect Preset", "savePreset", |d| {
            for effect in ["motion", "opacity", "time_remap"] {
                if d.has(&format!("effectControls.effect.{effect}.twirl")) {
                    d.click(&format!("effectControls.effect.{effect}.twirl"));
                }
            }
            d.ok("ui.click", json!({"id": "effectControls.effect.gaussian_blur", "button": "right"}));
            d.frames(3);
            d.click("effectControls.effect.gaussian_blur.savePreset");
        })
        .on(with_effects)
        .panels(false)
        .ready(|d| {
            show_panel(d, PanelKind::EffectControls);
            select_first_clip(d);
        })
        .roomy(),
        menu("Add Custom Color", "labelColor", "colors.addCustomColor").ready(select_first_clip),
        menu("Manage Project Colors", "palette", "colors.manageColors").ready(select_first_clip),
        by("New Project Color", "palette", |d| {
            d.menu("colors.manageColors");
            d.click("palette.add");
        })
        .panels(false)
        .ready(select_first_clip)
        // its Cancel goes back to the list of colours
        .end(|d| {
            if d.has("palette.close") {
                d.click("palette.close");
            }
        }),
        by("Show or Hide Tracks", "mixer.showHide", |d| {
            d.menu("mixer.showHideTracks");
        })
        .ready(|d| d.workspace("Audio"))
        .live(),
        by("Quick Export", "quickExport", |d| d.click("header.quickExport")).ready(|d| {
            let path = d.path("quick.mp4");
            d.ok("ui.set", json!({"export": {"quickPath": path}}));
        }),
        by("Timeline Display Settings", "Timeline Display Settings", |d| d.click("timeline.toggle.settings")).live(),
        by("Transition Settings", "timeline.transitionSettings", |d| {
            let id = d.app().session.active_sequence().unwrap().video_tracks[0].transitions[0].id.0;
            let (x, y) = d.middle(&format!("timeline.transition.{id}"));
            d.ok("ui.click", json!({"x": x, "y": y, "button": "right"}));
            d.frames(4);
        })
        .roomy()
        .live(),
        by("Script Settings", "Script settings", |d| d.click("script.settings")).ready(show_script).live(),
        by("Script Help", "Script help", |d| d.click("script.help")).ready(show_script).live(),
        by("Replace a Take", "script.rebind", |d| {
            let script = d.item(SCRIPT);
            let document = d.exec("script.inspect", json!({"item": script}))["document"].clone();
            let (take, line) = (&document["slates"][0]["takes"][0]["id"], &document["lines"][0]["id"]);
            pick_footage(d);
            d.ok("ui.click", json!({"id": format!("script.take.{take}.line.{line}"), "button": "right"}));
            d.frames(3);
            d.click(&format!("script.take.{take}.rebindSelected"));
        })
        .on(with_lost_take)
        .ready(show_script)
        .yes("confirm")
        .roomy(),
    ]
}

const SCRIPT: &str = "Vows";
const VOWS: &str = "INT. HALL - DAY\nThe guests take their seats.\nLINH\nI have been waiting for this day.\nMINH\nSo have I.";

/// A script of a few lines in the Lined Script workspace.
fn show_script(d: &mut Laptop) {
    d.workspace("Lined Script");
    let script = d.app().session.project.items.values().find(|item| item.name == SCRIPT).map(|item| json!(item.id.0));
    let script = script.unwrap_or_else(|| d.exec("script.importText", json!({"name": SCRIPT, "text": VOWS}))["item"].clone());
    d.ok("ui.menu.invoke", json!({"id": "script.openPanel", "params": {"item": script}}));
    d.frames(4);
}

/// The demo project with a script whose take has a mark and has lost its clip, which was deleted from the project.
fn with_lost_take(dir: &Path) -> Session {
    let mut session = demo(dir);
    let mut project = (*session.project).clone();
    let mut media = project.items.values().find_map(|item| item.as_media()).unwrap().clone();
    media.identity = Some(MediaIdentity { size: 42, fingerprint: 10 });
    let clip = project.add_item("A004_C002.mov", Label::Iris, ItemKind::Media(Box::new(media)), None).0;
    session.project = Arc::new(project);
    mark_script(&mut session, clip);
    session.execute("project.delete", json!({"items": [clip]})).unwrap();
    session
}

/// The pages of Settings, then the other windows about the app.
pub fn settings() -> Vec<Case> {
    let page = |name, command| menu(name, "settings", command);
    vec![
        page("Settings General", "app.settings.general"),
        page("Settings Appearance", "app.settings.appearance"),
        page("Settings Audio", "app.settings.audio"),
        page("Settings Audio Hardware", "app.settings.audioHardware"),
        page("Settings Auto Save", "app.settings.autoSave"),
        page("Settings Color", "app.settings.color"),
        page("Settings Graphics", "app.settings.graphics"),
        page("Settings Labels", "app.settings.labels"),
        by("Color of a Label", "settings.color", |d| {
            if !d.has("settings.labels.colors.rose.color") {
                d.menu("app.settings.labels");
            }
            d.click("settings.labels.colors.rose.color");
        })
        .panels(false),
        page("Settings Media", "app.settings.media"),
        page("Settings Media Analysis", "app.settings.mediaAnalysis"),
        page("Settings Media Cache", "app.settings.mediaCache"),
        page("Settings Memory", "app.settings.memory"),
        page("Settings Playback", "app.settings.playback"),
        page("Settings Plug-ins", "app.settings.plugins"),
        page("Settings Timeline", "app.settings.timeline"),
        page("Settings Trim", "app.settings.trim"),
        page("Settings AI Integrations", "app.settings.integrations"),
        menu("Keyboard Shortcuts", "shortcuts", "app.keyboardShortcuts"),
        menu("System Information", "systemInfo", "help.systemInfo").whole("systemInfo.copy"),
        menu("System Compatibility Report", "systemReport", "help.systemCompatibilityReport"),
        menu("About", "", "app.about"),
    ]
}

/// The dialogs that write files, and what an export may have to say.
pub fn exports() -> Vec<Case> {
    vec![
        menu("Export Frame", "exportFrame", "file.exportFrame").ready(|d| {
            let clip = d.video(0);
            d.select(&clip);
        }),
        by("Replace a Frame's File", "exportFrame.replace", |d| {
            if !d.has("exportFrame.export") {
                d.menu("file.exportFrame");
            }
            std::fs::write(d.path("Frame.png"), b"earlier").unwrap();
            let folder = d.dir.path().to_string_lossy().into_owned();
            d.ok("ui.dialog.set", json!({"dialog": "top", "fields": [{"field": "path", "value": folder}, {"field": "name", "value": "Frame"}]}));
            d.frames(2);
            d.click("exportFrame.export");
        })
        .panels(false),
        menu("Export AAF", "aafExport", "file.exportAaf"),
        menu("Export OMF", "omfExport", "file.exportOmf"),
        by("Export Preset Manager", "presetManager", |d| d.click("export.preset.more")).ready(|d| {
            d.ok("ui.set", json!({"mode": "export"}));
            d.frames(3);
        }),
        by("Replace the Exported File", "export.replace", |d| d.click("export.button")).ready(|d| {
            std::fs::write(d.dir.path().join("cut.wav"), b"earlier").unwrap();
            let folder = d.dir.path().to_string_lossy().into_owned();
            ready_to_export(d, &folder);
        }),
        by("Export Failed", "export.failed", |d| d.click("export.button")).ready(|d| {
            // the folder cannot be made: a file has its name
            std::fs::write(d.dir.path().join("blocker"), b"x").unwrap();
            let folder = d.path("blocker");
            ready_to_export(d, &folder);
        }),
        by("Export With Offline Media", "export.offline", |d| d.click("export.button")).ready(lost_sounds),
        by("Exported With Offline Media", "export.notes", |d| {
            d.click("export.button");
            d.press("Enter");
        })
        .ready(|d| {
            lost_sounds(d);
            // written by the case before: it would ask about that first
            let _ = std::fs::remove_file(d.path("cut.wav"));
        }),
        by("Export in Progress", "Exporting", start_export)
            .end(end_exports)
            .no_enter("its one button stops the export, which takes a click (job_dialog_ui.rs)")
            .no_escape("Escape does not stop an export (job_dialog_ui.rs)")
            .no_tab("the keys are held back while a file is written (job_dialog_ui.rs)"),
        by("Quit While Exporting", "Quit while exporting?", |d| {
            start_export(d);
            close_window(d);
        })
        .end(end_exports),
    ]
}

/// An export that is half done and gets no further.
fn start_export(d: &mut Laptop) {
    let job = Job::new(77, "Exporting Wedding of Linh and Minh.mp4".into(), JobKind::Export);
    job.progress.total.store(200, Ordering::Relaxed);
    job.progress.done.store(90, Ordering::Relaxed);
    let session = &mut d.app().session;
    session.jobs.retain(|job| job.id != 77);
    session.jobs.push(job);
    session.export_offline.insert(77, Default::default());
    d.frames(3);
}

fn end_exports(d: &mut Laptop) {
    for job in &d.app().session.jobs {
        job.progress.finished.store(true, Ordering::Relaxed);
    }
}

/// Asks the window to close, as its close button does.
fn close_window(d: &mut Laptop) {
    d.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    d.frames(4);
}

/// The Export page set to the start of the sequence, where twelve sounds have lost their files.
fn lost_sounds(d: &mut Laptop) {
    const SOUNDS: usize = 12;
    if !d.app().session.project.items.values().any(|item| item.name.starts_with("Speech")) {
        let folder = d.dir.path().join("Wedding of Linh and Minh, second recorder");
        std::fs::create_dir_all(&folder).unwrap();
        let files: Vec<_> = (1..=SOUNDS).map(|n| folder.join(format!("Speech {n:02}.wav"))).collect();
        d.exec("file.exportMedia", json!({"path": files[0], "format": "wav", "range": "custom", "startSeconds": 0, "endSeconds": 0.4, "wait": true}));
        for file in &files[1..] {
            std::fs::copy(&files[0], file).unwrap();
        }
        let items = d.exec("file.import", json!({"paths": files}))["items"].as_array().unwrap().clone();
        for (at, item) in items.iter().map(|item| item.as_u64().unwrap()).enumerate() {
            d.exec("timeline.place", json!({"item": item, "time": i64::try_from(at).unwrap() * filmcraft_time::TICKS_PER_SECOND / 5}));
            d.app().session.media.remove(ItemId(item));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
    let folder = d.dir.path().to_string_lossy().into_owned();
    ready_to_export(d, &folder);
    d.ok("ui.set", json!({"export": {"customEnd": 0.2 * SOUNDS as f64}}));
    d.frames(3);
}

/// The Export page set to write a short sound file `cut.wav` into `folder`.
fn ready_to_export(d: &mut Laptop, folder: &str) {
    d.ok("ui.set", json!({"mode": "export"}));
    let range = json!({"range": "custom", "customStart": 0.0, "customEnd": 0.25});
    let mut export = json!({"preset": "Waveform Audio 48 kHz 16-bit", "location": folder, "fileName": "cut"});
    export.as_object_mut().unwrap().extend(range.as_object().unwrap().clone());
    d.ok("ui.set", json!({"export": export}));
    d.frames(3);
}

/// The questions about an unsaved project, and what the app tells by itself.
pub fn prompts() -> Vec<Case> {
    let told = |name, mark, open| by(name, mark, open).panels(false);
    vec![
        menu("Close Project", "closeProject", "file.closeProject").ready(Laptop::change),
        menu("Close All Projects", "closeProject", "file.closeAllProjects").ready(Laptop::change),
        menu("Revert", "revert", "file.revert")
            .ready(Laptop::change)
            .no_enter("what it throws away cannot be had back, so only a click, Space or its letter on Revert does it (craft-ui's rule)"),
        menu("Open Demo Project", "openDemoProject", "file.openDemoProject").ready(Laptop::change),
        with("Open Another Project", "openProject", "file.open", |d| json!({"path": d.path("Laptop.fcproj")})).ready(Laptop::change),
        told("Quit", "quit", close_window).ready(Laptop::change),
        menu("Crash Recovery", "", "file.recover")
            .on(|dir| {
                crate::dialog_buttons_ui::crash_in(dir);
                crate::dialog_buttons_ui::crash_in(dir);
                crate::dialog_buttons_ui::launch_in(dir)
            })
            .no_space("no project is open yet, so there is nothing to play"),
        told("Error Message", "error", |d| {
            d.app().ui_error = Some("The media cache folder on drive E: cannot be written: there is not enough space on the disk.".into());
            d.frames(3);
        })
        .ready(Laptop::change),
        told("Link Could Not Open", "failedLink", |d| {
            let url = "https://example.com/help/the-page-of-the-feature-somebody-asked-about?from=the-help-menu".into();
            d.app().ui.failed_link = Some(filmcraft_ui_egui::links::FailedLink { url, error: "no program is set to open web pages".into() });
            d.frames(3);
        }),
        // all that it may have to say: one app is connected, the settings of the next are damaged, those of the last are held
        told("AI Apps Connected", "aiConnect", |d| {
            let home = "C:\\Users\\Linh\\AppData\\Roaming";
            let report = ai_connect::Report {
                server: "pixel-digital-editor".into(),
                cli: "C:\\Program Files\\Pixel Digital Editor\\pixeldigital-editor-cli.exe".into(),
                connected: vec![ai_connect::Connected { app: AiApp::Claude, path: format!("{home}\\Claude\\claude_desktop_config.json") }],
                removed: vec!["pixel-digital-editor-2".into()],
                broken: vec![(format!("{home}\\Codex\\config.toml"), "line 4 is not valid TOML".into())],
                failed: vec![ai_connect::Failed { app: AiApp::Cursor, path: format!("{home}\\Cursor\\mcp.json"), why: "it is open in another program".into() }],
                ..Default::default()
            };
            d.app().ui.ai_connect = Some(report);
            d.frames(3);
        }),
        told("Checking for Updates", "", |d| update(d, &json!({"status": "checking"}))),
        told("Up to Date", "", |d| update(d, &json!({"status": "upToDate"}))),
        told("Update Check Failed", "", |d| update(d, &json!({"status": "failed", "detail": "the server did not answer within 30 seconds"}))),
        told("Update Installed", "", |d| update(d, &json!({"status": "updated", "detail": "99.0.0"}))),
        told("Update Not Installed", "updateInstall", |d| {
            let why =
                "The installer finished, but this copy is still 0.21.10, not 99.0.0. The log is at C:\\Users\\Linh\\AppData\\Local\\Temp\\update\\log.txt";
            update(d, &json!({"status": "installFailed", "detail": why}));
        }),
        told("Update Waits for a Save", "updateInstall", |d| update(d, &json!({"status": "saveFirst"}))),
        told("Update Installs After the Exit", "updateInstall", |d| update(d, &json!({"status": "closing"}))),
        told("Update Offered", "", |d| update(d, &json!({"available": {"version": "99.0.0"}}))).no_enter("its default downloads and installs"),
    ]
}

/// Sets what the updater found, as `ui.set` offers it to try the dialogs.
fn update(d: &mut Laptop, updater: &Value) {
    d.ok("ui.set", json!({"updater": updater}));
    d.frames(3);
}

/// Menu commands with a `…` that open one of the system's own file windows; [`super::names`] reads what is written there.
pub const FILE_WINDOWS: [&str; 18] = [
    "file.open",
    "file.saveAs",
    "file.saveCopy",
    "file.import",
    "file.importImageSequence",
    "file.mediaPropertiesFile",
    "file.exportAle",
    "file.exportEdl",
    "file.exportFcp7Xml",
    "file.exportFcpxml",
    "file.exportOtio",
    "file.exportPremiere",
    "file.exportSelectionProject",
    "markers.exportCsv",
    "graphics.newFromFile",
    "graphics.template.install",
    "media.attachProxies",
    "media.reconnectFullRes",
];

/// Menu commands that have a `…` and no dialog of the app's own to check.
const ELSEWHERE: [&str; 6] = [
    // the Export page, which `workspaces::pages` looks at
    "file.exportMedia",
    // the same dialog as `file.exportGraphicsTemplate`
    "graphics.template.export",
    // asks the server; what it answers are the cases from "Checking for Updates" on
    "app.checkForUpdates",
    // a web page
    "help.filmcraftHelp",
    // writes the settings of other programs; what it tells is the case "AI Apps Connected"
    "help.connectAiApps",
    "help.revealLogFiles",
];

/// Menu commands that have a `…` and ask nothing: they are done at once with the settings of the sequence. The last one is
/// refused in a build for tests, which has no speech recognition in it; what it may ask is in [`super::notices`].
const AT_ONCE: [&str; 9] = [
    "file.newAdjustmentLayer",
    "file.newBarsAndTone",
    "file.newBlackVideo",
    "file.newCountingLeader",
    "file.newTransparentVideo",
    "captions.newTrack",
    "markers.addChapter",
    "transcript.createCaptions",
    "transcript.generate",
];

/// The dialogs whose cases go by another mark than their key, and the one that only the app in a browser has.
const OTHER_KEYS: [&str; 2] = ["jobDialog", "updates.unsupported"];

/// The dialogs that the app's sources open under a key of their own, with the file each is in.
fn dialogs_in_sources(folder: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
        if entry.is_dir() {
            dialogs_in_sources(&entry, found);
        } else if entry.extension().is_some_and(|kind| kind == "rs") {
            // git may write the ends of the lines as Windows has them
            let text = std::fs::read_to_string(&entry).unwrap().replace('\r', "");
            let text = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
            for (at, _) in ["Dialog::new(", "Prompt::new(", "StandardPrompt::"].into_iter().flat_map(|opener| text.match_indices(opener)) {
                let call = text[at..].split(";\n").next().unwrap_or_default();
                let first = ["Dialog::new(ctx, \"", "Dialog::new(\""].into_iter().find_map(|start| call.strip_prefix(start));
                let key = first.or_else(|| Some(call.split_once("automation_key(\"")?.1)).and_then(|rest| rest.split('"').next());
                found.extend(key.map(|key| (key.to_owned(), entry.display().to_string())));
            }
        }
    }
}

/// The menu commands with a `…` that are neither a case nor known to have no dialog, those known so that open one, and the
/// dialogs in the sources that are no case.
pub fn missing() -> Vec<String> {
    let cases = [clips(), project(), media(), sequences(), text(), editors(), effects(), settings(), exports(), prompts()].concat();
    let mut in_sources = Vec::new();
    dialogs_in_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut in_sources);
    let known: Vec<&str> = cases
        .iter()
        .filter_map(Case::command)
        .chain(FILE_WINDOWS)
        .chain(ELSEWHERE)
        .chain(AT_ONCE)
        .chain(filmcraft_ui_egui::links::commands().iter().map(|link| link.id))
        .collect();
    let mut d = Laptop::demo(super::SIZES[0]);
    let menus = d.ok("ui.menu.list", json!({}));
    let texts = |item: &Value| ["id", "label"].map(|key| item[key].as_str().unwrap_or_default().to_owned());
    let asking = menus.as_array().unwrap().iter().map(texts).filter(|[_, label]| label.ends_with('…'));
    let mut faults: Vec<String> =
        asking.filter(|[id, _]| !known.contains(&id.as_str())).map(|[id, label]| format!("{id} “{label}” is not in the sweep")).collect();
    for command in AT_ONCE {
        select_first_clip(&mut d);
        d.call("ui.menu.invoke", json!({"id": command}));
        d.frames(5);
        let look = d.look();
        faults.extend(look.dialogs().first().map(|dialog| format!("{command} opens {}, which is not in the sweep", look.describe(*dialog))));
        d.press("Escape");
    }
    if in_sources.is_empty() {
        faults.push("the sources open no dialog".to_owned());
    }
    let is_case = |key: &str| OTHER_KEYS.contains(&key) || cases.iter().any(|case| case.mark == key);
    faults.extend(in_sources.iter().filter(|(key, _)| !is_case(key)).map(|(key, file)| format!("the dialog {key} of {file} is not in the sweep")));
    faults
}
