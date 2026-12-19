; Per-user installer: registers lightimage under "Open with" only. It never writes the
; default value of a .ext key, so the user's default apps are untouched.
#ifndef AppVersion
  #error Pass the version: ISCC /DAppVersion=1.2.3 installer\lightimage.iss
#endif

[Setup]
AppId={{B3F0C9A4-5E1D-4C7A-9B62-1D8E4A7F3C20}
AppName=lightimage
AppVerName=lightimage
AppVersion={#AppVersion}
AppPublisher=lightimage
DefaultDirName={localappdata}\Programs\lightimage
; Windows 11 22H2: on older versions the program can't make its window.
MinVersion=10.0.22621
PrivilegesRequired=lowest
ChangesAssociations=yes
; No folder, Start menu or task pages: Setup opens on "Ready to Install".
DisableDirPage=yes
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\lightimage.exe
OutputDir=..\target
OutputBaseFilename=lightimage-setup
SetupIconFile=..\crates\app\resources\lightimage.ico
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\lightimage.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\lightimage"; Filename: "{app}\lightimage.exe"

[Run]
Filename: "{app}\lightimage.exe"; Description: "Launch lightimage"; Flags: nowait postinstall skipifsilent unchecked

[Registry]
; The ProgID the Open with entries point to.
Root: HKCU; Subkey: "Software\Classes\lightimage.Image"; ValueType: string; ValueData: "Image"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\lightimage.Image\DefaultIcon"; ValueType: string; ValueData: "{app}\lightimage.exe,0"
Root: HKCU; Subkey: "Software\Classes\lightimage.Image\shell\open\command"; ValueType: string; ValueData: """{app}\lightimage.exe"" ""%1"""

; The application registration that lists lightimage in the "Open with" dialog.
Root: HKCU; Subkey: "Software\Classes\Applications\lightimage.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "lightimage"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\lightimage.exe\shell\open\command"; ValueType: string; ValueData: """{app}\lightimage.exe"" ""%1"""

; The extensions must match KNOWN_EXTENSIONS in crates/core/src/format.rs
; (the test crates/core/tests/installer.rs fails if they drift).
#dim Extensions[16] {"jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "tif", "tiff", "ico", "webp", "heic", "heif", "hif", "avif"}

; Each extension gets an OpenWithProgids value and a SupportedTypes value, never a default.
; Uninstall runs these lines bottom-up: the values go first, then the OpenWithProgids key
; if empty, then the .ext key if empty, so keys that existed before and hold anything else
; stay. An empty .ext key that existed before is removed too; it holds nothing.
#sub RegisterExtension
Root: HKCU; Subkey: "Software\Classes\.{#Extensions[I]}"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\.{#Extensions[I]}\OpenWithProgids"; ValueType: string; ValueName: "lightimage.Image"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\Applications\lightimage.exe\SupportedTypes"; ValueType: string; ValueName: ".{#Extensions[I]}"; ValueData: ""
#endsub
#define I
#for {I = 0; I < DimOf(Extensions); I++} RegisterExtension

; The window placement the program saves; removed for a clean uninstall.
Root: HKCU; Subkey: "Software\lightimage"; Flags: uninsdeletekey
