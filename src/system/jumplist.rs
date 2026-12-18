//! Windows Taskbar Jump List (`ICustomDestinationList`) + Single-Instance Command Forwarding.
//!
//! Registers right-click "Tasks" on the SnagShot taskbar icon (Capture Region, Capture Fullscreen,
//! Record Video Region, Record Video Screen, Open Image Editor, Open Library) and forwards
//! CLI commands from Jump List launches to an already-running SnagShot instance.

use crate::system::SystemAction;
use directories::ProjectDirs;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

fn port_file_path() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("com", "SnagShot", "SnagShot") {
        let dir = proj.data_local_dir();
        let _ = fs::create_dir_all(dir);
        dir.join("ipc.port")
    } else {
        PathBuf::from("snagshot_ipc.port")
    }
}

/// Parse a Jump List CLI flag (e.g. `--capture-region`) into a `SystemAction`.
pub fn parse_cli_action() -> Option<SystemAction> {
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--capture-region" => return Some(SystemAction::CaptureRegion),
            "--capture-fullscreen" => return Some(SystemAction::CaptureFullscreen),
            "--record-region" => return Some(SystemAction::RecordRegion),
            "--record-screen" => return Some(SystemAction::RecordScreen),
            "--editor" => return Some(SystemAction::ShowEditor),
            "--library" => return Some(SystemAction::ShowLibrary),
            _ => {}
        }
    }
    None
}

fn action_to_wire(act: SystemAction) -> &'static str {
    match act {
        SystemAction::CaptureRegion => "capture-region",
        SystemAction::CaptureFullscreen => "capture-fullscreen",
        SystemAction::CaptureDelayed3s => "capture-delayed",
        SystemAction::RecordRegion => "record-region",
        SystemAction::RecordScreen => "record-screen",
        SystemAction::ShowEditor => "editor",
        SystemAction::ShowLibrary => "library",
        SystemAction::Quit => "quit",
    }
}

fn wire_to_action(s: &str) -> Option<SystemAction> {
    match s.trim() {
        "capture-region" => Some(SystemAction::CaptureRegion),
        "capture-fullscreen" => Some(SystemAction::CaptureFullscreen),
        "capture-delayed" => Some(SystemAction::CaptureDelayed3s),
        "record-region" => Some(SystemAction::RecordRegion),
        "record-screen" => Some(SystemAction::RecordScreen),
        "editor" => Some(SystemAction::ShowEditor),
        "library" => Some(SystemAction::ShowLibrary),
        "quit" => Some(SystemAction::Quit),
        _ => None,
    }
}

/// Attempt to forward `action` to an already-running SnagShot instance.
/// Returns `true` if another instance received and acknowledged the command.
pub fn try_forward_to_running_instance(action: SystemAction) -> bool {
    let Ok(port_str) = fs::read_to_string(port_file_path()) else {
        return false;
    };
    let Ok(port) = port_str.trim().parse::<u16>() else {
        return false;
    };
    let addr = format!("127.0.0.1:{port}");
    if let Ok(mut stream) = TcpStream::connect_timeout(
        &addr.parse().unwrap(),
        Duration::from_millis(300),
    ) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        let msg = format!("{}\n", action_to_wire(action));
        if stream.write_all(msg.as_bytes()).is_ok() {
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
            let mut ack = [0u8; 2];
            let _ = stream.read(&mut ack);
            return true;
        }
    }
    false
}

/// Start a lightweight localhost IPC listener so Jump List tasks forward cleanly into this instance.
pub fn start_ipc_listener(ctx: Option<egui::Context>) -> Receiver<SystemAction> {
    let (tx, rx) = mpsc::channel();
    if let Ok(listener) = TcpListener::bind("127.0.0.1:0") {
        if let Ok(local) = listener.local_addr() {
            let _ = fs::write(port_file_path(), local.port().to_string());
        }
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut s = stream;
                let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
                let mut line = String::new();
                let read_ok = {
                    let mut reader = BufReader::new(&mut s);
                    reader.read_line(&mut line).is_ok()
                };
                if read_ok {
                    if let Some(act) = wire_to_action(&line) {
                        let _ = tx.send(act);
                        let _ = s.write_all(b"OK");
                        let _ = s.flush();
                        // Wake a minimized window immediately for UI actions so eframe's update() runs
                        if matches!(
                            act,
                            SystemAction::ShowEditor
                                | SystemAction::ShowLibrary
                                | SystemAction::RecordScreen
                        ) {
                            crate::system::restore_snagshot_window();
                        }
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }
                }
            }
        });
    }
    rx
}

/// Register the native Windows Taskbar Jump List ("Tasks" right-click menu on the taskbar icon).
#[cfg(windows)]
pub fn register_taskbar_jump_list() {
    use windows::core::{Interface, HSTRING, PROPVARIANT};
    use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
    };

    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };
    let exe_str = exe_path.to_string_lossy().into_owned();

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let Ok(dest_list): windows::core::Result<ICustomDestinationList> =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };

        let mut min_slots = 0u32;
        if dest_list.BeginList::<IObjectArray>(&mut min_slots).is_err() {
            return;
        }

        let Ok(collection): windows::core::Result<IObjectCollection> =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };

        let tasks = [
            ("Capture Region", "--capture-region", "Capture a screen region"),
            ("Capture Fullscreen", "--capture-fullscreen", "Capture the full screen"),
            ("Record Video Region", "--record-region", "Record a video of a screen region"),
            ("Record Video Screen", "--record-screen", "Record a full-screen video"),
            ("Open Image Editor", "--editor", "Open SnagShot Image Editor"),
            ("Open Library", "--library", "Browse captured images and videos"),
        ];

        for (title, args, desc) in tasks {
            if let Ok(link) =
                CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)
            {
                let _ = link.SetPath(&HSTRING::from(exe_str.as_str()));
                let _ = link.SetArguments(&HSTRING::from(args));
                let _ = link.SetDescription(&HSTRING::from(desc));
                let _ = link.SetIconLocation(&HSTRING::from(exe_str.as_str()), 0);

                if let Ok(prop_store) = link.cast::<IPropertyStore>() {
                    let pv = PROPVARIANT::from(title);
                    let _ = prop_store.SetValue(&PKEY_Title, &pv);
                    let _ = prop_store.Commit();
                }

                let _ = collection.AddObject(&link);
            }
        }

        if let Ok(obj_array) = collection.cast::<IObjectArray>() {
            if dest_list.AddUserTasks(&obj_array).is_ok() {
                let _ = dest_list.CommitList();
            }
        }
    }
}

#[cfg(not(windows))]
pub fn register_taskbar_jump_list() {}
