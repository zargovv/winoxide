//! The pages of Windows' settings, and its older tools, as something to be
//! found in Start.

use std::sync::LazyLock;

use crate::apps::{App, fits};

/// The settings themselves, whose icon the pages have.
pub const SETTINGS: &str =
  "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// How a page is addressed.
const PAGE: &str = "ms-settings:";

/// More of them would only be in the way.
const MOST: usize = 5;

#[must_use]
pub fn is_page(id: &str) -> bool {
  id.starts_with(PAGE)
}

/// Where each is: a page, or a file of Windows'. What Windows calls it, and
/// what else one may look for it by.
const ALL: &[(&str, &str, &str)] = &[
  (
    "display",
    "Display",
    "screen monitor resolution scale brightness hdr",
  ),
  (
    "display-advanced",
    "Advanced display",
    "refresh rate hertz hz monitor",
  ),
  (
    "display-advancedgraphics",
    "Graphics",
    "gpu performance per app",
  ),
  ("nightlight", "Night light", "blue warm colors"),
  (
    "sound",
    "Sound",
    "audio speakers volume output input headphones",
  ),
  ("apps-volume", "Volume mixer", "audio app sound"),
  (
    "notifications",
    "Notifications",
    "alerts banners do not disturb",
  ),
  ("quiethours", "Focus", "do not disturb assist"),
  (
    "powersleep",
    "Power & battery",
    "sleep screen off energy saver",
  ),
  (
    "storagesense",
    "Storage",
    "disk space clean temporary files",
  ),
  (
    "multitasking",
    "Multitasking",
    "snap windows desktops alt tab",
  ),
  ("clipboard", "Clipboard", "history paste sync"),
  (
    "project",
    "Projecting to this PC",
    "wireless display miracast",
  ),
  ("remotedesktop", "Remote Desktop", "rdp connect"),
  (
    "about",
    "About",
    "pc name rename specifications version processor memory",
  ),
  ("activation", "Activation", "license product key"),
  ("troubleshoot", "Troubleshoot", "fix problems"),
  (
    "recovery",
    "Recovery",
    "reset this pc go back advanced startup",
  ),
  ("developers", "For developers", "developer mode sudo"),
  (
    "bluetooth",
    "Bluetooth & devices",
    "pair headphones mouse keyboard",
  ),
  ("printers", "Printers & scanners", "print fax"),
  (
    "mousetouchpad",
    "Mouse",
    "pointer speed buttons scroll wheel",
  ),
  ("devices-touchpad", "Touchpad", "gestures tap"),
  ("typing", "Typing", "keyboard autocorrect suggestions"),
  ("pen", "Pen & Windows Ink", "stylus"),
  ("autoplay", "AutoPlay", "usb drive card"),
  ("usb", "USB", "connection"),
  ("camera", "Cameras", "webcam"),
  (
    "mobile-devices",
    "Mobile devices",
    "phone link android iphone",
  ),
  (
    "network-status",
    "Network & internet",
    "connection data usage",
  ),
  ("network-wifi", "Wi-Fi", "wireless internet"),
  ("network-ethernet", "Ethernet", "cable ip address dns"),
  ("network-vpn", "VPN", "private network"),
  ("network-mobilehotspot", "Mobile hotspot", "share internet"),
  (
    "network-airplanemode",
    "Airplane mode",
    "radio wireless off",
  ),
  ("network-proxy", "Proxy", "server"),
  ("personalization", "Personalization", "look customize"),
  (
    "personalization-background",
    "Background",
    "wallpaper desktop picture",
  ),
  (
    "personalization-colors",
    "Colors",
    "dark light mode accent transparency",
  ),
  ("themes", "Themes", "look desktop icons"),
  ("lockscreen", "Lock screen", "screen saver picture"),
  ("fonts", "Fonts", "install typeface"),
  (
    "personalization-start",
    "Windows' Start",
    "menu recommended",
  ),
  ("taskbar", "Windows' Taskbar", "alignment hide tray"),
  (
    "appsfeatures",
    "Installed apps",
    "uninstall remove programs",
  ),
  (
    "defaultapps",
    "Default apps",
    "browser open with file types",
  ),
  (
    "optionalfeatures",
    "Optional features",
    "add windows feature",
  ),
  ("startupapps", "Startup", "apps start sign in autostart"),
  ("videoplayback", "Video playback", "hdr"),
  ("yourinfo", "Your info", "account picture"),
  ("emailandaccounts", "Email & accounts", "mail microsoft"),
  (
    "signinoptions",
    "Sign-in options",
    "password pin fingerprint face hello",
  ),
  ("otherusers", "Other users", "family add account"),
  ("workplace", "Access work or school", "domain organization"),
  ("sync", "Windows Backup", "sync settings onedrive"),
  ("dateandtime", "Date & time", "clock time zone"),
  (
    "regionlanguage",
    "Language & region",
    "keyboard layout format country",
  ),
  ("speech", "Speech", "voice"),
  ("gaming-gamebar", "Game Bar", "xbox controller"),
  ("gaming-gamedvr", "Captures", "record screen clips"),
  ("gaming-gamemode", "Game Mode", "performance"),
  ("easeofaccess", "Accessibility", "ease of access"),
  ("easeofaccess-display", "Text size", "larger accessibility"),
  (
    "easeofaccess-visualeffects",
    "Visual effects",
    "animation transparency scrollbars",
  ),
  (
    "easeofaccess-mousepointer",
    "Mouse pointer and touch",
    "cursor size color",
  ),
  ("easeofaccess-cursor", "Text cursor", "caret thickness"),
  ("easeofaccess-magnifier", "Magnifier", "zoom"),
  (
    "easeofaccess-colorfilter",
    "Color filters",
    "color blind grayscale",
  ),
  (
    "easeofaccess-highcontrast",
    "Contrast themes",
    "high contrast",
  ),
  ("easeofaccess-narrator", "Narrator", "screen reader"),
  (
    "easeofaccess-closedcaptioning",
    "Captions",
    "subtitles live",
  ),
  (
    "easeofaccess-keyboard",
    "Keyboard accessibility",
    "sticky filter toggle keys on-screen",
  ),
  ("privacy", "Privacy & security", "permissions"),
  (
    "windowsdefender",
    "Windows Security",
    "virus antivirus defender firewall",
  ),
  ("findmydevice", "Find my device", "lost"),
  ("privacy-location", "Location", "gps privacy"),
  (
    "privacy-webcam",
    "Camera access",
    "privacy webcam permission",
  ),
  (
    "privacy-microphone",
    "Microphone access",
    "privacy permission",
  ),
  (
    "search-permissions",
    "Search permissions",
    "history safe search cloud",
  ),
  (
    "cortana-windowssearch",
    "Searching Windows",
    "index find files",
  ),
  ("windowsupdate", "Windows Update", "check for updates"),
  (
    "windowsupdate-history",
    "Update history",
    "uninstall updates",
  ),
  (
    "windowsupdate-options",
    "Advanced update options",
    "active hours pause drivers",
  ),
  ("windowsinsider", "Windows Insider Program", "preview beta"),
  (r"\devmgmt.msc", "Device Manager", "drivers hardware"),
  (
    r"\diskmgmt.msc",
    "Disk Management",
    "partition volume format drive letter",
  ),
  (r"\services.msc", "Services", "start stop service"),
  (r"\eventvwr.msc", "Event Viewer", "log errors"),
  (
    r"\compmgmt.msc",
    "Computer Management",
    "administrative tools",
  ),
  (
    r"\SystemPropertiesAdvanced.exe",
    "Advanced system settings",
    "environment variables path virtual memory",
  ),
  (
    r"\ncpa.cpl",
    "Network connections",
    "adapter ip address dns",
  ),
  (
    r"\appwiz.cpl",
    "Programs and Features",
    "uninstall change windows features",
  ),
  (
    r"\powercfg.cpl",
    "Power options",
    "plan high performance lid",
  ),
  (
    r"\mmsys.cpl",
    "Sound devices",
    "playback recording speakers microphone",
  ),
  (r"\timedate.cpl", "Internet time", "clock time zone sync"),
];

fn all() -> &'static [(App, &'static str)] {
  static APPS: LazyLock<Vec<(App, &str)>> = LazyLock::new(|| {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let each = ALL.iter().map(|(at, name, words)| {
      let id = match at.strip_prefix('\\') {
        Some(file) => format!(r"{windows}\System32\{file}"),
        None => format!("{PAGE}{at}"),
      };
      let app = App {
        id,
        name: (*name).into(),
        program: String::new(),
      };
      (app, *words)
    });
    each.collect()
  });
  &APPS
}

/// Those meant by a few letters, the best first. One alone means nothing.
#[must_use]
pub fn found(typed: &str) -> Vec<&'static App> {
  let wanted = typed.trim().to_lowercase();
  if wanted.chars().count() < 2 {
    return Vec::new();
  }
  let scored = all().iter().filter_map(|(app, words)| {
    let by_name = fits(&app.name, &wanted);
    // By what it is about, each word has to be the beginning of one.
    let about = || {
      let mut typed = wanted.split_whitespace();
      let name = app.name.to_lowercase();
      let is = |w: &str| {
        let mut all = words.split_whitespace().chain(name.split_whitespace());
        all.any(|word| word.starts_with(w))
      };
      typed.all(is).then_some(2)
    };
    Some((by_name.or_else(about)?, app))
  });
  let mut scored: Vec<_> = scored.collect();
  scored.sort_by_key(|(score, _)| *score);
  scored.into_iter().map(|(_, app)| app).take(MOST).collect()
}

#[cfg(test)]
mod tests {
  use std::collections::HashSet;

  use super::*;

  fn names(typed: &str) -> Vec<&str> {
    found(typed).into_iter().map(|a| a.name.as_str()).collect()
  }

  #[test]
  fn a_page_is_found_by_its_name_or_what_it_is_about() {
    assert_eq!(names("displ")[0], "Display");
    assert_eq!(names("wallpaper"), ["Background"]);
    assert_eq!(names("uninstall")[0], "Installed apps");
    assert_eq!(names("dark mode"), ["Colors"]);
    assert!(names("env").contains(&"Advanced system settings"));
    assert!(names("d").is_empty() && names("qqq").is_empty());
    assert!(names("de").len() <= MOST);
  }

  #[test]
  fn none_is_there_twice() {
    let places: HashSet<_> = ALL.iter().map(|(at, ..)| *at).collect();
    let named: HashSet<_> = ALL.iter().map(|(_, name, _)| *name).collect();
    assert_eq!((places.len(), named.len()), (ALL.len(), ALL.len()));
    let page = found("windows update")[0];
    assert!(is_page(&page.id) && page.id == "ms-settings:windowsupdate");
    let tool = found("device manager")[0];
    assert!(tool.id.ends_with(r"\System32\devmgmt.msc") && !is_page(&tool.id));
  }
}
