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
    // Help menu rows (the menu model): each link row says the address it opens.
    let menu = d.ok("ui.menu.list", json!({}));
    let rows = menu.as_array().expect("the menu rows");
    for (id, _, url) in links::all() {
        let row = rows.iter().find(|row| row["id"] == *id).unwrap_or_else(|| panic!("Help menu lists {id}"));
        assert_eq!(row["tooltip"], json!(url), "{id}'s row says its own address");
    }
    // A link the brand does not have is not in the Help menu.
    for id in ["help.discord", "help.website", "help.facebook"] {
        assert_eq!(rows.iter().any(|row| row["id"] == id), links::url_for(id).is_some(), "{id}");
    }
    // Header: the Discord button is there for a brand with a Discord, and only then.
    let header = d.ids("header.discord");
    assert_eq!(header.is_empty(), !ntm_brand::DISCORD.is_set(), "{header:?}");
    d.snapshot("header");
    // About dialog (the framework's): one link for each the brand has, read from its access tree by
    // their visible labels, and none for a link the brand does not have.
    d.ok("engine.execute", json!({"command": "app.about", "params": {}}));
    d.frames(3);
    {
        use egui_kittest::kittest::Queryable as _;
        for (_, label, url) in links::all() {
            let label = label.trim_end_matches('…');
            d.harness.query_by_label(label).unwrap_or_else(|| panic!("About lists {label}")).click();
            crate::support::step(&mut d.harness, |_| {});
            let output = craft::ui::runtime::frame::take_output(&d.harness.ctx);
            assert!(
                output.opened.iter().any(|request| matches!(request, craft::ui::runtime::open::OpenRequest::Url { url: target, .. } if target == url)),
                "{label} opens {url}"
            );
        }
        for link in [ntm_brand::DISCORD, ntm_brand::WEBSITE, ntm_brand::FACEBOOK] {
            let label = link.label.trim_end_matches('…');
            assert_eq!(d.harness.query_by_label(label).is_some(), link.is_set(), "About lists {label} only when the brand has it");
        }
    }
    d.snapshot("about");
    d.ok("ui.key", json!({"key": "Escape"}));
    d.frames(3);
    assert!(d.harness.state().dialog.is_none(), "Escape closes About");
    // Home: community links.
    d.ok("engine.execute", json!({"command": "mode.home", "params": {}}));
    d.frames(3);
    let home = d.ids("home.link.");
    for (id, _, _) in links::all() {
        let want = format!("home.link.{}", id.trim_start_matches("help."));
        assert!(home.contains(&want), "{want} in {home:?}");
    }
    for id in ["help.discord", "help.website", "help.facebook"] {
        let name = format!("home.link.{}", id.trim_start_matches("help."));
        assert_eq!(home.contains(&name), links::url_for(id).is_some(), "{name} in {home:?}");
    }
    d.snapshot("home");
}
