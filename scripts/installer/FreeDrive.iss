; FreeDrive Windows x64 installer definition for Inno Setup 6.
; Product version, staged bundle directory and output paths are supplied by scripts/package.ps1.

#ifndef AppVersion
  #error AppVersion must be supplied via /DAppVersion=...
#endif
#ifndef AppVersionQuad
  #error AppVersionQuad must be supplied via /DAppVersionQuad=...
#endif
#ifndef SourceDir
  #error SourceDir must be supplied via /DSourceDir=...
#endif
#ifndef RepoRoot
  #error RepoRoot must be supplied via /DRepoRoot=...
#endif
#ifndef OutputDir
  #error OutputDir must be supplied via /DOutputDir=...
#endif
#ifndef OutputBaseFilename
  #error OutputBaseFilename must be supplied via /DOutputBaseFilename=...
#endif

[Setup]
AppId=org.freedrive.desktop
AppName=FreeDrive
AppVersion={#AppVersion}
AppVerName=FreeDrive {#AppVersion}
AppPublisher=FreeDrive Contributors
AppPublisherURL=https://github.com/OUBIGFA/FreeDrive
AppSupportURL=https://github.com/OUBIGFA/FreeDrive/issues
DefaultDirName={autopf}\FreeDrive
DefaultGroupName=FreeDrive
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile={#RepoRoot}\assets\brand\app.ico
UninstallDisplayIcon={app}\FreeDrive.exe
UninstallDisplayName=FreeDrive
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=no
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
; Follow the active Windows UI display language directly and ignore any prior install language.
LanguageDetectionMethod=uilanguage
ShowLanguageDialog=no
UsePreviousLanguage=no
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
VersionInfoVersion={#AppVersionQuad}
VersionInfoProductName=FreeDrive
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription=FreeDrive Setup
VersionInfoCompany=FreeDrive Contributors
VersionInfoOriginalFileName={#OutputBaseFilename}.exe

[Languages]
; English comes first so non-Chinese Windows UI languages fall back to English.
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "{#RepoRoot}\assets\installer\languages\ChineseSimplified.isl"
Name: "chinesetraditional"; MessagesFile: "{#RepoRoot}\assets\installer\languages\ChineseTraditional.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\FreeDrive"; Filename: "{app}\FreeDrive.exe"; AppUserModelID: "org.freedrive.desktop"
Name: "{autodesktop}\FreeDrive"; Filename: "{app}\FreeDrive.exe"; Tasks: desktopicon; AppUserModelID: "org.freedrive.desktop"

[Run]
Filename: "{app}\FreeDrive.exe"; Description: "{cm:LaunchProgram,FreeDrive}"; Flags: nowait postinstall skipifsilent

[Code]
procedure InitializeWizard;
begin
  // Log the selected language and Windows UI language ID so automated checks can verify resolution.
  Log('FreeDrive installer language: ' + ActiveLanguage + '; Windows UI: ' + IntToStr(GetUILanguage));
end;
