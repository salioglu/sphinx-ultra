//! The files of other projects that sphinx-ultra embeds: Sphinx 9.1.0's
//! `basic` theme and its stemmer scripts, alabaster 1.0.0, and three Pygments
//! stylesheets with the list of Pygments' style names.
//!
//! Every file lives under `vendor/` verbatim (`tools/vendor_theme_files.py`
//! copies them from the locked core profile, `tools/gen_pygments_styles.py`
//! generates the stylesheets), and `vendor/PROVENANCE.json` records the source
//! and SHA-256 of each; the tests below hold [`FILES`] to that record and to
//! the HTML oracle's blobs. Paths are below `vendor/`, with `/`.

/// One embedded file: its path below `vendor/` and its bytes.
pub(crate) struct VendoredFile {
    pub(crate) path: &'static str,
    pub(crate) bytes: &'static [u8],
}

/// Every file under `vendor/` except `PROVENANCE.json` and `LICENSES/`, sorted
/// by path: 42 entries. Kept by hand in step with `vendor/PROVENANCE.json`
/// (`vendored_files_match_provenance`).
pub(crate) static FILES: &[VendoredFile] = &[
    VendoredFile {
        path: "alabaster-1.0.0/about.html",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/about.html"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/donate.html",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/donate.html"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/layout.html",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/layout.html"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/navigation.html",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/navigation.html"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/relations.html",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/relations.html"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/static/alabaster.css_t",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/static/alabaster.css_t"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/static/custom.css",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/static/custom.css"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/static/github-banner.svg",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/static/github-banner.svg"),
    },
    VendoredFile {
        path: "alabaster-1.0.0/theme.conf",
        bytes: include_bytes!("../vendor/alabaster-1.0.0/theme.conf"),
    },
    VendoredFile {
        path: "pygments-2.21.0/styles/alabaster.css",
        bytes: include_bytes!("../vendor/pygments-2.21.0/styles/alabaster.css"),
    },
    VendoredFile {
        path: "pygments-2.21.0/styles/none.css",
        bytes: include_bytes!("../vendor/pygments-2.21.0/styles/none.css"),
    },
    VendoredFile {
        path: "pygments-2.21.0/styles/sphinx.css",
        bytes: include_bytes!("../vendor/pygments-2.21.0/styles/sphinx.css"),
    },
    VendoredFile {
        path: "pygments-2.21.0/styles/style_names.txt",
        bytes: include_bytes!("../vendor/pygments-2.21.0/styles/style_names.txt"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/search/minified-js/base-stemmer.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/search/minified-js/base-stemmer.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/search/minified-js/english-stemmer.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/search/minified-js/english-stemmer.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/search/non-minified-js/base-stemmer.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/search/non-minified-js/base-stemmer.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/search/non-minified-js/english-stemmer.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/search/non-minified-js/english-stemmer.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/defindex.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/defindex.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/domainindex.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/domainindex.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/genindex-single.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/genindex-single.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/genindex-split.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/genindex-split.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/genindex.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/genindex.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/globaltoc.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/globaltoc.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/layout.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/layout.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/localtoc.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/localtoc.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/opensearch.xml",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/opensearch.xml"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/page.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/page.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/relations.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/relations.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/search.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/search.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/searchbox.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/searchbox.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/searchfield.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/searchfield.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/sourcelink.html",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/sourcelink.html"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/basic.css.jinja",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/basic.css.jinja"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/doctools.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/doctools.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja",
        bytes: include_bytes!(
            "../vendor/sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja"
        ),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/file.png",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/file.png"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/language_data.js.jinja",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/language_data.js.jinja"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/minus.png",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/minus.png"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/plus.png",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/plus.png"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/searchtools.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/searchtools.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/static/sphinx_highlight.js",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/static/sphinx_highlight.js"),
    },
    VendoredFile {
        path: "sphinx-9.1.0/themes/basic/theme.toml",
        bytes: include_bytes!("../vendor/sphinx-9.1.0/themes/basic/theme.toml"),
    },
];

/// The bytes of the file at `path` below `vendor/`.
pub(crate) fn get(path: &str) -> Option<&'static [u8]> {
    FILES
        .binary_search_by(|file| file.path.cmp(path))
        .ok()
        .map(|index| FILES[index].bytes)
}

/// The file at `path` below `vendor/` as text, `None` when it is absent or is
/// not UTF-8.
pub(crate) fn text(path: &str) -> Option<&'static str> {
    get(path).and_then(|bytes| std::str::from_utf8(bytes).ok())
}

/// The contiguous run of [`FILES`] whose paths start with `prefix`.
pub(crate) fn under(prefix: &str) -> impl Iterator<Item = &'static VendoredFile> {
    let start = FILES.partition_point(|file| file.path < prefix);
    let len = FILES[start..].partition_point(|file| file.path.starts_with(prefix));
    FILES[start..start + len].iter()
}

/// The 50 names of `pygments.styles.STYLE_MAP`, sorted (`style_names.txt`).
pub(crate) fn pygments_style_names() -> impl Iterator<Item = &'static str> {
    text("pygments-2.21.0/styles/style_names.txt")
        .into_iter()
        .flat_map(str::lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The HTML oracle's blob of this SHA-256, read at run time.
    fn oracle_blob(sha256: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("html_oracle")
            .join("core")
            .join("blobs")
            .join(sha256)
    }

    fn assert_equals_blob(path: &str, sha256: &str) {
        let bytes = get(path).unwrap_or_else(|| panic!("{path} is not embedded"));
        assert_eq!(sha256_hex(bytes), sha256, "{path}");
        let blob = oracle_blob(sha256);
        let held = std::fs::read(&blob)
            .unwrap_or_else(|err| panic!("{path}: blob {} unreadable: {err}", blob.display()));
        assert!(held == bytes, "{path}: blob {} differs", blob.display());
    }

    #[test]
    fn vendored_files_match_provenance() {
        let provenance: serde_json::Value =
            serde_json::from_str(include_str!("../vendor/PROVENANCE.json"))
                .expect("PROVENANCE.json parses");
        let entries = provenance["files"].as_array().expect("files is a list");
        assert_eq!(entries.len(), 42);
        assert_eq!(FILES.len(), 42);
        for pair in FILES.windows(2) {
            assert!(
                pair[0].path.as_bytes() < pair[1].path.as_bytes(),
                "{} is not before {}",
                pair[0].path,
                pair[1].path
            );
        }
        assert_eq!(FILES[0].path, "alabaster-1.0.0/about.html");
        assert_eq!(FILES[41].path, "sphinx-9.1.0/themes/basic/theme.toml");
        let mut total = 0;
        for (file, entry) in FILES.iter().zip(entries) {
            assert_eq!(Some(file.path), entry["path"].as_str());
            assert_eq!(
                Some(file.bytes.len() as u64),
                entry["size"].as_u64(),
                "{}",
                file.path
            );
            assert_eq!(
                Some(sha256_hex(file.bytes).as_str()),
                entry["sha256"].as_str(),
                "{}",
                file.path
            );
            total += file.bytes.len();
        }
        assert_eq!(total, 161_220);

        // The licence texts are in the package but not in the binary.
        let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor");
        let licenses = provenance["licenses"]
            .as_array()
            .expect("licenses is a list");
        assert_eq!(licenses.len(), 15);
        for entry in licenses {
            let path = entry["path"].as_str().expect("path is a string");
            let name = path.strip_prefix("LICENSES/").expect(path);
            let bytes = std::fs::read(vendor.join("LICENSES").join(name))
                .unwrap_or_else(|err| panic!("{path}: {err}"));
            assert_eq!(Some(bytes.len() as u64), entry["size"].as_u64(), "{path}");
            assert_eq!(
                Some(sha256_hex(&bytes).as_str()),
                entry["sha256"].as_str(),
                "{path}"
            );
        }
    }

    #[test]
    fn verbatim_static_files_equal_oracle_blobs() {
        // [ORA §4.5]: each file Sphinx copies into `_static/` unchanged is one
        // of the oracle's blobs (scratch/plan5b1/probes/ground_vendor_probe.out).
        for (path, sha256) in [
            (
                "sphinx-9.1.0/themes/basic/static/doctools.js",
                "6b2524c2723cc6e06cbf056e0b2861d50ba8fdd082ece13378bfb45d7a090528",
            ),
            (
                "sphinx-9.1.0/themes/basic/static/sphinx_highlight.js",
                "c551409f6bae30d602d5b47676696803554e7ceaa458c1c6eb8367b9d2c4dd31",
            ),
            (
                "sphinx-9.1.0/themes/basic/static/searchtools.js",
                "954625d140412a9d3d954d67e2e3aec8f8bd18018cf7600b894298fb157c7780",
            ),
            (
                "sphinx-9.1.0/themes/basic/static/file.png",
                "5c4bc9a16aebf38c4b950f59b8e501ca36495328cb9eb622218bce9064a35e3e",
            ),
            (
                "sphinx-9.1.0/themes/basic/static/minus.png",
                "47e7fc50db3699f1ca41ce9a2ffa202c00c5d1d5180c55f62ba859b1bd6cc008",
            ),
            (
                "sphinx-9.1.0/themes/basic/static/plus.png",
                "54115199b96a130cba02147c47c0deb43dcc9b9f08b5162bba8642b34980ac63",
            ),
            (
                "alabaster-1.0.0/static/custom.css",
                "39f23a6561786e3cb4e33e4a96562a1305a8b74c0d45dc215a64018692cd5d4c",
            ),
            (
                "alabaster-1.0.0/static/github-banner.svg",
                "7834068974440bad0e0072f976326db63daf40eaae4a7f61cd6ad27dcf25f3a5",
            ),
            (
                "sphinx-9.1.0/search/non-minified-js/base-stemmer.js",
                "eb67bedbfa264bd8a2201ebe07c861abbcbc56d7eaa28c53ff8b84f65ccd450f",
            ),
            (
                "sphinx-9.1.0/search/non-minified-js/english-stemmer.js",
                "1f995807fde5a820390fb9046e4813a7eb8f20a4684650f14fbdeb4c2ad7ffc5",
            ),
        ] {
            assert_equals_blob(path, sha256);
        }
    }

    #[test]
    fn generated_stylesheets_equal_oracle_blobs() {
        // What Sphinx writes to `_static/pygments.css` for each style
        // (scratch/t5/step2_styles.out); no stylesheet ends in a newline.
        for (path, size, sha256) in [
            (
                "pygments-2.21.0/styles/alabaster.css",
                5_263,
                "a42214812c4dcad4030f3aff4dededf30929b5a2158e365dcb6fef0755958b86",
            ),
            (
                "pygments-2.21.0/styles/sphinx.css",
                4_908,
                "3f26679d6c625ecb67c3417ad03afa66a3ff86a5201a34f9a07fb266fe1ce7fd",
            ),
            (
                "pygments-2.21.0/styles/none.css",
                533,
                "2ffd83f343f76ded65a0d16657d4d2f2075f6b8da42b76bad0b6cd2061a9d977",
            ),
        ] {
            let bytes = get(path).unwrap_or_else(|| panic!("{path} is not embedded"));
            assert_eq!(bytes.len(), size, "{path}");
            assert!(!bytes.ends_with(b"\n"), "{path}");
            assert_equals_blob(path, sha256);
        }
        let mut crc = flate2::Crc::new();
        crc.update(get("pygments-2.21.0/styles/alabaster.css").unwrap());
        assert_eq!(format!("{:08x}", crc.sum()), "5ecbeea2");
    }

    #[test]
    fn pygments_style_names_are_pygments() {
        let names: Vec<&str> = pygments_style_names().collect();
        assert_eq!(names.len(), 50);
        for pair in names.windows(2) {
            assert!(pair[0] < pair[1], "{} is not before {}", pair[0], pair[1]);
        }
        assert_eq!(names.first(), Some(&"abap"));
        assert_eq!(names.last(), Some(&"zenburn"));
        assert!(names.contains(&"monokai"));
        for absent in ["nosuchstyle", "sphinx", "none"] {
            assert!(!names.contains(&absent), "{absent}");
        }
    }

    #[test]
    fn lookups() {
        assert_eq!(
            get("sphinx-9.1.0/themes/basic/layout.html").map(<[u8]>::len),
            Some(7_398)
        );
        assert_eq!(get("nope"), None);
        assert!(text("sphinx-9.1.0/themes/basic/theme.toml").is_some());
        assert_eq!(text("sphinx-9.1.0/themes/basic/static/file.png"), None);
        assert_eq!(under("alabaster-1.0.0").count(), 9);
        assert_eq!(under("sphinx-9.1.0/themes/basic").count(), 25);
        assert_eq!(under("sphinx-9.1.0/themes/basic/static/").count(), 9);
        assert_eq!(under("nope").count(), 0);
    }
}
