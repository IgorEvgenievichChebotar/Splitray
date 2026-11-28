use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    /// Value for an Xray rule: process name (chrome.exe) or a full path.
    pub key: String,
    pub path: String,
}

pub fn spawn_scan(slot: Arc<Mutex<Option<Vec<AppEntry>>>>) {
    std::thread::spawn(move || {
        let list = scan();
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(list);
        }
    });
}

pub fn scan() -> Vec<AppEntry> {
    let mut map: BTreeMap<String, AppEntry> = BTreeMap::new();

    for dir in start_menu_dirs() {
        scan_lnk_dir(&dir, &mut map);
    }
    scan_registry(&mut map);
    scan_msix(&mut map);
    scan_processes(&mut map);

    let mut apps: Vec<AppEntry> = map.into_values().collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn start_menu_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = std::env::var_os("ProgramData") {
        dirs.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(p) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    dirs
}

fn scan_lnk_dir(dir: &Path, map: &mut BTreeMap<String, AppEntry>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_lnk_dir(&path, map);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            == Some(true);
        if !is_lnk {
            continue;
        }

        let Ok(link) = lnk::ShellLink::open(&path, lnk::encoding::WINDOWS_1251) else {
            continue;
        };
        let Some(target) = link.link_target() else {
            continue;
        };
        if !target.to_lowercase().ends_with(".exe") {
            continue;
        }

        let display = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        add(map, display, Path::new(&target));
    }
}

fn scan_registry(map: &mut BTreeMap<String, AppEntry>) {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let paths = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (root, path) in paths {
        let Ok(key) = RegKey::predef(root).open_subkey(path) else {
            continue;
        };
        for name in key.enum_keys().flatten() {
            let Ok(sub) = key.open_subkey(&name) else {
                continue;
            };
            let display: String = sub.get_value("DisplayName").unwrap_or_default();
            let icon: String = sub.get_value("DisplayIcon").unwrap_or_default();
            if let Some(exe) = exe_from_icon(&icon) {
                add(map, &display, Path::new(&exe));
            }
        }
    }
}

fn scan_processes(map: &mut BTreeMap<String, AppEntry>) {
    let Ok(mut sys) = sysinfo::System::new() else {
        return;
    };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    for process in sys.processes().values() {
        let Some(exe) = process.exe() else {
            continue;
        };
        let display = process.name().to_string_lossy().to_string();
        add(map, &display, exe);
    }
}

/// MSIX/Store apps (such as ChatGPT) are found in their manifests.
fn scan_msix(map: &mut BTreeMap<String, AppEntry>) {
    let root = Path::new(r"C:\Program Files\WindowsApps");
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path.join("AppxManifest.xml")) else {
            continue;
        };

        let package = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let display = match extract_tag(&text, "DisplayName") {
            Some(name) if !name.is_empty() && !name.starts_with("ms-resource:") => name,
            _ => {
                // Hide system UWP apps without a human-readable name.
                if package.starts_with("Microsoft.") {
                    continue;
                }
                package.split('_').next().unwrap_or(package).to_string()
            }
        };

        let Some(exe) = first_executable(&text) else {
            continue;
        };
        let exe_path = path.join(exe.replace('/', "\\"));
        add(map, &display, &exe_path);
    }
}

fn extract_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

fn first_executable(text: &str) -> Option<String> {
    let chunk = text.split("<Application ").nth(1)?;
    let attr = chunk.split("Executable=\"").nth(1)?;
    let end = attr.find('"')?;
    Some(attr[..end].to_string())
}

fn add(map: &mut BTreeMap<String, AppEntry>, display: &str, exe: &Path) {
    let Some(file) = exe.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    if file.is_empty() || ignored(file) || is_system_path(exe) {
        return;
    }

    let key = file.to_lowercase();
    let name = display.trim();
    let name = if name.is_empty() {
        file.to_string()
    } else {
        name.to_string()
    };

    match map.get_mut(&key) {
        Some(existing) => {
            // If a human-readable name arrives instead of the exe name, replace it.
            if existing.name.eq_ignore_ascii_case(file) && !name.eq_ignore_ascii_case(file) {
                existing.name = name;
            }
        }
        None => {
            map.insert(
                key,
                AppEntry {
                    name,
                    key: file.to_string(),
                    path: exe.display().to_string(),
                },
            );
        }
    }
}

fn ignored(file: &str) -> bool {
    let f = file.to_lowercase();
    if f == "xray.exe" || f == "splitray.exe" {
        return true;
    }
    const BAD: &[&str] = &[
        "unins",
        "installer",
        "setup",
        "updater",
        "update",
        "service",
        "svc",
        "crashpad",
        "maintenancetool",
        "errorreport",
        "report",
        "helper",
    ];
    BAD.iter().any(|word| f.contains(word))
}

fn is_system_path(path: &Path) -> bool {
    let s = path.to_string_lossy().to_lowercase();
    s.starts_with(r"c:\windows\")
        || s.contains(r"\package cache\")
        || s.contains(r"\windows defender\")
}

fn exe_from_icon(icon: &str) -> Option<String> {
    let s = icon.trim();
    if s.is_empty() {
        return None;
    }

    let path = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(index) = s.rfind(',') {
        let tail = s[index + 1..].trim();
        if tail.parse::<i32>().is_ok() {
            &s[..index]
        } else {
            s
        }
    } else {
        s
    };

    if path.to_lowercase().ends_with(".exe") {
        Some(path.to_string())
    } else {
        None
    }
}
