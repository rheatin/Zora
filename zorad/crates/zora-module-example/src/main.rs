//! Minimal low-privilege L2 reference module binary (hardened runtime).
//!
//! Usage:
//!   zora-module-example --socket /run/user/1000/zora-module-example/module.sock
//!   zora-module-example --manifest
//!
//! The binary exposes only the synthetic `probe/ping/echo/status` actions and
//! never reads host proxy credentials, WireGuard keys, or privileged files.
//! It binds inside a private 0700/0750 directory with a restrictive umask,
//! verifies SO_PEERCRED where supported, and handles each connection in its own
//! thread so one slow client cannot starve others.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use zora_module::{
    peer_credentials_supported, set_socket_timeouts, verify_peer_credentials, ModuleContext,
    ZoraModule,
};
use zora_module_example::{example_manifest, serve_connection, ExampleModule, MODULE_ID};

fn usage() -> ! {
    eprintln!("usage: zora-module-example [--socket <path>] | [--manifest]");
    std::process::exit(2);
}

fn ensure_not_symlink(path: &Path, label: &str) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "{label} {} must not be a symlink",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("stat {label} {}: {e}", path.display())),
    }
}

fn prepare_private_socket_dir(socket: &Path) -> Result<PathBuf, String> {
    let parent = socket
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_not_symlink(parent, "socket parent")?;
    if let Some(grand) = parent.parent().filter(|p| !p.as_os_str().is_empty()) {
        ensure_not_symlink(grand, "socket grandparent")?;
    }
    let meta = match fs::symlink_metadata(parent) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("stat socket dir {}: {e}", parent.display())),
    };
    if let Some(meta) = meta {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(format!(
                "socket parent must be a real directory: {}",
                parent.display()
            ));
        }
        if meta.uid() != unsafe { libc::getuid() } {
            return Err(format!(
                "socket parent {} is owned by uid {}, expected current uid {}",
                parent.display(),
                meta.uid(),
                unsafe { libc::getuid() }
            ));
        }
        let mode = meta.permissions().mode() & 0o777;
        // Require private dir (0700/0750): owner rwx, no group/other write, no other bits.
        if mode & 0o027 != 0 || mode & 0o700 != 0o700 {
            return Err(format!(
                "socket parent {} has mode {:o}; expected private 0700/0750 directory",
                parent.display(),
                mode
            ));
        }
    } else {
        // Create missing parents with 0700 and explicit permissions.
        if let Some(grand) = parent.parent() {
            if !grand.as_os_str().is_empty() && grand != parent {
                ensure_not_symlink(grand, "socket grandparent")?;
                if !grand.exists() {
                    fs::create_dir_all(grand)
                        .map_err(|e| format!("create socket grandparent {}: {e}", grand.display()))?;
                }
            }
        }
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder
            .create(parent)
            .map_err(|e| format!("create socket dir {}: {e}", parent.display()))?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("chmod socket dir {}: {e}", parent.display()))?;
    }
    ensure_not_symlink(parent, "socket parent")?;
    Ok(parent.to_path_buf())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut socket: Option<PathBuf> = None;
    let mut print_manifest = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                let Some(path) = args.next() else { usage() };
                socket = Some(PathBuf::from(path));
            }
            "--manifest" => print_manifest = true,
            "-h" | "--help" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
    }
    if print_manifest {
        println!(
            "{}",
            serde_json::to_string_pretty(&example_manifest()).expect("manifest serializes")
        );
        return;
    }

    let default_dir = std::env::temp_dir().join(format!(
        "zora-module-example-{}",
        unsafe { libc::getuid() }
    ));
    let socket = socket.unwrap_or_else(|| default_dir.join("module.sock"));
    // Restrictive umask before creating the private directory and binding the socket.
    unsafe {
        libc::umask(0o077);
    }
    if let Err(e) = prepare_private_socket_dir(&socket) {
        eprintln!("{e}");
        std::process::exit(1);
    }
    if let Ok(meta) = fs::symlink_metadata(&socket) {
        if meta.file_type().is_socket() {
            let _ = fs::remove_file(&socket);
        } else {
            eprintln!("refusing to replace non-socket path {}", socket.display());
            std::process::exit(1);
        }
    }
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind {} failed: {e}", socket.display());
            std::process::exit(1);
        }
    };
    if let Err(e) = fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)) {
        eprintln!("chmod socket {} failed: {e}", socket.display());
        std::process::exit(1);
    }

    let mut module = ExampleModule::new();
    let ctx = ModuleContext::new(&socket, MODULE_ID);
    if let Err(e) = module.start(&ctx) {
        eprintln!("module start failed: {e}");
        std::process::exit(1);
    }
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let verify_creds = peer_credentials_supported();
    eprintln!("zora-module-example listening on {}", socket.display());
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let mut conn_module = module.clone();
                std::thread::spawn(move || {
                    if verify_creds {
                        if let Err(e) = verify_peer_credentials(&stream, Some(uid), Some(gid)) {
                            eprintln!("peer rejected: {e}");
                            return;
                        }
                    } else {
                        // Portable stub on macOS: called for parity but never fakes credentials.
                        let _ = verify_peer_credentials(&stream, None, None);
                    }
                    if let Err(e) = set_socket_timeouts(&stream, 2_000) {
                        eprintln!("set stream timeout failed: {e}");
                        return;
                    }
                    if let Err(e) = serve_connection(stream, &mut conn_module) {
                        eprintln!("connection error: {e}");
                    }
                });
            }
            Err(e) => eprintln!("accept error: {e}"),
        }
    }
}
