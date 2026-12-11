//! The community links: the Help menu, the About dialog and the start screen open them. They are
//! the brand's (`brand/*.env`): NTM Digital has its Discord, Pixel Digital its website and
//! Facebook page. A link the brand does not have is not shown anywhere.

use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::PhotocraftApp;

/// The community Discord (empty when the brand has none).
pub const DISCORD: &str = ntm_brand::DISCORD.url;

/// Help-menu link commands the brand has: (id, url), Discord first. Labels live in the engine's
/// `shell_commands::SHELL_COMMANDS`.
pub fn commands() -> &'static [(&'static str, &'static str)] {
    static COMMANDS: OnceLock<Vec<(&str, &str)>> = OnceLock::new();
    COMMANDS.get_or_init(|| {
        [("help.discord", ntm_brand::DISCORD), ("help.website", ntm_brand::WEBSITE), ("help.facebook", ntm_brand::FACEBOOK)]
            .into_iter()
            .filter(|(_, link)| link.is_set())
            .map(|(id, link)| (id, link.url))
            .collect()
    })
}

pub fn url_for(id: &str) -> Option<&'static str> {
    commands().iter().find(|c| c.0 == id).map(|c| c.1)
}

/// The brand's label of link command `id` ("Join the NTM Discord…"; empty for a link it lacks).
pub fn label_for(id: &str) -> &'static str {
    match id {
        "help.discord" => ntm_brand::DISCORD.label,
        "help.website" => ntm_brand::WEBSITE.label,
        "help.facebook" => ntm_brand::FACEBOOK.label,
        _ => "",
    }
}

/// The short name a link shows as on a button or a rail row: the brand's label without its dots
/// ("Pixel Digital on Facebook"), or "Join us on Discord" for the Discord.
pub fn button_label(id: &str) -> String {
    if id == "help.discord" { tl!("Join us on Discord").to_string() } else { crate::i18n::t(label_for(id).trim_end_matches('…')).to_string() }
}

/// Open `url` in the system browser (a new tab on the web) and note it in the status bar. Prefers
/// the platform `open_url` service (reliable on Windows/macOS/Linux); falls back to `ctx.open_url`.
pub fn open(app: &mut PhotocraftApp, ctx: &egui::Context, url: &str) -> Value {
    let opened = app.services.open_url.as_ref().map(|f| f(url).is_ok()).unwrap_or(false);
    if !opened {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }
    let template = "Opened {url}";
    app.ui.status = crate::i18n::fmt(tl!(template), &[("url", url)]);
    json!({"url": url})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_open_through_the_platform_service() {
        // Issue #14: links (Help menu, Discord button, start-page links) must open in the browser.
        // They route through the `open_url` service rather than the unreliable `ctx.open_url`.
        use std::sync::{Arc, Mutex};
        let opened: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let rec = opened.clone();
        let services = crate::Services {
            open_url: Some(Box::new(move |u: &str| {
                rec.lock().unwrap().push(u.to_string());
                Ok(())
            })),
            ..Default::default()
        };
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), services);
        let ctx = app.ctx().clone();
        // Every Help-menu link id reaches the service with its URL.
        for (id, url) in commands() {
            crate::menus::invoke(&mut app, &ctx, id, json!({})).unwrap();
            assert_eq!(opened.lock().unwrap().last().map(String::as_str), Some(*url), "{id}");
        }
        // The direct open() helper (link button / start-page link) also uses it.
        let first = commands()[0].1;
        open(&mut app, &ctx, first);
        assert_eq!(opened.lock().unwrap().last().map(String::as_str), Some(first));
    }

    #[test]
    fn help_menu_lists_links_then_updates_system_info_and_about() {
        let app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
        let help: Vec<String> = crate::menus::menu_rows(&app).into_iter().filter(|i| i.path == ["Help"]).map(|i| i.command.id.to_string()).collect();
        // the brand's links lead the menu; a link it lacks is not there at all
        let links: Vec<&str> = commands().iter().map(|c| c.0).collect();
        assert!(!links.is_empty(), "every brand has a community link");
        assert_eq!(&help[..links.len()], links.as_slice(), "{help:?}");
        for id in ["help.checkForUpdates", "help.systemInfo", "help.about"] {
            assert!(help.iter().any(|h| h == id), "{id} in {help:?}");
        }
        for id in ["help.discord", "help.website", "help.facebook", "help.artcraftWebsite", "help.github", "help.reportIssue"] {
            assert_eq!(help.iter().any(|h| h == id), links.contains(&id), "{id} in {help:?}");
        }
        for (id, _) in commands() {
            assert!(crate::menus::is_live(id) && crate::menus::is_enabled(&app, id), "{id}");
        }
    }

    #[test]
    fn link_commands_open_their_urls() {
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
        let ctx = app.ctx().clone();
        let (id, url) = commands()[0];
        let r = crate::menus::invoke(&mut app, &ctx, id, serde_json::json!({})).unwrap();
        assert_eq!(r["url"], url);
        assert_eq!(app.ui.status, format!("Opened {url}"));
        // every link the brand has is a command with a label, and the labels of the others are empty
        for (id, url) in commands() {
            assert!(!label_for(id).is_empty() && url.starts_with("https://"), "{id}");
        }
        for id in ["help.discord", "help.website", "help.facebook"] {
            assert_eq!(url_for(id).is_none(), label_for(id).is_empty(), "{id}");
        }
    }
}
