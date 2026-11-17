//! Import screen logic: read an export from disk, parse it with `beebeeb-pass-import`, hold the preview.

use beebeeb_pass_import::{Import, import_1password_csv, import_1pux, import_bitwarden_json, import_chrome_csv};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bitwarden,
    OnePux,
    OnePasswordCsv,
    Chrome,
}

pub const FORMATS: [(Format, &str); 4] = [
    (Format::Bitwarden, "Bitwarden (.json)"),
    (Format::OnePux, "1Password (.1pux)"),
    (Format::OnePasswordCsv, "1Password (.csv)"),
    (Format::Chrome, "Chrome / Edge (.csv)"),
];

/// Parse `data` as `format`. The error is a sentence for the person; nothing from the file is echoed.
pub fn parse(format: Format, data: &[u8]) -> Result<Import, &'static str> {
    use beebeeb_pass_import::ImportError;
    let r = match format {
        Format::Bitwarden => import_bitwarden_json(data),
        Format::OnePux => import_1pux(data),
        Format::OnePasswordCsv => import_1password_csv(data),
        Format::Chrome => import_chrome_csv(data),
    };
    r.map_err(|e| match e {
        ImportError::Encrypted => "That export is encrypted. Export it unencrypted and try again.",
        ImportError::Format(..) => "That file isn't a valid export in the chosen format.",
    })
}

pub fn read_and_parse(format: Format, path: &str) -> Result<Import, &'static str> {
    let data = std::fs::read(path.trim().trim_matches('"')).map_err(|_| "Couldn't read that file.")?;
    parse(format, &data)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BW: &str = r#"{"encrypted":false,"folders":[],"items":[
        {"type":1,"name":"Mail","login":{"username":"a","password":"b","uris":[{"uri":"https://m.example"}]}},
        {"type":2,"name":"Note","notes":"hi"}]}"#;

    #[test]
    fn preview_counts_and_bad_files() {
        let i = parse(Format::Bitwarden, BW.as_bytes()).unwrap();
        assert_eq!((i.preview.login, i.preview.note, i.items.len()), (1, 1, 2));
        assert!(parse(Format::Chrome, b"\xff\xfe nonsense").map(|i| i.items.len()).unwrap_or(0) == 0);
        assert!(parse(Format::Bitwarden, b"nope").is_err());
        assert!(read_and_parse(Format::Bitwarden, "/definitely/not/here.json").is_err());
    }
}
