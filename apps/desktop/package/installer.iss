[Setup]
AppId=QaciVietsoft.VietMeet
AppName=VietMeet
AppVersion={#MyVersion}
DefaultDirName={localappdata}\Programs\VietMeet
DefaultGroupName=VietMeet
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
SetupIconFile=icons\vietmeet.ico
UninstallDisplayIcon={app}\vietmeet.ico
OutputDir=..\..\..\dist
OutputBaseFilename=VietMeet-windows-x64

[Files]
Source: "..\..\..\target\x86_64-pc-windows-msvc\release\desktop.exe"; DestDir: "{app}"; DestName: "VietMeet.exe"
Source: "icons\vietmeet.ico"; DestDir: "{app}"

[Icons]
Name: "{group}\VietMeet"; Filename: "{app}\VietMeet.exe"; IconFilename: "{app}\vietmeet.ico"
