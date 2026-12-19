; Installateur Windows de ThermoBox (Inno Setup 6), pour l'utilisateur courant : sans droits
; d'administrateur, dans %LOCALAPPDATA%\Programs\ThermoBox. Construit par desktop.yml :
;
;   iscc /DAppVersion=26.12.1-beta.1 /DBinDir=target\release /DOutputDir=deliverables
;        [/DRuntime=chemin\windowsappruntimeinstall-x64.exe] packaging\windows\thermobox.iss
;
; Runtime : l'installateur du Windows App Runtime (WinUI 3), lancé en silence s'il est fourni ;
; sinon Windows propose de l'installer au premier lancement.
;
; Mises à jour depuis l'application (src/update.rs) : la nouvelle version de cet installateur
; est lancée en /SILENT ; elle ferme ThermoBox, remplace les fichiers et le relance ([Run]).

#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif
#ifndef BinDir
  #define BinDir "..\..\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\deliverables"
#endif

[Setup]
AppId={{8C1E5A63-3F3B-4C8E-9B1D-6E4A2C7F1B90}
AppName=ThermoBox
AppVersion={#AppVersion}
AppVerName=ThermoBox {#AppVersion}
AppPublisher=Ibrahim Bensaad
AppPublisherURL=https://github.com/IbraxTheKing/Thermobox-Client
AppSupportURL=https://github.com/IbraxTheKing/Thermobox-Client/issues
AppUpdatesURL=https://github.com/IbraxTheKing/Thermobox-Client/releases
DefaultDirName={localappdata}\Programs\ThermoBox
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=thermobox-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\thermobox.exe
UninstallDisplayName=ThermoBox
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinDir}\thermobox.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\Microsoft.WindowsAppRuntime.Bootstrap.dll"; DestDir: "{app}"; Flags: ignoreversion
#ifdef Runtime
Source: "{#Runtime}"; DestDir: "{tmp}"; DestName: "windowsappruntimeinstall-x64.exe"; Flags: deleteafterinstall
#endif

[Icons]
Name: "{autoprograms}\ThermoBox"; Filename: "{app}\thermobox.exe"; AppUserModelID: "fr.ibrax.thermobox"
Name: "{autodesktop}\ThermoBox"; Filename: "{app}\thermobox.exe"; Tasks: desktopicon

[Run]
#ifdef Runtime
Filename: "{tmp}\windowsappruntimeinstall-x64.exe"; Parameters: "--quiet"; StatusMsg: "Windows App Runtime…"; Flags: runhidden waituntilterminated
#endif
; postinstall sans skipifsilent : lancé aussi après une mise à jour silencieuse
Filename: "{app}\thermobox.exe"; Description: "{cm:LaunchProgram,ThermoBox}"; Flags: nowait postinstall
