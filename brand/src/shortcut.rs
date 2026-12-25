//! The Start menu shortcut the installers write, which Windows takes the app's picture on the taskbar from.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How old the shortcut is when the first window opens.
const SETTLE: Duration = Duration::from_secs(6);

/// How long the first window of `product` waits. Windows needs a moment to read a shortcut an installer has just
/// written, and a window that opens before that has a blank picture on the taskbar until the app is closed: 7 of 8
/// starts at once after an installer, none of those 3 seconds later or more. No time at all on every other start.
pub fn wait(product: &str) -> Duration {
    if !cfg!(windows) {
        return Duration::ZERO;
    }
    // the Start menu of the user and of the computer
    let menus =
        ["APPDATA", "ProgramData"].into_iter().filter_map(std::env::var_os).map(|data| PathBuf::from(data).join(r"Microsoft\Windows\Start Menu\Programs"));
    rest(menus, product, SystemTime::now())
}

fn rest(menus: impl IntoIterator<Item = PathBuf>, product: &str, now: SystemTime) -> Duration {
    let written = |menu: PathBuf| std::fs::metadata(menu.join(format!("{product}.lnk"))).and_then(|link| link.modified()).ok();
    // a time still to come says nothing: the clock was set back
    let ages = menus.into_iter().filter_map(written).filter_map(|written| now.duration_since(written).ok());
    ages.map(|age| SETTLE.saturating_sub(age)).max().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_window_waits_for_a_shortcut_written_just_now() {
        let folder = std::env::temp_dir().join(format!("ntm-brand-shortcut-{}", std::process::id()));
        let menus = [folder.join("user"), folder.join("computer")];
        let written = SystemTime::now();
        let write = |menu: &PathBuf, at: SystemTime| {
            std::fs::create_dir_all(menu).unwrap();
            std::fs::File::create(menu.join("Some App.lnk")).unwrap().set_modified(at).unwrap();
        };
        let after = |product: &str, seconds: u64| rest(menus.clone(), product, written + Duration::from_secs(seconds));

        assert_eq!(after("Some App", 1), Duration::ZERO, "no shortcut: a portable copy");
        write(&menus[0], written);
        assert_eq!(after("Some App", 1), SETTLE - Duration::from_secs(1));
        assert_eq!(after("Some App", 3600), Duration::ZERO, "every other start");
        assert_eq!(after("Another App", 1), Duration::ZERO, "the other brand's app is not this one");
        write(&menus[0], written + Duration::from_secs(60));
        assert_eq!(after("Some App", 1), Duration::ZERO, "the clock was set back");
        write(&menus[1], written);
        assert_eq!(after("Some App", 2), SETTLE - Duration::from_secs(2), "installed for everyone");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
