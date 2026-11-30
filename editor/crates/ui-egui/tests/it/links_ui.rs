//! Headless UI test of the community links: Help menu commands, the header Discord button, the
//! About dialog and the Home (Import) screen.
//!
//! Set `FILMCRAFT_UI_SNAPSHOT_DIR=<dir>` to also render the window offscreen with wgpu and write
//! `links-*.png` there; without it no GPU is needed.

use crate::support::{Drive, Launch, builder, demo_session, driver, save_snapshot, with_snapshots};
use filmcraft_ui_egui::links;
use serde_json::json;

driver!(Driver);

impl Driver {
    fn demo() -> Self {
        Self::open(demo_session(), with_snapshots(builder()))
    }
    fn snapshot(&mut self, name: &str) {
        save_snapshot(self, 2, &format!("links-{name}.png"));
    }
}

#[test]
fn community_links_everywhere() {
    let mut d = Driver::demo();
    // Help menu: every link is a command that reports the URL it opened.
    for (id, _, url) in links::all() {
        let r = d.ok("engine.execute", json!({"command": id, "params": {}}));
        assert_eq!(r["url"], json!(url), "{id}");
    }
    let menu = d.ok("ui.menu.list", json!({}));
    let text = menu.to_string();
    for (id, label, _) in links::all() {
        assert!(text.contains(id) && text.contains(label), "Help menu lists {id}");
    }
    // A link the brand does not have is not in the Help menu.
    for id in ["help.discord", "help.website", "help.facebook"] {
        assert_eq!(text.contains(id), links::url_for(id).is_some(), "{id}");
    }
    // Header: the Discord button is there for a brand with a Discord, and only then.
    let header = d.ids("header.discord");
    assert_eq!(header.is_empty(), !ntm_brand::DISCORD.is_set(), "{header:?}");
    d.snapshot("header");
    // About dialog: one button for each link of the brand.
    d.ok("engine.execute", json!({"command": "app.about", "params": {}}));
    d.frames(3);
    let about = d.ids("about.");
    for (id, _, _) in links::all() {
        let want = format!("about.{}", id.trim_start_matches("help."));
        assert!(about.contains(&want), "{want} in {about:?}");
    }
    // ... and none for a link the brand does not have
    for id in ["help.discord", "help.website", "help.facebook"] {
        let name = format!("about.{}", id.trim_start_matches("help."));
        assert_eq!(about.contains(&name), links::url_for(id).is_some(), "{name} in {about:?}");
    }
    d.snapshot("about");
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(3);
    assert!(d.ids("about.").is_empty(), "Escape closes About");
    // Home screen (Import mode): community links.
    d.ok("engine.execute", json!({"command": "mode.import", "params": {}}));
    d.frames(3);
    let home = d.ids("import.link.");
    for (id, _, _) in links::all() {
        let want = format!("import.link.{}", id.trim_start_matches("help."));
        assert!(home.contains(&want), "{want} in {home:?}");
    }
    for id in ["help.discord", "help.website", "help.facebook"] {
        let name = format!("import.link.{}", id.trim_start_matches("help."));
        assert_eq!(home.contains(&name), links::url_for(id).is_some(), "{name} in {home:?}");
    }
    d.snapshot("home");
}
