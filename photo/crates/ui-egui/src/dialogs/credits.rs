//! The About window's data: every contributor (GitHub login always; display and real names only with recorded
//! consent) and the AI models that helped. build.rs bakes the tables into the binary from
//! contributors/contributors.json; nothing is read at run time. The framework's `AboutDialog` draws them.
//!
//! NTMapp: the About tab shows the brand (`ntm_brand`): its product name, its links and its copyright line. The
//! Contributors and Models tabs are upstream PhotoCraft's, whose work this product is built on.

use craft::ui::dialog::DialogId;
use craft::ui::patterns::form_dialogs::{AboutInfo, AboutLink, AboutTab, Contributor as CreditedPerson, Credits, HostedAbout, HostedReport, ModelCredit};

use crate::PhotocraftApp;

/// One contributor row as build.rs bakes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contributor {
    /// The GitHub login.
    pub login: &'static str,
    /// The display name, present only with recorded consent.
    pub display_name: Option<&'static str>,
    /// The real name, present only with recorded consent.
    pub real_name: Option<&'static str>,
    /// Merged pull requests.
    pub prs: u64,
    /// Commits.
    pub commits: u64,
    /// Lines added.
    pub lines_added: u64,
    /// Lines deleted.
    pub lines_deleted: u64,
    /// Binary assets added.
    pub binary_added: u64,
    /// Binary assets deleted.
    pub binary_deleted: u64,
    /// ISO 8601 UTC; empty for someone credited only through a merged PR.
    pub first_commit: &'static str,
    /// ISO 8601 UTC of the last commit; empty like `first_commit`.
    pub last_commit: &'static str,
}

/// One AI model row as build.rs bakes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// The company that made the model.
    pub company: &'static str,
    /// The model's name.
    pub model: &'static str,
    /// The model's version.
    pub version: &'static str,
    /// Commits the model took part in.
    pub commits: u64,
    /// Lines added.
    pub lines_added: u64,
    /// Lines deleted.
    pub lines_deleted: u64,
}

include!(concat!(env!("OUT_DIR"), "/credits.rs"));

/// The framework's credits rows, built from the baked tables.
pub fn credits() -> Credits {
    let people: Vec<CreditedPerson> = CONTRIBUTORS
        .iter()
        .map(|c| {
            let mut person = CreditedPerson::new(c.login)
                .counts(c.prs, c.commits)
                .lines(c.lines_added, c.lines_deleted)
                .binary(c.binary_added, c.binary_deleted)
                .active(c.first_commit, c.last_commit);
            if let Some(name) = c.display_name {
                person = person.display_name(name);
            }
            if let Some(name) = c.real_name {
                person = person.real_name(name);
            }
            person
        })
        .collect();
    let models: Vec<ModelCredit> =
        MODELS.iter().map(|m| ModelCredit::new(m.company, m.model, m.version).work(m.commits, m.lines_added, m.lines_deleted)).collect();
    Credits::new(people, models, TOTAL_COMMITS)
}

/// The About tab's contents: name, blurb, version, the community button and the project links.
pub fn about_info(_app: &PhotocraftApp) -> AboutInfo {
    about_info_for(crate::os_window::identity(), photocraft_engine::build_info::long_version(), photocraft_engine::build_info::git_sha())
}

fn about_info_for(identity: crate::os_window::LaunchIdentity, version: String, commit: Option<&str>) -> AboutInfo {
    let nightly = identity == crate::os_window::LaunchIdentity::NightlyV1;
    let version = if nightly { nightly_about_version(&version, commit) } else { version };
    // NTMapp: the brand's own links (`brand/*.env`), the first as the wide community button. Upstream's
    // website, GitHub, ArtCraft and issue links belong to another product, so none of them is shown.
    let mut links = crate::links::commands().iter().map(|(id, url)| AboutLink::new(crate::links::button_label(id), *url));
    let mut info = AboutInfo::new(crate::os_window::name_for(identity), format!("{} — a native image editor.", ntm_brand::photo::PRODUCT), version);
    if let Some(first) = links.next() {
        info = info.community(first);
    }
    info.links(links).built_with(format!("Copyright 2026. {}. Built on the open-source PhotoCraft (MIT OR Apache-2.0).", ntm_brand::COMPANY))
}

fn nightly_about_version(version: &str, commit: Option<&str>) -> String {
    format!("{version}\nCommit: {}", commit.filter(|value| !value.is_empty()).unwrap_or("unavailable"))
}

/// Opens the About dialog on `tab`.
pub fn open_about(app: &mut PhotocraftApp, tab: AboutTab) -> DialogId {
    let dialog = HostedAbout::new(about_info(app), credits()).tab(tab);
    app.framework.dialogs.open(dialog)
}

/// Opens Help › System Info: the version line as the summary, the platform and graphics facts as lines.
pub fn open_system_info(app: &mut PhotocraftApp) -> DialogId {
    let mut lines = crate::gpu_status::system_info_ui(app);
    let summary = if lines.is_empty() { String::new() } else { lines.remove(0) };
    app.framework.dialogs.open(HostedReport::new(tl!("System Info"), summary, lines))
}

/// The result pump (a `TAKERS` row): opens a link the About dialog took and copies System Info. Each call takes only
/// what the dialogs filed since the last call.
pub(crate) fn take(app: &mut PhotocraftApp, ctx: &egui::Context) {
    if let Some(url) = app.framework.dialogs.get_mut::<HostedAbout>().and_then(HostedAbout::take_link) {
        crate::links::open(app, ctx, &url);
    }
    // Issue reports take the English lines whatever the interface language, as the Copy button always has.
    if app.framework.dialogs.get_mut::<HostedReport>().and_then(HostedReport::take_copied).is_some() {
        ctx.copy_text(crate::gpu_status::system_info(app).join("\n"));
    }
}

#[cfg(test)]
mod nightly_about_tests {
    use super::*;
    use crate::os_window::LaunchIdentity;

    #[test]
    fn stable_about_carries_the_brand_name_the_version_and_the_brand_links_only() {
        let info = about_info_for(LaunchIdentity::Stable, "0.23.1 (dev build)".into(), None);
        let expected = AboutInfo::new(ntm_brand::photo::PRODUCT, "", "0.23.1 (dev build)".to_owned());
        assert_eq!(info.app_name, expected.app_name);
        assert_eq!(info.version, expected.version);
        assert!(info.blurb.as_str().starts_with(ntm_brand::photo::PRODUCT), "{}", info.blurb.as_str());
        assert!(info.built_with.as_str().contains(ntm_brand::COMPANY), "{}", info.built_with.as_str());
        // the community button, then the other links: the brand's, in the Help menu's order
        let shown: Vec<String> = info.community.iter().chain(&info.links).map(|link| link.url.clone()).collect();
        let brand: Vec<String> = crate::links::commands().iter().map(|c| c.1.to_owned()).collect();
        assert!(!brand.is_empty(), "every brand has a community link");
        assert_eq!(shown, brand);
        for link in info.community.iter().chain(&info.links) {
            assert!(!link.label.as_str().is_empty() && !link.label.as_str().ends_with('…'), "{}", link.label.as_str());
        }
    }

    #[test]
    fn nightly_about_names_its_channel_and_keeps_the_brand_links() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let version = "0.23.1-nightly.20261121.17.1.g0123456789ab";
        let info = about_info_for(LaunchIdentity::NightlyV1, version.into(), Some(commit));
        let expected = AboutInfo::new("PhotoCraft Nightly", "", nightly_about_version(version, Some(commit)));
        assert_eq!(info.app_name, expected.app_name);
        assert_eq!(info.version, expected.version);
        assert_eq!(info.links.len() + 1, crate::links::commands().len());
        assert_eq!(info.community.unwrap().url, crate::links::commands()[0].1);
    }

    #[test]
    fn nightly_about_retains_the_full_tag_and_commit_without_inventing_missing_provenance() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let version = "0.23.1-nightly.20261121.17.1.g0123456789ab";
        assert_eq!(nightly_about_version(version, Some(commit)), format!("{version}\nCommit: {commit}"));
        assert_eq!(nightly_about_version(version, None), format!("{version}\nCommit: unavailable"));
        assert_eq!(nightly_about_version(version, Some("")), format!("{version}\nCommit: unavailable"));
    }
}
