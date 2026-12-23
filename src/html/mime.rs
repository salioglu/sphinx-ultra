//! The media type of an image's URI, as far as the body writer asks for it:
//! `mimetypes.guess_type` of CPython 3.12.2 over its built-in table. Python
//! also reads the MIME files of the system it runs on, which this port does
//! not.

/// What docutils' `visit_image` tells apart
/// (`SP/docutils/writers/_html_base.py:1153-1217`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MimeClass {
    /// `video/mp4`, `video/webm`, `video/ogg`: docutils' `videotypes`.
    Video,
    /// `application/x-shockwave-flash`.
    Flash,
    /// `image/svg+xml`.
    Svg,
    /// Any other type, and none.
    Other,
}

/// The suffixes that name a compression, in this spelling only.
const ENCODINGS: [&str; 5] = [".gz", ".Z", ".bz2", ".xz", ".br"];

/// The class of `mimetypes.guess_type(uri)[0]`
/// (`Lib/mimetypes.py:103-162`). A query or a fragment is part of the name.
pub(crate) fn classify(uri: &str) -> MimeClass {
    let path = match uri.split_once(':') {
        Some((scheme, rest)) if !scheme.is_empty() && !scheme.contains('/') => {
            if scheme.eq_ignore_ascii_case("data") {
                return classify_data(rest);
            }
            rest
        }
        _ => uri,
    };
    let (base, mut extension) = splitext(path);
    if ENCODINGS.contains(&extension) {
        extension = splitext(base).1;
    } else if extension.eq_ignore_ascii_case(".svgz") {
        // `.svg.gz`. The table's other short forms (`.tgz`, `.tbz2`) stand
        // for archives.
        return MimeClass::Svg;
    }
    match extension.to_ascii_lowercase().as_str() {
        ".mp4" | ".webm" => MimeClass::Video,
        ".swf" => MimeClass::Flash,
        ".svg" => MimeClass::Svg,
        _ => MimeClass::Other,
    }
}

/// The class of a `data:` URI by the type it names, the text after the
/// scheme.
fn classify_data(rest: &str) -> MimeClass {
    let Some((head, _)) = rest.split_once(',') else {
        return MimeClass::Other;
    };
    match head.split(';').next() {
        Some("video/mp4" | "video/webm" | "video/ogg") => MimeClass::Video,
        Some("application/x-shockwave-flash") => MimeClass::Flash,
        Some("image/svg+xml") => MimeClass::Svg,
        _ => MimeClass::Other,
    }
}

/// `posixpath.splitext`: the extension starts at the last `.` of the last
/// component, unless nothing but dots stands before it there.
fn splitext(path: &str) -> (&str, &str) {
    let name = path.rfind('/').map_or(0, |slash| slash + 1);
    match path.rfind('.') {
        Some(dot) if dot > name && path[name..dot].bytes().any(|byte| byte != b'.') => {
            path.split_at(dot)
        }
        _ => (path, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // oracle: `S5b/plan5b2/probes/p07_visit.out`, "MIME arms", and
    // `S5b/t25a/mime_rows.out`.
    #[test]
    fn classify_follows_cpython_3_12() {
        let rows: [(MimeClass, &[&str]); 4] = [
            (
                MimeClass::Video,
                &[
                    "_images/movie.mp4",
                    "_images/UP.MP4",
                    "clip.webm",
                    "_images/k.mp4.gz",
                    "a.mp4.Z",
                    "a.mp4.bz2",
                    "a.mp4.xz",
                    "a.mp4.br",
                    "https://example.org/a.mp4",
                    "data:video/mp4;base64,AAAA",
                    "DATA:video/webm,x",
                    "data:video/ogg,AAAA",
                    "c:x.mp4",
                    "x/y:z.mp4",
                    "a..mp4",
                ],
            ),
            (
                MimeClass::Flash,
                &[
                    "flash.swf",
                    "a.SWF.gz",
                    "data:application/x-shockwave-flash;base64,AAAA",
                ],
            ),
            (
                MimeClass::Svg,
                &[
                    "a.svg",
                    "a.SVGZ",
                    "a.svg.gz",
                    "data:image/svg+xml,x",
                    "a.mp4.svgz",
                ],
            ),
            (
                MimeClass::Other,
                &[
                    "_images/q.mp4.GZ",
                    "v.m4v",
                    "a.ogv",
                    "a.mp4v",
                    "a.mpg4",
                    "https://example.org/a.mp4?x=1",
                    "a.mp4#t=1",
                    "https://example.org/dir.mp4/file",
                    ".mp4",
                    "data:VIDEO/MP4;base64,AAAA",
                    "data:video/mp4",
                    "data:a=b/c,x",
                    "a.png",
                    "",
                    "a.svgz.gz",
                    "a.mp4.tgz",
                    "..mp4",
                    "a:.svg",
                ],
            ),
        ];
        for (class, uris) in rows {
            for uri in uris {
                assert_eq!(classify(uri), class, "{uri}");
            }
        }
    }
}
