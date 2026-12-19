//! The installer registers the same extensions the viewer opens.

use lightimage_core::format::KNOWN_EXTENSIONS;

const SCRIPT: &str = include_str!("../../../installer/lightimage.iss");

/// The extensions in the script's `#dim Extensions[n] {"jpg", ...}` line, after checking
/// that `n` is their count.
fn installer_extensions() -> Vec<String> {
    let line = SCRIPT
        .lines()
        .find(|l| l.starts_with("#dim Extensions["))
        .expect("the extension list");
    let (count, list) = line["#dim Extensions[".len()..].split_once("] {").unwrap();
    let extensions: Vec<String> = list
        .strip_suffix('}')
        .unwrap()
        .split(',')
        .map(|e| e.trim().trim_matches('"').to_owned())
        .collect();
    assert_eq!(count.parse::<usize>().unwrap(), extensions.len());
    extensions
}

#[test]
fn installer_lists_exactly_the_known_extensions() {
    let known: Vec<String> = KNOWN_EXTENSIONS.iter().map(|e| (*e).to_owned()).collect();
    assert_eq!(installer_extensions(), known);
}

/// The program's window needs Windows 11 22H2, build 22621.
#[test]
fn installer_refuses_older_windows() {
    let setup = SCRIPT.lines().take_while(|l| *l != "[Files]");
    assert!(setup.into_iter().any(|l| l == "MinVersion=10.0.22621"));
}

#[test]
fn installer_registers_every_extension() {
    let body: Vec<&str> = SCRIPT
        .lines()
        .skip_while(|l| *l != "#sub RegisterExtension")
        .skip(1)
        .take_while(|l| *l != "#endsub")
        .filter(|l| l.starts_with("Root: HKCU;"))
        .collect();
    // Uninstall runs the lines bottom-up: the values go first, then the OpenWithProgids
    // key if empty, then the .ext key if empty.
    assert_eq!(
        body,
        [
            r#"Root: HKCU; Subkey: "Software\Classes\.{#Extensions[I]}"; Flags: uninsdeletekeyifempty"#,
            r#"Root: HKCU; Subkey: "Software\Classes\.{#Extensions[I]}\OpenWithProgids"; ValueType: string; ValueName: "lightimage.Image"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty"#,
            r#"Root: HKCU; Subkey: "Software\Classes\Applications\lightimage.exe\SupportedTypes"; ValueType: string; ValueName: ".{#Extensions[I]}"; ValueData: """#,
        ]
    );
    assert!(
        SCRIPT
            .lines()
            .any(|l| l == "#for {I = 0; I < DimOf(Extensions); I++} RegisterExtension"),
    );
}
