; Inno Setup script for the Open Logic Windows installer.
; Built by CI (build.yml):  ISCC /DAppVersion=0.2.0 /DSourceDir=<folder with open-logic.exe> /DOutputDir=<dist> open-logic.iss
; Installs per user by default (no admin rights needed), so in-app updates can run without UAC;
; the setup offers "install for all users" as well.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{5B0E7C64-2F19-4D83-A6B5-10C1A9D4E7F2}
AppName=Open Logic
AppVersion={#AppVersion}
AppVerName=Open Logic {#AppVersion}
AppPublisher=clawntl
AppPublisherURL=https://github.com/clawntl/open-logic
AppSupportURL=https://github.com/clawntl/open-logic/issues
AppUpdatesURL=https://github.com/clawntl/open-logic/releases
DefaultDirName={autopf}\Open Logic
DefaultGroupName=Open Logic
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=open-logic-{#AppVersion}-windows-x64-setup
UninstallDisplayIcon={app}\open-logic.exe
SetupIconFile=open-logic.ico
UninstallDisplayName=Open Logic
; force: a silent update must not stop to ask about files in use
CloseApplications=force
RestartApplications=no
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\..\LICENSE
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Open Logic

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\open-logic.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Open Logic"; Filename: "{app}\open-logic.exe"
Name: "{autodesktop}\Open Logic"; Filename: "{app}\open-logic.exe"; Tasks: desktopicon

[Code]
// Open Logic starts this installer to update itself and quits straight away. Wait until it is
// really gone (it holds the mutex below while running), so open-logic.exe is not in use when it
// is replaced; a silent install that finds it in use gives up, and nothing starts again.
function InitializeSetup(): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while CheckForMutexes('OpenLogic.Running') and (Waited < 20000) do
  begin
    Sleep(250);
    Waited := Waited + 250;
  end;
  Result := True;
end;

[Run]
; no "skipifsilent": after an in-app update (silent setup) Open Logic starts again by itself
Filename: "{app}\open-logic.exe"; Description: "{cm:LaunchProgram,Open Logic}"; Flags: nowait postinstall
