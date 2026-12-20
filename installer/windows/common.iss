; Setup settings shared by the AudioBatch, AudioBatchRs, ImageControl, and MS Control Windows installers.
; Each product script defines ProductName and ProductAppId before including this file.
; The package-windows.sh scripts compile each product script with ISCC from Inno Setup 7,
; passing these defines:
;   AppVersion  the product version, such as 2.0.1
;   StageDir    the staging directory that holds the files to install
;   OutputDir   the directory for the setup executable
;   RepoRoot    the repository root, for the shared icon and license
;   Sign        defined when the files and the setup are signed with the "audiobatch" sign tool,
;               which the -s option of ISCC defines

#if Ver < EncodeVer(7, 0, 0)
  #error Inno Setup 7 or newer is required: winget install JRSoftware.InnoSetup.7
#endif
#ifndef ProductName
  #error The product script must define ProductName before including common.iss
#endif
#ifndef ProductAppId
  #error The product script must define ProductAppId, a fixed GUID that identifies its installations
#endif
#ifndef AppVersion
  #error Define AppVersion, such as with ISCC -dAppVersion=1.0.0
#endif
#ifndef StageDir
  #error Define StageDir as the staging directory, such as with ISCC -dStageDir=C:\stage
#endif
#ifndef OutputDir
  #error Define OutputDir as the output directory, such as with ISCC -dOutputDir=C:\dist
#endif
#ifndef RepoRoot
  #error Define RepoRoot as the repository root, such as with ISCC -dRepoRoot=C:\AudioBatch
#endif

; Flags that sign an installed executable or plugin with the sign tool when signing is requested.
#ifdef Sign
  #define SignFlags " signonce"
#else
  #define SignFlags ""
#endif

[Setup]
; The AppId stays the same across versions, so a newer installer upgrades the existing installation in place.
AppId={{{#ProductAppId}}
AppName={#ProductName}
AppPublisher=Esgrove
AppPublisherURL=https://github.com/Esgrove/AudioBatch
AppSupportURL=https://github.com/Esgrove/AudioBatch/issues
AppUpdatesURL=https://github.com/Esgrove/AudioBatch/releases
AppCopyright=Copyright (C) Esgrove
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}
VersionInfoCompany=Esgrove
; A 64-bit setup defaults ArchitecturesAllowed and ArchitecturesInstallIn64BitMode to x64compatible.
SetupArchitecture=x64
MinVersion=10.0
; Installs for all users by default, and the dialog offers an install for the current user only.
; In that mode {autopf} and {autocf} resolve to the per-user Programs and Common folders.
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
WizardStyle=modern dynamic windows11 excludelightbuttons
WizardSmallImageFile={#RepoRoot}\assets\icon_win.png
SetupIconFile={#RepoRoot}\assets\icon_win.ico
LicenseFile={#RepoRoot}\LICENSE
OutputDir={#OutputDir}
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ShowLanguageDialog=no
#ifdef Sign
SignTool=audiobatch
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Code]
const
  // IsProcessorFeaturePresent feature for AVX2, which every build requires.
  PF_AVX2_INSTRUCTIONS_AVAILABLE = 40;

function IsProcessorFeaturePresent(ProcessorFeature: DWORD): BOOL;
  external 'IsProcessorFeaturePresent@kernel32.dll stdcall';

// Warns before installing on a processor without AVX2, where the binaries cannot run.
// Older Windows 10 releases do not know the AVX2 feature and report it missing,
// so the user may still continue, and silent installs continue.
<event('InitializeSetup')>
function CheckProcessorFeatures: Boolean;
begin
  Result := True;
  if not IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE) then
  begin
    Log('Windows reports that the processor does not support AVX2');
    Result := SuppressibleMsgBox(
      '{#ProductName}' + ' requires a processor with AVX2 support, ' +
      'and Windows reports that this processor does not have it.' + #13#10#13#10 +
      'Install anyway?',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDYES) = IDYES;
  end;
end;
