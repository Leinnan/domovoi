use sha2::{Digest, Sha256};

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("system randomness");
    b
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn new_uuid_v7() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// 12-character pairing code from an unambiguous alphabet, like t3code's
/// one-time tokens (rejection sampling keeps the distribution uniform).
pub fn pairing_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    const LEN: usize = 12;
    let limit = 256 - (256 % ALPHABET.len());
    let mut out = String::with_capacity(LEN);
    while out.len() < LEN {
        for b in random_bytes::<32>() {
            if (b as usize) < limit && out.len() < LEN {
                out.push(ALPHABET[b as usize % ALPHABET.len()] as char);
            }
        }
    }
    out
}

/// The start of `text`, at most `max` characters, never ending inside what is
/// shown as one (a flag, an emoji joined of several, a letter with its accents).
pub fn clip(text: &str, max: usize) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    if text.len() <= max {
        return text;
    }
    let mut left = max;
    for (at, cluster) in text.grapheme_indices(true) {
        match left.checked_sub(cluster.chars().count()) {
            Some(rest) => left = rest,
            None => return &text[..at],
        }
    }
    text
}

/// The first place at or after `at` (a character boundary) where a shown
/// character of `text` starts.
pub fn cluster_start(text: &str, mut at: usize) -> usize {
    let mut cursor = unicode_segmentation::GraphemeCursor::new(at, text.len(), true);
    while !cursor.is_boundary(text, 0).unwrap_or(true) {
        at += text[at..].chars().next().map_or(1, char::len_utf8);
        cursor.set_cursor(at);
    }
    at
}

/// The first line of `text` that says something: what a one-line title keeps.
pub fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
}

/// `text` as searches compare it: composed (an `é` typed as two characters is
/// one), lower case, and a final sigma as any other.
pub fn fold(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    // Lower-cased a character at a time: a whole word's last sigma would become `ς`.
    text.nfc()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .nfc()
        .collect()
}

/// `text` composed (NFC): hosts' searches answer its other forms differently.
pub fn composed(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfc().collect()
}

/// Whether two folder paths name the same folder as written: Windows paths
/// in any letter case and with either slash.
pub fn same_folder(a: &str, b: &str) -> bool {
    let windows = |path: &str| {
        let bytes = path.as_bytes();
        path.starts_with(r"\\")
            || (bytes.len() > 2
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/'))
    };
    let plain = |path: &str| {
        path.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    a == b || (windows(a) && windows(b) && plain(a) == plain(b))
}

/// `3 days`, `1 day`.
pub fn days(count: impl Into<i128>) -> String {
    match count.into() {
        1 => "1 day".into(),
        n => format!("{n} days"),
    }
}

/// What a program wrote, as text. Lines that are not UTF-8 are read as Korean
/// (CP949) or simplified Chinese (GB18030) when all of them together read as
/// such; otherwise what is not UTF-8 is replaced.
pub fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let lines = || bytes.split_inclusive(|b| *b == b'\n');
    let foreign: Vec<u8> = lines()
        .filter(|line| std::str::from_utf8(line).is_err())
        .flatten()
        .copied()
        .collect();
    let reads_as = |encoding: &'static encoding_rs::Encoding, script: fn(char) -> bool| {
        let (text, _, broken) = encoding.decode(&foreign);
        let (ours, all) = text
            .chars()
            .filter(|c| !c.is_ascii())
            .fold((0, 0), |(ours, all), c| {
                (ours + usize::from(script(c)), all + 1)
            });
        // Both of their usual bytes are high ones; an accented Latin letter stands alone.
        let high = foreign.iter().filter(|b| **b >= 0xA1).count();
        !broken && ours * 10 >= all * 9 && high * 4 >= all * 6
    };
    let encoding = if reads_as(encoding_rs::EUC_KR, |c| matches!(c, '가'..='힣')) {
        encoding_rs::EUC_KR
    } else if reads_as(
        encoding_rs::GB18030,
        |c| matches!(c, '\u{3000}'..='\u{303F}' | '\u{4E00}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}'),
    ) {
        encoding_rs::GB18030
    } else {
        return String::from_utf8_lossy(bytes).into_owned();
    };
    lines()
        .map(|line| match std::str::from_utf8(line) {
            Ok(text) => text.into(),
            Err(_) => encoding.decode_without_bom_handling(line).0,
        })
        .collect()
}

/// Replaces the user's home directory placeholder used in bundled defaults.
pub fn expand_home(s: &str) -> String {
    match dirs::home_dir() {
        Some(h) => s.replace("/HOME", &h.to_string_lossy()),
        None => s.to_owned(),
    }
}

/// Makes `path` this user's alone: a folder mode 0700 and a file 0600 on
/// Unix; on Windows an ACL of its own granting only this user (a folder's
/// new contents inherit it).
pub fn make_private(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        crate::win::restrict_to_current_user(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Ok(())
    }
}

/// Makes `path` private ([`make_private`]) when it is not already: `true`
/// when something changed, `false` when it was private or is not there.
/// A link is refused, and on Unix so is a path another user owns (root
/// could change it; it is not this server's to change).
pub fn tighten(path: &std::path::Path) -> std::io::Result<bool> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if is_link(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "it is a link",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 == 0 {
            return Ok(false);
        }
        if !owned_by_this_user(&meta) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "another user owns it",
            ));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        if is_private(path) != Some(false) {
            return Ok(false);
        }
    }
    make_private(path).map(|()| true)
}

/// Whether the user this process runs as owns the file `meta` describes.
#[cfg(unix)]
pub fn owned_by_this_user(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    meta.uid() == unsafe { libc::geteuid() }
}

/// `path` without the `\\?\` Windows puts before a canonical path
/// (`\\?\UNC\host\share` becomes `\\host\share`): `cmd.exe`, batch files and
/// some CLIs refuse it, and it takes no `/`. Other paths are as given.
pub fn plain_path(path: &std::path::Path) -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        return match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}").into(),
            None => rest.into(),
        };
    }
    path.to_path_buf()
}

/// Opens `path` for writing, readable by this user only from its creation
/// (mode `0600`, or on Windows an owner-only ACL). `new_only` refuses an
/// existing file; otherwise one is truncated.
pub fn create_private(path: &std::path::Path, new_only: bool) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        crate::win::create_private(path, new_only)
    }
    #[cfg(not(windows))]
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true);
        if new_only {
            options.create_new(true);
        } else {
            options.create(true).truncate(true);
        }
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)
    }
}

/// Writes `value` to `path` through a temp file beside it, both readable by
/// this user only from the start, in `dir`, made private too.
pub fn write_secret(
    dir: &std::path::Path,
    path: &std::path::Path,
    value: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;
    make_private(dir)?;
    let tmp = path.with_extension("tmp");
    create_private(&tmp, false)?.write_all(value)?;
    std::fs::rename(&tmp, path)
}

/// Whether only this user can read `path` (what [`make_private`] leaves).
/// `None` when that can't be told.
pub fn is_private(path: &std::path::Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .ok()
            .map(|m| m.permissions().mode() & 0o077 == 0)
    }
    #[cfg(windows)]
    {
        crate::win::only_current_user_can_access(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

/// Whether `path` is a symlink (or on Windows any reparse point: a junction
/// too), which the no-follow opens refuse.
pub fn is_link(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        crate::win::is_reparse_point(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
    }
}

pub fn home_dir() -> std::path::PathBuf {
    dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"))
}

/// JavaScript's `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Whole seconds from now until an ISO timestamp (0 if past or unparsable).
pub fn seconds_until(iso: &str) -> i64 {
    use time::format_description::well_known::Rfc3339;
    let Ok(at) = time::OffsetDateTime::parse(iso, &Rfc3339) else {
        return 0;
    };
    let ms = (at.unix_timestamp_nanos() / 1_000_000) as i64 - crate::time_fmt::now_millis();
    (ms / 1000).max(0)
}

/// A line of a tool's output with only its line ending removed. A path may
/// end in a space, which `trim` would destroy: `git rev-parse --show-toplevel`
/// in a folder whose name ends in one answers that name.
pub fn without_line_ending(s: &str) -> &str {
    let Some(line) = s.strip_suffix('\n') else {
        return s;
    };
    if cfg!(windows) {
        line.strip_suffix('\r').unwrap_or(line)
    } else {
        line
    }
}

/// Locks a mutex, carrying on after another thread panicked while holding
/// it: the data here is plain state, and one panic must not turn every
/// later request into another.
pub fn locked<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Where the server keeps its secrets, under its data directory.
pub fn server_secrets(userdata: &std::path::Path) -> std::path::PathBuf {
    userdata.join("server-secrets")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_between_shown_characters() {
        let family = "👨‍👩‍👧";
        assert_eq!(clip(&format!("ab{family}"), 4), "ab");
        assert_eq!(clip(&format!("ab{family}"), 7), format!("ab{family}"));
        assert_eq!(clip("🇵🇱🇵🇱", 3), "🇵🇱");
        assert_eq!(clip("abc", 2), "ab");
        assert_eq!(cluster_start("a🇵🇱b", 5), 9);
        assert_eq!(cluster_start("abc", 1), 1);
    }

    #[test]
    fn searches_compare_folded_text() {
        assert_eq!(fold("ΝΊΚΟΣ"), fold("νίκος"));
        assert_eq!(fold("Cafe\u{301}"), fold("CAFÉ"));
        assert!(fold("feature/οδόσ-1").contains(&fold("ΟΔΌΣ")));
        assert_eq!(first_line("\n  Check it \nand more"), "Check it");
        assert_eq!((days(1), days(3)), ("1 day".into(), "3 days".into()));
    }

    #[test]
    fn a_windows_folder_is_the_same_in_any_letter_case() {
        assert!(same_folder(r"C:\Work\App", "c:/work/app/"));
        assert!(same_folder(r"\\Host\Share", r"\\host\share"));
        assert!(!same_folder("/Work/App", "/work/app"));
        assert!(!same_folder(r"C:\Work", r"D:\Work"));
    }

    #[test]
    fn legacy_korean_and_chinese_output_is_read() {
        let mixed = |encoding: &'static encoding_rs::Encoding, text: &str| {
            let mut bytes = "+ já UTF-8\n-".as_bytes().to_vec();
            bytes.extend_from_slice(&encoding.encode(text).0);
            bytes.extend_from_slice(b"\n");
            decode_output(&bytes)
        };
        for text in ["안녕하세요, 세계", "// 한글 주석"] {
            assert_eq!(
                mixed(encoding_rs::EUC_KR, text),
                format!("+ já UTF-8\n-{text}\n")
            );
        }
        assert_eq!(
            mixed(encoding_rs::GB18030, "你好，世界"),
            "+ já UTF-8\n-你好，世界\n"
        );
        assert_eq!(
            decode_output(b"caf\xe9 cr\xe8me"),
            "caf\u{FFFD} cr\u{FFFD}me"
        );
        assert_eq!(decode_output(b"\xc4pfel"), "\u{FFFD}pfel");
    }

    #[cfg(unix)]
    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_path_keeps_the_spaces_trim_would_eat() {
        assert_eq!(without_line_ending("/work/repo \n"), "/work/repo ");
        assert_eq!(
            without_line_ending("/work/repo\r\n"),
            if cfg!(windows) {
                "/work/repo"
            } else {
                "/work/repo\r"
            }
        );
        assert_eq!(without_line_ending("/work/repo\n\n"), "/work/repo\n");
        assert_eq!(without_line_ending("/work/repo"), "/work/repo");
        assert_eq!(without_line_ending(" \t"), " \t");
    }

    #[cfg(unix)]
    #[test]
    fn tighten_closes_what_is_open_and_leaves_the_rest() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("domovoi-tighten-{}", new_uuid()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let file = dir.join("file");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(dir.join("sub"), std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(tighten(&file).unwrap(), "an open file changes");
        assert_eq!(mode(&file), 0o600);
        assert!(!tighten(&file).unwrap(), "a private one does not");
        assert!(tighten(&dir.join("sub")).unwrap());
        assert_eq!(mode(&dir.join("sub")), 0o700);
        assert!(
            !tighten(&dir.join("missing")).unwrap(),
            "a missing path is no error"
        );

        // A link is refused, and what it points at keeps its mode.
        let target = dir.join("target");
        std::fs::write(&target, "x").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&target, dir.join("link")).unwrap();
        assert!(tighten(&dir.join("link")).is_err());
        assert_eq!(mode(&target), 0o644);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
