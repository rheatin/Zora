//! Pure-Rust LuCI `dispatcher.uc` real-IP patcher (`zorad realip-patch`).
//!
//! Replaces legacy `root/usr/libexec/zora-realip` (Lua + nixio). Makes LuCI's
//! login log record the forwarded client address when a trusted reverse proxy
//! (lucky, nginx, ...) sits in front of `uhttpd`, validated against active
//! `/proc/net/nf_conntrack` flows so untrusted headers cannot be spoofed.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Default OpenWrt LuCI ucode dispatcher path.
pub const DEFAULT_DISPATCHER_PATH: &str = "/usr/share/ucode/luci/dispatcher.uc";

/// Marker injected into patched `dispatcher.uc` files.
pub const MARKER: &str = "zora-realip: real client address";

const OLD_IMPORT: &str = "import { open, stat, glob, lsdir, unlink, basename } from 'fs';";
const NEW_IMPORT: &str =
    "import { open, stat, glob, lsdir, unlink, basename, readfile } from 'fs';";
const SESSION_SETUP_SIG: &str = "function session_setup(user, pass, path) {";
const REMOTE_ADDR_CALL: &str = "http.getenv(\"REMOTE_ADDR\") || \"?\"";
const CLIENT_LOG_CALL: &str = "client_log_addr()";
const SELF_CHECK_NEEDLE: &str = "readfile('/proc/net/nf_conntrack')";

const HELPERS: &str = r#"// zora-realip: real client address behind a trusted reverse proxy.
function addr_has_connection(ip, proxy, port) {
	try {
		let ct = readfile('/proc/net/nf_conntrack') || '';
		let want = length(ip);
		let pdst = proxy ? ('dst=' + proxy + ' ') : null;
		let pport = (port && length(port) > 0) ? ('dport=' + port + ' ') : null;

		for (let line in split(ct, '\n')) {
			let i = index(line, 'src=');

			if (i < 0)
				continue;

			let after = substr(line, i + 4, want + 1);

			if (substr(after, 0, want) != ip || substr(after, want, 1) != ' ')
				continue;

			if (pdst && index(line, pdst) < 0)
				continue;

			if (pport && index(line, pport) < 0)
				continue;

			return true;
		}
	}
	catch (e) { }

	return false;
}

function client_log_addr() {
	let addr = http.getenv('REMOTE_ADDR') || '?';

	if (addr == '?')
		return addr;

	try {
		let trusted = json(readfile('/etc/zora/trusted_proxies.json') || '{}');
		if (!trusted || !trusted[addr])
			return addr;

		let real = http.getenv('HTTP_X_HTTP_METHOD_OVERRIDE');
		if (!real) {
			let fwd = http.getenv('HTTP_X_FORWARDED_FOR') || http.getenv('HTTP_X_REAL_IP');
			if (fwd) {
				let parts = split(fwd, ',');
				real = parts[length(parts) - 1];
			}
		}

		real = real ? trim(real) : null;
		let port = http.getenv('SERVER_PORT') || '';
		if (real && match(real, /^[0-9a-fA-F:.]+$/)
			&& addr_has_connection(real, addr, port))
			return real;
	}
	catch (e) { }

	return addr;
}

function session_setup(user, pass, path) {"#;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Result of running [`patch_dispatcher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealIpPatchOutcome {
    /// Target already contains [`MARKER`] and no `.zora-orig` backup exists to re-apply from.
    AlreadyPatched,
    /// Target was atomically patched with the expected number of call sites rewritten.
    Patched { call_sites: usize },
}

/// Companion backup path (`<target>.zora-orig`) for a LuCI dispatcher file.
pub fn orig_path(target: &Path) -> PathBuf {
    let mut os = OsString::from(target.as_os_str());
    os.push(".zora-orig");
    PathBuf::from(os)
}

/// Returns `true` if `content` already contains the `zora-realip` patch marker.
pub fn is_patched(content: &str) -> bool {
    content.contains(MARKER)
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = OsString::from(path.as_os_str());
    tmp_os.push(format!(".{}.{seq}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_os);

    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.flush()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }

    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }

    Ok(())
}

/// Patch `target` (typically `/usr/share/ucode/luci/dispatcher.uc`) atomically so
/// LuCI records the conntrack-verified forwarded IP behind a trusted reverse proxy.
///
/// Semantics preserved 1:1 from legacy `zora-realip`:
/// - Unpatched target (fresh install or LuCI package upgrade): refreshes `<target>.zora-orig`
///   from the pristine target so upgrades are never downgraded.
/// - Already patched target with `.zora-orig`: re-applies cleanly from `.zora-orig`.
/// - Already patched target without `.zora-orig`: returns `Ok(RealIpPatchOutcome::AlreadyPatched)`.
/// - Validates import line, `session_setup` signature, exact 2 call sites, and self-check
///   before writing anything to `target`.
pub fn patch_dispatcher(target: &Path) -> Result<RealIpPatchOutcome, String> {
    let cur = fs::read_to_string(target).map_err(|_| "luci dispatcher not found".to_string())?;
    let orig = orig_path(target);

    let mut src = if !is_patched(&cur) {
        // Target is unpatched (fresh install or LuCI upgrade replaced it):
        // always refresh .zora-orig from the pristine file so upgrades aren't downgraded.
        write_atomic(&orig, &cur)
            .map_err(|e| format!("cannot write backup {}: {e}", orig.display()))?;
        cur
    } else {
        match fs::read_to_string(&orig) {
            Ok(backup) => backup,
            Err(_) => return Ok(RealIpPatchOutcome::AlreadyPatched),
        }
    };

    if src.contains(OLD_IMPORT) {
        src = src.replacen(OLD_IMPORT, NEW_IMPORT, 1);
    } else if !src.contains("basename, readfile") {
        return Err("unexpected dispatcher import line, leaving it alone".to_string());
    }

    if !src.contains(SESSION_SETUP_SIG) {
        return Err("session_setup not found, leaving it alone".to_string());
    }
    src = src.replacen(SESSION_SETUP_SIG, HELPERS, 1);

    let calls = src.matches(REMOTE_ADDR_CALL).count();
    if calls != 2 {
        return Err(format!("expected 2 call sites, found {calls}"));
    }
    src = src.replace(REMOTE_ADDR_CALL, CLIENT_LOG_CALL);

    if !src.contains(SELF_CHECK_NEEDLE) || !src.contains(MARKER) {
        return Err("self-check failed, not writing".to_string());
    }

    write_atomic(target, &src).map_err(|e| format!("cannot write dispatcher: {e}"))?;

    Ok(RealIpPatchOutcome::Patched { call_sites: calls })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "zora-realip-test-{}-{}-{seq}",
                tag,
                std::process::id()
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_dispatcher(extra_comment: &str) -> String {
        format!(
            "\
// {extra_comment}
import {{ open, stat, glob, lsdir, unlink, basename }} from 'fs';

function session_setup(user, pass, path) {{
\tlet peer1 = http.getenv(\"REMOTE_ADDR\") || \"?\";
\tlet peer2 = http.getenv(\"REMOTE_ADDR\") || \"?\";
\treturn [peer1, peer2];
}}
"
        )
    }

    #[test]
    fn test_realip_fresh_patch_and_orig_backup() {
        let dir = TempDirGuard::new("fresh");
        let target = dir.path().join("dispatcher.uc");
        let original = sample_dispatcher("luci-v1");
        fs::write(&target, &original).unwrap();

        let res = patch_dispatcher(&target).expect("fresh patch must succeed");
        assert_eq!(res, RealIpPatchOutcome::Patched { call_sites: 2 });

        let orig = orig_path(&target);
        assert_eq!(fs::read_to_string(&orig).unwrap(), original);

        let patched = fs::read_to_string(&target).unwrap();
        assert!(is_patched(&patched));
        assert!(patched.contains(NEW_IMPORT));
        assert!(patched.contains(SELF_CHECK_NEEDLE));
        assert_eq!(patched.matches(REMOTE_ADDR_CALL).count(), 0);
        // 1 helper definition (`function client_log_addr()`) + 2 rewritten call sites.
        assert_eq!(patched.matches(CLIENT_LOG_CALL).count(), 3);
    }

    #[test]
    fn test_realip_idempotent_with_and_without_orig() {
        let dir = TempDirGuard::new("idempotent");
        let target = dir.path().join("dispatcher.uc");
        fs::write(&target, sample_dispatcher("luci-v1")).unwrap();

        let first = patch_dispatcher(&target).unwrap();
        assert_eq!(first, RealIpPatchOutcome::Patched { call_sites: 2 });
        let after_first = fs::read_to_string(&target).unwrap();

        // Re-running with .zora-orig re-applies cleanly and produces identical output.
        let second = patch_dispatcher(&target).unwrap();
        assert_eq!(second, RealIpPatchOutcome::Patched { call_sites: 2 });
        assert_eq!(fs::read_to_string(&target).unwrap(), after_first);

        // Removing .zora-orig on an already-patched target yields AlreadyPatched without error.
        fs::remove_file(orig_path(&target)).unwrap();
        let third = patch_dispatcher(&target).unwrap();
        assert_eq!(third, RealIpPatchOutcome::AlreadyPatched);
        assert_eq!(fs::read_to_string(&target).unwrap(), after_first);
    }

    #[test]
    fn test_realip_upgrade_refreshes_stale_orig() {
        let dir = TempDirGuard::new("upgrade");
        let target = dir.path().join("dispatcher.uc");
        let v1 = sample_dispatcher("luci-v1");
        let v2 = sample_dispatcher("luci-v2-upgraded");

        fs::write(&target, &v1).unwrap();
        assert_eq!(
            patch_dispatcher(&target).unwrap(),
            RealIpPatchOutcome::Patched { call_sites: 2 }
        );
        assert_eq!(fs::read_to_string(orig_path(&target)).unwrap(), v1);

        // Simulate LuCI package upgrade overwriting dispatcher.uc with an unpatched v2 file.
        fs::write(&target, &v2).unwrap();
        assert_eq!(
            patch_dispatcher(&target).unwrap(),
            RealIpPatchOutcome::Patched { call_sites: 2 }
        );

        // .zora-orig MUST be refreshed to v2 and target MUST retain v2 code, not revert to v1.
        assert_eq!(fs::read_to_string(orig_path(&target)).unwrap(), v2);
        let patched_v2 = fs::read_to_string(&target).unwrap();
        assert!(patched_v2.contains("luci-v2-upgraded"));
        assert!(!patched_v2.contains("luci-v1"));
    }

    #[test]
    fn test_realip_accepts_existing_readfile_import() {
        let dir = TempDirGuard::new("readfile-import");
        let target = dir.path().join("dispatcher.uc");
        let content = sample_dispatcher("already-has-readfile").replace(OLD_IMPORT, NEW_IMPORT);
        fs::write(&target, content).unwrap();

        assert_eq!(
            patch_dispatcher(&target).unwrap(),
            RealIpPatchOutcome::Patched { call_sites: 2 }
        );
    }

    #[test]
    fn test_realip_rejects_missing_and_bad_inputs_without_clobbering() {
        let dir = TempDirGuard::new("bad");

        // Missing file
        let missing = dir.path().join("nonexistent.uc");
        assert!(patch_dispatcher(&missing)
            .unwrap_err()
            .contains("not found"));

        // Unexpected import line
        let bad_import = dir.path().join("bad_import.uc");
        let raw_import = "import { open } from 'fs';\nfunction session_setup(user, pass, path) {}\n";
        fs::write(&bad_import, raw_import).unwrap();
        assert!(patch_dispatcher(&bad_import)
            .unwrap_err()
            .contains("unexpected dispatcher import"));
        assert_eq!(fs::read_to_string(&bad_import).unwrap(), raw_import);

        // Missing session_setup
        let no_setup = dir.path().join("no_setup.uc");
        let raw_setup = format!("{OLD_IMPORT}\nfunction other() {{}}\n");
        fs::write(&no_setup, &raw_setup).unwrap();
        assert!(patch_dispatcher(&no_setup)
            .unwrap_err()
            .contains("session_setup not found"));
        assert_eq!(fs::read_to_string(&no_setup).unwrap(), raw_setup);

        // Wrong call-site counts (0, 1, 3)
        for count in [0usize, 1, 3] {
            let p = dir.path().join(format!("calls_{count}.uc"));
            let calls: String = (0..count)
                .map(|i| format!("\tlet p{i} = {REMOTE_ADDR_CALL};\n"))
                .collect();
            let raw = format!("{OLD_IMPORT}\n{SESSION_SETUP_SIG}\n{calls}}}\n");
            fs::write(&p, &raw).unwrap();
            let err = patch_dispatcher(&p).unwrap_err();
            assert!(
                err.contains(&format!("expected 2 call sites, found {count}")),
                "unexpected err for {count} calls: {err}"
            );
            assert_eq!(fs::read_to_string(&p).unwrap(), raw);
        }
    }
}
