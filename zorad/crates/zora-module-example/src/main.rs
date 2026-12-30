//! Minimal low-privilege L2 reference module binary.
//!
//! Usage:
//!   zora-module-example --socket /tmp/zora-example.sock
//!   zora-module-example --manifest
//!
//! The binary exposes only the synthetic `probe/ping/echo/status` actions and
//! never reads host proxy credentials, WireGuard keys, or privileged files.

use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use zora_module::{ModuleContext, ZoraModule};
use zora_module_example::{example_manifest, serve_connection, ExampleModule, MODULE_ID};

fn usage() -> ! {
    eprintln!("usage: zora-module-example [--socket <path>] | [--manifest]");
    std::process::exit(2);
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

    let socket = socket.unwrap_or_else(|| PathBuf::from("/tmp/zora-module-example.sock"));
    if let Ok(meta) = std::fs::symlink_metadata(&socket) {
        if meta.file_type().is_socket() {
            let _ = std::fs::remove_file(&socket);
        } else {
            eprintln!(
                "refusing to replace non-socket path {}",
                socket.display()
            );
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
    let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o660));

    let mut module = ExampleModule::new();
    let ctx = ModuleContext::new(&socket, MODULE_ID);
    if let Err(e) = module.start(&ctx) {
        eprintln!("module start failed: {e}");
        std::process::exit(1);
    }
    eprintln!("zora-module-example listening on {}", socket.display());
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                if let Err(e) = serve_connection(stream, &mut module) {
                    eprintln!("connection error: {e}");
                }
            }
            Err(e) => eprintln!("accept error: {e}"),
        }
    }
}
