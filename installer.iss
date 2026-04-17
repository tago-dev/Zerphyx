; Inno Setup script for Zerphyx
; Compile with: ISCC.exe installer.iss
; Requires Inno Setup 6.2+ (https://jrsoftware.org/isdl.php)
; Prerequisite: run `pyinstaller zerphyx.spec --noconfirm` first so dist\Zerphyx\ exists.

#define MyAppName "Zerphyx"
#define MyAppVersion "1.0.0"
#define MyAppPublisher "Zerphyx"
#define MyAppURL "https://github.com/zerphyx/Zerphyx-1"
#define MyAppExeName "Zerphyx.exe"
#define MyAppId "{{A5F4A1E2-7C3B-4F9B-9D1E-0E5B8C7A9D41}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
OutputDir=dist\installer
OutputBaseFilename=Zerphyx-Setup-{#MyAppVersion}
SetupIconFile=assets\imagens\logo_zerphyx.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/ultra
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=
WizardImageAlphaFormat=defined

[Languages]
Name: "brazilian"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "dist\Zerphyx\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runascurrentuser

[UninstallDelete]
; Remove user data on uninstall (sessions, logs). Comment out to preserve them.
Type: filesandordirs; Name: "{userappdata}\Zerphyx"

[Code]
function InitializeSetup(): Boolean;
begin
  Result := True;
  if not IsAdminInstallMode then
  begin
    MsgBox('O instalador do Zerphyx precisa ser executado como administrador.', mbError, MB_OK);
    Result := False;
  end;
end;
