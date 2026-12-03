#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\musicdesk.exe"
#endif
#ifndef RepoRoot
  #define RepoRoot "..\.."
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "MusicDesk-" + AppVersion + "-windows-x64-setup"
#endif

[Setup]
AppId={{7B6E3D2F-5A4C-4F18-9E13-8C7D6B5A4E10}
AppName=MusicDesk
AppVersion={#AppVersion}
AppVerName=MusicDesk {#AppVersion}
AppPublisher=Starway-air
AppPublisherURL=https://github.com/Starway-air/MusicD
AppSupportURL=https://github.com/Starway-air/MusicD/issues
DefaultDirName={autopf}\MusicDesk
DefaultGroupName=MusicDesk
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile={#RepoRoot}\apps\musicdesk\assets\app-icon.ico
UninstallDisplayIcon={app}\musicdesk.exe
CloseApplications=yes
CloseApplicationsFilter=musicdesk.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "musicdesk.exe"; Flags: ignoreversion
Source: "{#RepoRoot}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\MusicDesk"; Filename: "{app}\musicdesk.exe"
Name: "{autodesktop}\MusicDesk"; Filename: "{app}\musicdesk.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\musicdesk.exe"; Description: "{cm:LaunchProgram,MusicDesk}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\musicdesk.exe"; Flags: nowait; Check: IsUpdateRelaunch

[Code]
function IsUpdateRelaunch: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;
