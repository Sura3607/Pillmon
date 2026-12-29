#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef AppTag
  #define AppTag "v0.2.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\pillmon.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{8C9E5B31-7A4D-4F2A-9B6E-3D1F8A2C5E01}}
AppName=pillmon
AppVersion={#AppVersion}
AppVerName=pillmon {#AppTag}
AppPublisher=Sura3607
AppPublisherURL=https://github.com/Sura3607/Pillmon
AppSupportURL=https://github.com/Sura3607/Pillmon/issues
AppUpdatesURL=https://github.com/Sura3607/Pillmon/releases
DefaultDirName={autopf}\pillmon
DefaultGroupName=pillmon
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\PillmonSingleInstance
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=yes
SetupIconFile=..\assets\pillmon.ico
UninstallDisplayIcon={app}\pillmon.exe
OutputDir={#OutputDir}
OutputBaseFilename=pillmon-setup-{#AppTag}-x86_64-windows
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\LICENSE

[Tasks]
Name: "startup"; Description: "Khởi động pillmon cùng Windows"; GroupDescription: "Tùy chọn:"
Name: "desktopicon"; Description: "Tạo biểu tượng trên Desktop"; GroupDescription: "Tùy chọn:"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "pillmon.exe"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\pillmon"; Filename: "{app}\pillmon.exe"
Name: "{autodesktop}\pillmon"; Filename: "{app}\pillmon.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "pillmon"; ValueData: """{app}\pillmon.exe"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\pillmon.exe"; Description: "Mở pillmon ngay"; Flags: nowait postinstall skipifsilent
