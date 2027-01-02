//! The program that runs here. An update can replace its file while it runs.

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Where it is for everybody else. After an update, a newer one is there.
pub fn place() -> io::Result<PathBuf> {
    std::env::current_exe().map(|path| without_sign(&path))
}

/// For reading this very program, also after an update. Only this process may use the path.
pub fn file() -> io::Result<PathBuf> {
    if cfg!(target_os = "linux") {
        Ok(PathBuf::from("/proc/self/exe"))
    } else {
        std::env::current_exe()
    }
}

/// Linux says " (deleted)" behind the path when the file there is another one by now.
fn without_sign(path: &Path) -> PathBuf {
    let bytes = path.as_os_str().as_bytes();
    let bytes = bytes
        .strip_suffix(b" (deleted)")
        .filter(|_| cfg!(target_os = "linux") && !path.exists());
    bytes.map_or_else(
        || path.to_owned(),
        |bytes| PathBuf::from(OsStr::from_bytes(bytes)),
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_program_should_have_its_path() {
        let folder = std::env::temp_dir().join(format!("ade-own-program-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let named = folder.join("ade (deleted)");
        assert_eq!(without_sign(&named), folder.join("ade"));
        assert_eq!(without_sign(&folder.join("ade")), folder.join("ade"));
        // Somebody may call a program like that.
        std::fs::write(&named, "").unwrap();
        assert_eq!(without_sign(&named), named);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
