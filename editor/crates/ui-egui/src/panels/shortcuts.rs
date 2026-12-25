//! The framework Keyboard Shortcuts dialog over the app's shortcut model, on the main window's dialog host.
//!
//! The dialog edits its own copy of the keymap and the sets. While it is open each edit is put in force at once
//! (menus and the command list show the new keys); OK keeps and saves the edits, Cancel puts the keymap from before
//! back.

use craft::host::{PickRequest, Picked};
use craft::keymap::{Overrides, Platform, Profiles, Trigger};
use craft::menu::shortcuts::{CapNames, ConflictMode, DialogFit, Format, HostedShortcuts, KeyboardPlace, Layout, Options, Outcome};
use craft::ui::dialog::DialogResult;
use craft::ui::notices::{NoticeCenter, NoticeEnd, PostedNotice};
use filmcraft_engine::shortcuts::{DEFAULT_PRESET, DroppedKey};
use serde_json::Value;

use crate::FilmcraftApp;
use crate::i18n::{I18N, lang};

/// How the dialog looks: nearly the whole window, the drawn keyboard over the table, a taken shortcut moving at once, Show listing Application and each panel as production's
/// Commands list did, and the shortcut files FilmCraft reads.
fn options() -> Options {
    Options::default().with(|o| {
        o.layout = Layout::Table;
        o.scope_areas = true;
        o.keyboard = true;
        // Production drew its keyboard across the top of the dialog, over the commands.
        o.keyboard_place = KeyboardPlace::Above;
        // Production's dialog took nearly the whole window, so its keys were large enough to name their commands.
        o.fit = DialogFit::Window;
        // Production's keycaps wrapped a long command name over the key, and a reassignment offered one Undo.
        o.cap_names = CapNames::Wrapped;
        o.single_undo = true;
        // Production gave a recorded shortcut to its command at once and said which command lost it.
        o.conflicts = ConflictMode::Steal;
        // NTMapp: as in every other dialog, Enter is OK while no shortcut is being recorded
        o.enter_is_ok = true;
        // Production's preset row offered no summary.
        o.summary = false;
        o.import_formats = vec![Format::new("filmcraft", tl!("FilmCraft shortcuts"), &["json"]), Format::new("premiere", "Premiere Pro shortcuts", &["kys"])];
        // An edit in the dialog follows the twin and copy rules of `shortcuts.set` and `shortcuts.clear`.
        o.after_edit = Some(Box::new(filmcraft_engine::shortcuts::follow_twins_after_edit));
    })
}

/// The dialog's height without the drawn keyboard and the list of commands, in points.
const REST_HEIGHT: f32 = 300.0;
/// The drawn keyboard's height for each point of the dialog's width.
const KEYBOARD_RATIO: f32 = 0.236;
/// The height the list is given, and the least one beside the drawn keyboard.
const LIST_HEIGHT: f32 = 150.0;
const LEAST_LIST_HEIGHT: f32 = 100.0;
/// The least width of a dialog with the drawn keyboard: its keys name their commands.
const LEAST_WIDTH: f32 = 900.0;

/// NTMapp: the dialog's size in a window of `window` points, none for all of it, and whether it draws the keyboard. The
/// wider the dialog the taller its keyboard, which on a laptop's screen left one row of the list: there the dialog is as
/// wide as leaves the list some rows, and in a still lower window it does without the keyboard.
fn fitted(window: egui::Vec2) -> (Option<egui::Vec2>, bool) {
    let room = window.y - REST_HEIGHT;
    let width = ((room - LIST_HEIGHT) / KEYBOARD_RATIO).max(LEAST_WIDTH);
    let keyboard = room - width.min(window.x) * KEYBOARD_RATIO >= LEAST_LIST_HEIGHT;
    ((keyboard && width < window.x).then(|| egui::vec2(width, window.y)), keyboard)
}

/// NTMapp: what the dialog calls the app's own set of shortcuts: it names this build's product. The session, the files
/// and the commands keep [`DEFAULT_PRESET`].
fn own_set() -> &'static str {
    crate::i18n::t(DEFAULT_PRESET)
}

/// Goes on with the built-in set `from` as `to` while it is the one in use.
fn rename_active(profiles: &mut Profiles, from: &str, to: &'static str) {
    if profiles.active() == from {
        // only the name is kept of a built-in set, so an empty one stands in for it here
        let _ = profiles.select(to, &[(to, Overrides::new())]);
    }
}

/// Opens the dialog (Edit ▸ Keyboard Shortcuts…) over copies of the session's keymap and sets.
pub(crate) fn open(app: &mut FilmcraftApp, ctx: &egui::Context) -> Result<Value, String> {
    let (keymap, mut profiles, mut builtins) = app.session.shortcuts.editing_copy();
    if let Some((name, _)) = builtins.iter_mut().find(|(name, _)| *name == DEFAULT_PRESET) {
        *name = own_set();
    }
    rename_active(&mut profiles, DEFAULT_PRESET, own_set());
    let options = options().with(|o| (o.size, o.keyboard) = fitted(ctx.content_rect().size()));
    let dialog = HostedShortcuts::new(keymap).sets(profiles, builtins).options(options).automation_key("shortcuts");
    super::dialogs::host(ctx).with(|host| {
        host.open(dialog);
    });
    Ok(Value::Null)
}

/// Every pass: puts the dialog's edits in force, runs its file steps, and keeps or drops its keymap when it closed.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    tell_dropped(app, ctx);
    let host = super::dialogs::host(ctx);
    match host.with(|host| host.take::<HostedShortcuts>()) {
        Some(DialogResult::Ok(mut answer)) => {
            if let Some(profiles) = &mut answer.profiles {
                rename_active(profiles, own_set(), DEFAULT_PRESET);
            }
            return app.session.shortcuts.accept(answer.keymap, answer.profiles);
        }
        Some(_) => return app.session.shortcuts.end_preview(),
        None => {}
    }
    let Some((outcomes, keymap)) = host.with(|host| {
        let dialog = host.get_mut::<HostedShortcuts>()?;
        let outcomes = dialog.take_outcomes();
        let changed = outcomes.iter().any(|outcome| matches!(outcome, Outcome::Changed));
        Some((outcomes, changed.then(|| dialog.keymap().clone())))
    }) else {
        return;
    };
    if let Some(keymap) = keymap {
        app.session.shortcuts.preview(&keymap);
    }
    for outcome in outcomes {
        match outcome {
            Outcome::Import { .. } => {
                let mut request = PickRequest::open("shortcuts").title(tl!("Keyboard shortcuts"));
                for format in &options().import_formats {
                    request = request.filter(format.label, format.extensions);
                }
                let ctx = ctx.clone();
                app.pick_ui(request, move |app: &mut FilmcraftApp, picked: Picked| import(app, &ctx, picked));
            }
            Outcome::Export { name, json, .. } => {
                let request = PickRequest::save("shortcuts")
                    .title(tl!("FilmCraft shortcuts"))
                    .file_name(format!("{name}.json"))
                    .suggested_extension("json")
                    .filter("JSON", &["json"]);
                let ctx = ctx.clone();
                app.pick_ui(request, move |_: &mut FilmcraftApp, picked: Picked| {
                    if let Picked::Saved { path, .. } = picked
                        && let Err(e) = std::fs::write(path, &json)
                    {
                        show_error(&ctx, e.to_string());
                    }
                });
            }
            // No export format beyond JSON and no summary are offered, and imports go through the dialog's own
            // reader, so the answers `Remembered` carries have no reader.
            _ => {}
        }
    }
}

/// Most keys a message names.
const NAMED_KEYS: usize = 5;

/// What to say about the keys taken out of shortcut sets: a line for each, the first [`NAMED_KEYS`] of them.
fn dropped_lines(app: &FilmcraftApp, dropped: &[DroppedKey]) -> Vec<String> {
    let label = |id: &str| app.session.shortcuts.command(id).map_or_else(|| id.to_owned(), |c| I18N.t(lang(), &c.label).to_owned());
    let line = |key: &DroppedKey| {
        let keys = Trigger::parse(&key.keys).map_or_else(|_| key.keys.clone(), |t| t.display(Platform::current()));
        tlf!("{set}: {keys} now runs {runs}, not {command}.", set = crate::i18n::named(&key.set), keys, runs = label(&key.runs), command = label(&key.command))
    };
    let mut lines: Vec<String> = dropped.iter().take(NAMED_KEYS).map(line).collect();
    let more = dropped.len().saturating_sub(NAMED_KEYS);
    if more > 0 {
        lines.push(tlf!("And {count} more.", count = more));
    }
    lines
}

/// Says in a notice which keys the saved or imported sets lost, once the window has room for its card. A measuring run
/// posts nothing, so the next real pass posts it. The keys stay pending while the card is up: [`ends`] marks the ones
/// the card names told once the user is done with it (keys added meanwhile get a card of their own), and a card the
/// window's limit dropped is posted again.
fn tell_dropped(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if app.shortcuts_notice.is_some() || app.session.shortcuts.dropped().is_empty() || !crate::notices::has_room(ctx) {
        return;
    }
    let pending = app.session.shortcuts.dropped();
    let count = pending.len();
    let lines = dropped_lines(app, pending);
    let card = PostedNotice::new(tl!("Keyboard shortcuts changed").to_owned()).sticky().message(lines.join("\n")).automation_key("shortcuts.notice");
    app.shortcuts_notice = NoticeCenter::new().post(ctx, &card, &[]).map(|id| (id, count));
}

/// Acts on the ends the one `NoticeCenter` reported this pass, for the card of [`tell_dropped`] only: a card the
/// window's limit dropped is posted again once there is room, with the keys still pending; a close, an expiry, an
/// action or Don't Show Again tells them. Runs in the frame, right after the window showed its cards.
pub(crate) fn ends(app: &mut FilmcraftApp, ends: &[NoticeEnd]) {
    let Some((id, told)) = app.shortcuts_notice else { return };
    for end in ends {
        match end {
            NoticeEnd::Dropped(ended) if *ended == id => {
                app.shortcuts_notice = None;
                return;
            }
            NoticeEnd::Closed(ended) | NoticeEnd::Expired(ended) | NoticeEnd::Action(ended) | NoticeEnd::Silenced { id: ended, .. } if *ended == id => {
                app.shortcuts_notice = None;
                // only the keys the card named; ones added while it was up get a card of their own
                app.session.shortcuts.take_dropped_first(told);
                return;
            }
            _ => {}
        }
    }
}

/// Shows `text` in the open dialog.
fn show_error(ctx: &egui::Context, text: String) {
    super::dialogs::host(ctx).with(|host| {
        if let Some(dialog) = host.get_mut::<HostedShortcuts>() {
            dialog.show_error(text);
        }
    });
}

/// Imports the picked file as a shortcut set into the open dialog; a cancelled or unavailable pick changes nothing. A
/// file that is no shortcut set (a Premiere `.kys`, #2489) shows its message in the dialog and changes nothing.
fn import(app: &mut FilmcraftApp, ctx: &egui::Context, picked: Picked) {
    let text = match picked {
        Picked::Paths(paths) => match paths.first() {
            Some(path) => std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(|e| e.to_string()),
            None => return,
        },
        Picked::Contents(files) => match files.first() {
            Some((_, bytes)) => Ok(String::from_utf8_lossy(bytes).into_owned()),
            None => return,
        },
        _ => return,
    };
    match text.and_then(|text| app.session.shortcuts.set_text(&text)) {
        // a text the dialog refuses shows its message there itself
        Ok((text, dropped)) => {
            super::dialogs::host(ctx).with(|host| {
                if let Some(dialog) = host.get_mut::<HostedShortcuts>()
                    && let Ok(name) = dialog.import_text(ctx, &text)
                    && !dropped.is_empty()
                {
                    // the dialog stores the set under the name it returns, which differs from the file's when that one is taken
                    let stored: Vec<DroppedKey> = dropped.into_iter().map(|key| DroppedKey { set: name.clone(), ..key }).collect();
                    dialog.show_error(dropped_lines(app, &stored).join("\n"));
                }
            })
        }
        Err(e) => show_error(ctx, e),
    }
}
