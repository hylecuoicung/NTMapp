//! Whatever a click opens over a dialog, a panel or an options bar (a drop-down list, a menu, a box of settings) lies
//! inside the window, shows its entries or can be scrolled to them, and goes away at Esc without what it hangs from.

use egui::accesskit::{NodeId, Role};
use egui::{Id, Key, Modifiers, Pos2, Rect, ViewportId, pos2, vec2};

use super::desk::Desk;
use super::dialogs::{Known, asked, ended, reach, texts};
use super::look::{CLOSE, Look, Part};
use super::panels;
use super::report::{Report, place};
use super::tools::{self, turned};
use super::{SMALL, Screen};
use crate::state::Tool;

/// What a person chooses from in what opens.
const ENTRIES: &[Role] =
    &[Role::ListBoxOption, Role::MenuListOption, Role::MenuItem, Role::MenuItemRadio, Role::MenuItemCheckBox, Role::TreeItem, Role::ListItem];

/// The controls that open something only when the button is held down on them, and why.
const HELD: &[(&str, &str)] =
    &[("Quick Selection Tool", "a click takes the tool, as in the toolbar"), ("Lasso Tool", "a click takes the tool, as in the toolbar")];

/// The tests the panels are shared out to, and the tools.
const PARTS: usize = 3;

/// Points from the end of a field to the middle of its arrow.
const ARROW: f32 = 9.0;

/// Points one turn of the wheel scrolls a list by.
const WHEEL: f32 = 100.0;

/// Points one turn of the wheel scrolls to a control by.
const NEARER: f32 = 40.0;

/// What a click opened over a window.
pub(super) struct Opened {
    /// The window it is in: the one that was clicked, or one of its own.
    pub(super) viewport: ViewportId,
    own: bool,
    pub(super) look: Look,
    /// Its outermost part.
    pub(super) top: usize,
    id: NodeId,
    /// The entries that can be picked.
    pub(super) entries: Vec<Part>,
}

impl Opened {
    /// What `look`, the window `viewport`, shows on `area` that `before` did not.
    fn on(area: Rect, before: &Look, look: Look, viewport: ViewportId, own: bool) -> Option<Self> {
        let new = |part: &Part| before.find(part.id).is_none() && part.shown.is_positive() && part.role != Role::Tooltip && area.contains_rect(part.shown);
        let tops = look.parts.iter().enumerate().filter(|(_, part)| new(part) && !look.has_above(part, new));
        let top = tops.max_by_key(|(at, _)| look.below(*at).len()).map(|(at, _)| at)?;
        let entries = look.below(top).iter().filter(|part| ENTRIES.contains(&part.role) && part.enabled).cloned().collect();
        Some(Self { viewport, own, id: look.parts[top].id, look, top, entries })
    }

    /// Whether it is still there.
    fn stands(&self, desk: &mut Desk) -> bool {
        desk.frames(1);
        desk.viewports().contains(&self.viewport) && desk.rest(self.viewport).find(self.id).is_some()
    }
}

/// What there is before a click, to tell by what the click opens.
pub(super) struct Before {
    viewport: ViewportId,
    look: Look,
    /// The menus, lists and boxes that are open over the window.
    popups: Vec<Id>,
    windows: Vec<ViewportId>,
}

impl Before {
    pub(super) fn of(desk: &mut Desk, viewport: ViewportId) -> Self {
        let look = desk.rest(viewport);
        Self { viewport, look, popups: desk.popups(viewport).into_iter().map(|(id, _)| id).collect(), windows: desk.viewports() }
    }

    /// The menu, the list or the box that opened since. A panel in a window of its own opens its lists in a window, too.
    pub(super) fn opened(&self, desk: &mut Desk) -> Option<Opened> {
        let look = desk.rest(self.viewport);
        if let Some(window) = desk.viewports().into_iter().find(|window| !self.windows.contains(window)) {
            let look = desk.rest(window);
            return Opened::on(Rect::EVERYTHING, &Look::empty(Rect::NOTHING), look, window, true);
        }
        let popup = desk.popups(self.viewport).into_iter().rfind(|(id, _)| !self.popups.contains(id))?;
        Opened::on(popup.1.expand(2.0 * CLOSE), &self.look, look, self.viewport, false)
    }
}

/// Whether a click on `part` opens something to choose from.
pub(super) fn opens(part: &Part) -> bool {
    matches!(part.role, Role::ComboBox | Role::EditableComboBox) || (part.opens && part.is_control() && !part.is_field())
}

/// Where a click on `part` opens its list: a field that can be typed in has an arrow at its end.
fn at(part: &Part) -> Pos2 {
    if part.role == Role::EditableComboBox { pos2(part.shown.max.x - ARROW, part.shown.center().y) } else { part.shown.center() }
}

/// Brings the part `id` of the window `viewport` into view, and gives it as it stands then.
pub(super) fn in_view(desk: &mut Desk, viewport: ViewportId, id: NodeId) -> Option<Part> {
    let stands = |look: &Look| look.find(id).map(|at| look.parts[at].clone());
    let part = stands(&desk.look(viewport))?;
    if part.whole() {
        return Some(part);
    }
    desk.reveal(viewport, id);
    let look = desk.rest(viewport);
    let mut part = stands(&look)?;
    let view = look.above(&part).map(|above| above.shown).find(|shown| shown.is_positive());
    if !part.whole()
        && let Some(view) = view
    {
        // A number field with the keyboard would take the wheel.
        desk.leave_field();
        for step in [vec2(0.0, -NEARER), vec2(0.0, NEARER)] {
            turned(desk, viewport, view.center(), step, vec![part.clone()]);
            part = stands(&desk.look(viewport))?;
            if part.whole() {
                break;
            }
        }
    }
    (part.shown.width() > 2.0 * CLOSE && part.shown.height() > 2.0 * CLOSE).then_some(part)
}

/// Clicks on the part `id` of the window `viewport` and gives what that opens over the window.
pub(super) fn open(desk: &mut Desk, viewport: ViewportId, id: NodeId) -> Option<Opened> {
    let part = in_view(desk, viewport, id)?;
    clicked(desk, viewport, &part)
}

/// Clicks on `part`, which is in view, and gives what that opens over the window `viewport`.
fn clicked(desk: &mut Desk, viewport: ViewportId, part: &Part) -> Option<Opened> {
    let before = Before::of(desk, viewport);
    desk.click(viewport, at(part));
    before.opened(desk)
}

/// Puts `opened` away with Esc. Gives whether that took one press.
pub(super) fn put_away(desk: &mut Desk, opened: &Opened) -> bool {
    for presses in 0..3 {
        desk.key(opened.viewport, Key::Escape, Modifiers::NONE);
        if !opened.stands(desk) {
            return presses == 0;
        }
    }
    false
}

/// Checks what a click on `part` of `subject`, in the window `viewport`, opens, and puts it away.
pub(super) fn check(desk: &mut Desk, viewport: ViewportId, subject: &str, part: &Part, report: &mut Report) -> Option<Opened> {
    let subject = &format!("{subject} \u{25b8} {}", part.title());
    let front = desk.front();
    let Some(ready) = in_view(desk, viewport, part.id) else {
        // `reach` tells what cannot be scrolled to.
        report.note(subject, &desk.screen, "it is not in view, and was not clicked");
        return None;
    };
    match clicked(desk, viewport, &ready) {
        Some(opened) => {
            judge(desk, subject, &opened, report);
            Some(opened)
        }
        None => {
            if let Some(over) = desk.front().filter(|over| Some(*over) != front) {
                asked(desk, over, subject, report);
            } else if !HELD.iter().any(|(name, _)| part.name == *name) {
                report.part(subject, &desk.screen, part, "a click on it opens nothing");
            }
            None
        }
    }
}

/// Checks `opened`, which stands over what was clicked, and puts it away.
pub(super) fn judge(desk: &mut Desk, subject: &str, opened: &Opened, report: &mut Report) {
    let screen = desk.screen;
    let (viewport, look, top) = (opened.viewport, &opened.look, opened.top);
    let popup = &look.parts[top];
    let work = screen.work();
    if opened.own && desk.outer(viewport).is_some_and(|outer| !work.expand(CLOSE).contains_rect(outer)) {
        let outer = desk.outer(viewport).map_or_else(String::new, place);
        report.part(subject, &screen, popup, &format!("the window of what it opens, at {outer}, reaches out of the screen's free area {}", place(work)));
    } else if !look.window.expand(CLOSE).contains_rect(popup.laid) || !popup.whole() {
        report.part(subject, &screen, popup, &format!("what it opens reaches out of the window {}", place(look.window)));
    }
    let over = |tip: &&Part| tip.role == Role::Tooltip && tip.shown.intersect(popup.shown).width() > CLOSE && tip.shown.intersect(popup.shown).height() > CLOSE;
    if let Some(tip) = look.parts.iter().find(over) {
        report.part(subject, &screen, tip, "a tooltip lies over what it opens");
    }
    texts(desk, viewport, subject, look, top, popup.shown, report);
    let around: Rect = popup.shown;
    if opened.entries.is_empty() && matches!(popup.role, Role::ListBox | Role::Menu | Role::Tree) {
        report.note(subject, &screen, "what it opens has nothing to choose from");
    }
    let mut hidden: Vec<Part> = opened.entries.iter().filter(|entry| !entry.whole()).cloned().collect();
    for step in [vec2(0.0, -WHEEL), vec2(0.0, WHEEL)] {
        if !hidden.is_empty() {
            hidden = turned(desk, viewport, around.center(), step, hidden);
        }
    }
    let last = desk.look(viewport);
    for entry in &hidden {
        let (shown, now) = (place(around), ended(&last, entry));
        report.part(subject, &screen, entry, &format!("what it opens, at {shown}, cannot be scrolled to it: {now}"));
    }
    reach(desk, viewport, subject, look, top, &Known::new(), report);
    if !put_away(desk, opened) {
        report.fault(subject, &screen, "one Esc does not put away what it opens");
    }
    report.checked += 1;
}

/// Checks what each control below `top` of `look`, the window `viewport`, opens.
fn each(desk: &mut Desk, viewport: ViewportId, subject: &str, look: &Look, top: usize, report: &mut Report) {
    let openers: Vec<Part> = look.controls(top).into_iter().filter(|part| opens(part)).cloned().collect();
    for part in openers {
        if desk.look(viewport).find(part.id).is_none() {
            report.note(subject, &desk.screen, &format!("{} went away before it was clicked", part.title()));
            continue;
        }
        check(desk, viewport, subject, &part, report);
        desk.point_away(viewport);
    }
}

fn every_tool(part: usize) {
    let screen: Screen = SMALL;
    let mut report = Report::new(format!("every_list_of_a_tool_opens_{part}"));
    let mut desk = Desk::new(screen);
    tools::picture(&mut desk, &mut report);
    for &tool in Tool::ALL.iter().skip(part).step_by(PARTS) {
        tools::take(&mut desk, tool);
        let look = desk.rest(ViewportId::ROOT);
        match tools::options(&look) {
            Some(top) => each(&mut desk, ViewportId::ROOT, tool.id(), &look, top, &mut report),
            None => report.fault(tool.id(), &screen, "there is no options bar"),
        }
        report.names(tool.id(), &desk);
    }
    report.finish(desk.frames);
}

fn every_panel(part: usize) {
    let mut report = Report::new(format!("every_list_of_a_panel_opens_{part}"));
    let mut desk = Desk::new(SMALL);
    for panel in panels::all().skip(part).step_by(PARTS) {
        let name = (panel.label)();
        let subject = format!("{name} panel");
        match panels::open(&mut desk, panel, &mut report) {
            Ok(viewport) => {
                let look = desk.rest(viewport);
                match panels::shown(&look, &name) {
                    Some(top) => each(&mut desk, viewport, &subject, &look, top, &mut report),
                    None => report.fault(&subject, &SMALL, "it closed by itself"),
                }
            }
            Err(error) => report.fault(&subject, &SMALL, &format!("it cannot be opened: {error}")),
        }
        report.names(&subject, &desk);
    }
    report.finish(desk.frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($share:ident: $($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            $share($part);
        })*
    };
}

shares! { every_tool: every_list_of_a_tool_opens_0 0, every_list_of_a_tool_opens_1 1, every_list_of_a_tool_opens_2 2 }

shares! { every_panel: every_list_of_a_panel_opens_0 0, every_list_of_a_panel_opens_1 1, every_list_of_a_panel_opens_2 2 }
