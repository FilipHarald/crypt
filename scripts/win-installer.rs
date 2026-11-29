//! A per-user installer for Inbox's portable Windows build. scripts/bundle-win.ps1 compiles it
//! with rustc into setup.exe, the portable zip embedded, and it needs no administrator: the
//! program goes under %LOCALAPPDATA%\Programs\Inbox and every registry key it writes is under
//! HKCU. It never touches the person's mail in %APPDATA%\ly.anoma.inbox or logs in
//! %LOCALAPPDATA%\ly.anoma.inbox.
//!
//!   setup.exe [--install-dir DIR] [--reg-root HKCU-SUBKEY] [--no-start-menu]
//!   setup.exe --uninstall [--install-dir DIR] [--reg-root HKCU-SUBKEY] [--no-start-menu]
//!   setup.exe --help
//!
//! --reg-root Software\Inbox-test puts every key under HKCU\Software\Inbox-test, so a test never
//! touches the real ones.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
};

const APP_ID: &str = env!("INBOX_APP_ID");
const VERSION: &str = env!("INBOX_VERSION");
const PAYLOAD: &[u8] = include_bytes!(env!("INBOX_PAYLOAD_ZIP"));
const NAME: &str = "Inbox";
const USAGE: &str = "usage: setup.exe [--install-dir DIR] [--reg-root HKCU-SUBKEY] [--no-start-menu]
       setup.exe --uninstall [--install-dir DIR] [--reg-root HKCU-SUBKEY] [--no-start-menu]
       setup.exe --help";

type Result<T> = std::result::Result<T, String>;

struct Options {
    uninstall: bool,
    install_dir: Option<PathBuf>,
    reg_root: String,
    start_menu: bool,
}

fn main() -> ExitCode {
    let options = match parse() {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => return failed(&error),
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => failed(&error),
    }
}

fn failed(error: &str) -> ExitCode {
    eprintln!("setup: {error}");
    ExitCode::FAILURE
}

fn parse() -> Result<Option<Options>> {
    let mut options = Options { uninstall: false, install_dir: None, reg_root: "Software".to_owned(), start_menu: true };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--uninstall" => options.uninstall = true,
            "--no-start-menu" => options.start_menu = false,
            "--install-dir" => {
                let value = args.next().ok_or_else(|| usage("--install-dir needs a folder"))?;
                options.install_dir = Some(PathBuf::from(value));
            }
            "--reg-root" => {
                let value = args.next().ok_or_else(|| usage("--reg-root needs a subkey"))?;
                let value = value.trim_matches('\\');
                if value.is_empty() {
                    return Err(usage("--reg-root needs a subkey"));
                }
                options.reg_root = value.to_owned();
            }
            _ => return Err(usage(&format!("unknown option {arg:?}"))),
        }
    }
    Ok(Some(options))
}

fn usage(error: &str) -> String {
    format!("{error}\n{USAGE}")
}

fn run(options: &Options) -> Result<()> {
    if options.uninstall { uninstall(options) } else { install(options) }
}

fn install(options: &Options) -> Result<()> {
    let dir = install_dir(options)?;
    let zip = env::temp_dir().join(format!("inbox-setup-{}.zip", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    fs::write(&zip, PAYLOAD).map_err(|e| format!("cannot write {}: {e}", zip.display()))?;
    let unpacked = unpack(&zip, &dir);
    let _ = fs::remove_file(&zip);
    unpacked?;
    let setup = env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let uninstaller = dir.join("uninstall.exe");
    fs::copy(&setup, &uninstaller)
        .map_err(|e| format!("cannot copy {} to {}: {e}", setup.display(), uninstaller.display()))?;
    write_registry(&dir, &options.reg_root)?;
    if options.start_menu {
        create_shortcut(&dir)?;
    }
    println!("Inbox {VERSION} is installed in {}.", dir.display());
    println!("No administrator was needed.");
    Ok(())
}

fn uninstall(options: &Options) -> Result<()> {
    let setup = env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let dir = match &options.install_dir {
        Some(dir) => dir.clone(),
        None => setup.parent().ok_or_else(|| format!("{} has no folder", setup.display()))?.to_path_buf(),
    };
    remove_registry(&options.reg_root);
    if options.start_menu {
        remove_file(&start_menu_shortcut()?)?;
    }
    for name in ["inbox.exe", "inboxctl.exe", "Inbox.ico", "README.txt"] {
        remove_file(&dir.join(name))?;
    }
    if setup.parent().is_some_and(|parent| same_dir(parent, &dir)) {
        schedule_removal(&setup, &dir)?;
        println!("The uninstaller will remove itself and {} when it exits.", dir.display());
    } else {
        remove_file(&dir.join("uninstall.exe"))?;
        let _ = fs::remove_dir(&dir);
    }
    println!("Your mail in {} was left untouched.", data_dir("APPDATA"));
    println!("Your logs in {} were left untouched.", data_dir("LOCALAPPDATA"));
    Ok(())
}

fn install_dir(options: &Options) -> Result<PathBuf> {
    match &options.install_dir {
        Some(dir) => Ok(dir.clone()),
        None => Ok(local_app_data()?.join("Programs").join(NAME)),
    }
}

fn local_app_data() -> Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA is not set".to_owned())
}

fn roaming_app_data() -> Result<PathBuf> {
    env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "APPDATA is not set".to_owned())
}

/// A child command that makes no console window of its own: a flash from reg.exe or tar.exe
/// would look like a fault.
fn quiet(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}

fn unpack(zip: &Path, dir: &Path) -> Result<()> {
    let output = quiet("tar.exe")
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(dir)
        .output()
        .map_err(|e| format!("cannot run tar.exe: {e} (Windows 10 1803 or later has it)"))?;
    if !output.status.success() {
        return Err(format!("tar.exe could not unpack {}: {}", zip.display(), message(&output)));
    }
    Ok(())
}

fn message(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if stderr.is_empty() { format!("{}", output.status) } else { format!("{}: {stderr}", output.status) }
}

fn key(root: &str, path: &str) -> String {
    format!("HKCU\\{root}\\{path}")
}

fn reg_add(key: &str, name: Option<&str>, value: &str) -> Result<()> {
    let mut args = vec!["add", key];
    match name {
        Some(name) => args.extend(["/v", name]),
        None => args.push("/ve"),
    }
    args.extend(["/t", "REG_SZ", "/d", value, "/f"]);
    reg(&args)
}

fn reg_add_dword(key: &str, name: &str, value: u32) -> Result<()> {
    let value = value.to_string();
    reg(&["add", key, "/v", name, "/t", "REG_DWORD", "/d", value.as_str(), "/f"])
}

fn reg(args: &[&str]) -> Result<()> {
    let output = quiet("reg.exe").args(args).output().map_err(|e| format!("cannot run reg.exe: {e}"))?;
    if !output.status.success() {
        return Err(format!("reg.exe {} {} failed: {}", args[0], args[1], message(&output)));
    }
    Ok(())
}

fn reg_delete_key(key: &str) {
    let _ = quiet("reg.exe").args(["delete", key, "/f"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn reg_delete_value(key: &str, name: &str) {
    let _ = quiet("reg.exe")
        .args(["delete", key, "/v", name, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn write_registry(dir: &Path, root: &str) -> Result<()> {
    let dir = dir.to_string_lossy();
    let icon = format!("{dir}\\Inbox.ico");
    let exe = format!("{dir}\\inbox.exe");
    let open = format!("\"{exe}\" \"%1\"");

    let app = key(root, &format!("Classes\\AppUserModelId\\{APP_ID}"));
    reg_add(&app, Some("DisplayName"), NAME)?;
    reg_add(&app, Some("IconUri"), &icon)?;

    for (path, title) in [("Classes\\inbox", "URL:Inbox"), ("Classes\\Inbox.Mailto", "Inbox Email Link")] {
        let key = key(root, path);
        reg_add(&key, None, title)?;
        reg_add(&key, Some("URL Protocol"), "")?;
        reg_add(&key, Some("DefaultIcon"), &icon)?;
        reg_add(&format!("{key}\\shell\\open\\command"), None, &open)?;
    }

    let capabilities = key(root, "Inbox\\Capabilities");
    reg_add(&capabilities, Some("ApplicationName"), NAME)?;
    reg_add(&capabilities, Some("ApplicationDescription"), "Inbox desktop email client")?;
    reg_add(&format!("{capabilities}\\URLAssociations"), Some("mailto"), "Inbox.Mailto")?;

    let registered = key(root, "RegisteredApplications");
    reg_add(&registered, Some(NAME), &format!("{root}\\Inbox\\Capabilities"))?;

    let uninstall = key(root, &format!("Microsoft\\Windows\\CurrentVersion\\Uninstall\\{APP_ID}"));
    reg_add(&uninstall, Some("DisplayName"), NAME)?;
    reg_add(&uninstall, Some("DisplayVersion"), VERSION)?;
    reg_add(&uninstall, Some("Publisher"), "Anomaly")?;
    reg_add(&uninstall, Some("InstallLocation"), &dir)?;
    reg_add(&uninstall, Some("DisplayIcon"), &icon)?;
    let command = format!("\"{dir}\\uninstall.exe\" --uninstall --install-dir \"{dir}\" --reg-root \"{root}\"");
    reg_add(&uninstall, Some("UninstallString"), &command)?;
    reg_add_dword(&uninstall, "NoModify", 1)?;
    reg_add_dword(&uninstall, "NoRepair", 1)?;
    Ok(())
}

fn remove_registry(root: &str) {
    for path in [
        format!("Classes\\AppUserModelId\\{APP_ID}"),
        "Classes\\inbox".to_owned(),
        "Classes\\Inbox.Mailto".to_owned(),
        "Inbox\\Capabilities".to_owned(),
        format!("Microsoft\\Windows\\CurrentVersion\\Uninstall\\{APP_ID}"),
    ] {
        reg_delete_key(&key(root, &path));
    }
    reg_delete_value(&key(root, "RegisteredApplications"), NAME);
    reg_delete_value(&key(root, "Microsoft\\Windows\\CurrentVersion\\Run"), NAME);
}

fn start_menu_shortcut() -> Result<PathBuf> {
    Ok(roaming_app_data()?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Inbox.lnk"))
}

fn create_shortcut(dir: &Path) -> Result<()> {
    let link = start_menu_shortcut()?;
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
    }
    let script = format!(
        "$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $shortcut.TargetPath = {}; $shortcut.WorkingDirectory = {}; $shortcut.IconLocation = {}; $shortcut.Save()",
        ps_path(&link),
        ps_path(&dir.join("inbox.exe")),
        ps_path(dir),
        ps_path(&dir.join("Inbox.ico")),
    );
    let output = quiet("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .output()
        .map_err(|e| format!("cannot run powershell.exe: {e}"))?;
    if !output.status.success() {
        return Err(format!("could not make the Start Menu shortcut: {}", message(&output)));
    }
    Ok(())
}

fn ps_path(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

/// A command that waits for this process to exit, then removes it and the folder it leaves
/// empty. A running executable cannot delete itself.
fn schedule_removal(setup: &Path, dir: &Path) -> Result<()> {
    let script = format!(
        "Start-Sleep -Seconds 2; Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue; Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue",
        ps_path(setup),
        ps_path(dir),
    );
    quiet("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot schedule this uninstaller's removal: {e}"))?;
    Ok(())
}

fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot remove {}: {error}", path.display())),
    }
}

fn same_dir(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn data_dir(variable: &str) -> String {
    match env::var_os(variable).filter(|value| !value.is_empty()) {
        Some(base) => PathBuf::from(base).join(APP_ID).display().to_string(),
        None => format!("%{variable}%\\{APP_ID}"),
    }
}