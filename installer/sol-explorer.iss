; Instalator Sol Explorer (Inno Setup 6).
; Budowanie:  iscc /DAppVersion=0.2.0 installer\sol-explorer.iss
; Wynik:      installer\Output\SolExplorer-<wersja>-setup.exe
;
; Instaluje dla bieżącego użytkownika (bez uprawnień administratora) do
; %LOCALAPPDATA%\Programs\Sol Explorer. Ten sam plik służy do aktualizacji:
; program uruchamia go z /SILENT, a po cichej instalacji startuje sam.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Repo
  #define Repo "Pietereq/sol-explorer"
#endif
#ifndef ExePath
  #define ExePath "..\target\release\eksplorator.exe"
#endif

[Setup]
AppId={{B6E1D3C2-7A4F-4E58-9C1B-5F2D8A6E4B37}
AppName=Sol Explorer
AppVersion={#AppVersion}
AppVerName=Sol Explorer {#AppVersion}
AppPublisher=Pietereq
AppPublisherURL=https://github.com/{#Repo}
AppSupportURL=https://github.com/{#Repo}/issues
AppUpdatesURL=https://github.com/{#Repo}/releases
DefaultDirName={localappdata}\Programs\Sol Explorer
DefaultGroupName=Sol Explorer
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=Output
OutputBaseFilename=SolExplorer-{#AppVersion}-setup
SetupIconFile=..\crates\ek-app\assets\app\eksplorator.ico
UninstallDisplayIcon={app}\eksplorator.exe
UninstallDisplayName=Sol Explorer
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=force
RestartApplications=no
LicenseFile=..\LICENSE

[Languages]
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Sol Explorer"; Filename: "{app}\eksplorator.exe"
Name: "{autodesktop}\Sol Explorer"; Filename: "{app}\eksplorator.exe"; Tasks: desktopicon

[Run]
; Zwykła instalacja: pole „Uruchom Sol Explorer” na końcu.
Filename: "{app}\eksplorator.exe"; Description: "{cm:LaunchProgram,Sol Explorer}"; Flags: nowait postinstall skipifsilent
; Aktualizacja z programu (/SILENT): uruchom nową wersję od razu.
Filename: "{app}\eksplorator.exe"; Flags: nowait skipifnotsilent

[UninstallRun]
; Działający w tle program (Win+E) trzyma plik programu.
Filename: "{sys}\taskkill.exe"; Parameters: "/im eksplorator.exe /f"; Flags: runhidden; RunOnceId: "StopApp"
; Oddaje foldery i Win+E Windowsowi, usuwa autostart.
Filename: "{app}\eksplorator.exe"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated; RunOnceId: "Cleanup"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
// Przed instalacją/aktualizacją: zamknij program, także ten działający w tle.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/im eksplorator.exe /f', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(400);
  Result := '';
end;
