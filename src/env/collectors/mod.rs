//! Sphinx's environment collectors (`SP/sphinx/environment/collectors/`):
//! the `doctree-read` listeners that fold one read document into the build
//! environment, in the slot `DoctreeReadEvent` (880-030) gives them
//! ([`crate::transforms::run_merge_transforms`]).

pub mod downloads;
pub mod images;

use std::path::{Path, PathBuf};

/// `srcdir / path` (pathlib): a path relative to the source directory,
/// with `/` as its separator, joined onto it one component at a time, so
/// every separator is the platform's. An absolute path (on Windows one on
/// another drive or a UNC share, which `relfn2path` gives as the path
/// itself) is kept as it is, as pathlib keeps it, with the platform's
/// separators; joining its components would push a bare `D:` and give the
/// drive-relative `D:data\f.txt`.
fn in_srcdir(srcdir: &Path, path: &str) -> PathBuf {
    if Path::new(path).is_absolute() {
        return PathBuf::from(path.replace('/', std::path::MAIN_SEPARATOR_STR));
    }
    crate::utils::join_posix(srcdir, path)
}

/// `os.access(path, os.R_OK)`, as far as the build can tell: whether it
/// can open the file, or list the directory, at `path`. What is neither (a
/// named pipe, whose open waits for a writer, or a device) is not opened:
/// its permissions answer, whether they let anyone read it.
pub(crate) fn is_readable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(found) if found.is_dir() => std::fs::read_dir(path).is_ok(),
        Ok(found) if found.is_file() => std::fs::File::open(path).is_ok(),
        #[cfg(unix)]
        Ok(found) => std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o444 != 0,
        #[cfg(not(unix))]
        Ok(_) => true,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::in_srcdir;
    use std::path::{Path, MAIN_SEPARATOR};

    /// The common case: a srcdir-relative path joins one component at a
    /// time, so every separator is the platform's, as pathlib's `srcdir /
    /// path` spells it (empty components dropped, as pathlib drops them).
    #[test]
    fn a_relative_path_joins_onto_the_source_directory() {
        let srcdir = Path::new("src");
        let joined = |path: &str| in_srcdir(srcdir, path).to_string_lossy().into_owned();
        let sep = MAIN_SEPARATOR;
        assert_eq!(joined("f.txt"), format!("src{sep}f.txt"));
        assert_eq!(
            joined("sub/deep/f.txt"),
            format!("src{sep}sub{sep}deep{sep}f.txt")
        );
        assert_eq!(
            joined("../ext/f.txt"),
            format!("src{sep}..{sep}ext{sep}f.txt")
        );
        assert_eq!(joined("sub//f.txt"), format!("src{sep}sub{sep}f.txt"));
        assert_eq!(joined(""), "src");
    }

    /// `note_dependency` stores `self.srcdir / filename`, which "will do
    /// the right thing when *filename* is absolute too"
    /// (`SP/sphinx/environment/__init__.py:605-618`): pathlib keeps an
    /// absolute right-hand side as it is.
    #[cfg(unix)]
    #[test]
    fn an_absolute_path_is_kept_as_it_is() {
        assert_eq!(
            in_srcdir(Path::new("/src"), "/data/f.txt").as_os_str(),
            "/data/f.txt"
        );
    }

    /// A `:download:` target on another drive has no srcdir-relative
    /// spelling: `_relative_path` returns the path itself, `D:/data/f.txt`
    /// (`as_posix()`), and `srcdir / 'D:/data/f.txt'` is that path, which
    /// pathlib spells `D:\data\f.txt`. Pushing `D:` onto the srcdir would
    /// give the drive-relative `D:data\f.txt`. A UNC share is kept too.
    #[cfg(windows)]
    #[test]
    fn a_path_on_another_drive_is_kept_as_it_is() {
        let srcdir = Path::new(r"C:\docs\src");
        assert_eq!(
            in_srcdir(srcdir, "D:/data/f.txt").as_os_str(),
            r"D:\data\f.txt"
        );
        assert_eq!(
            in_srcdir(srcdir, "//server/share/f.txt").as_os_str(),
            r"\\server\share\f.txt"
        );
    }
}
