@echo off
setlocal
if "%~1"=="" exit /b 2
if /i "%VSCMD_ARG_TGT_ARCH%"=="x64" goto build
for /f "usebackq tokens=*" %%v in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSROOT=%%v"
if not defined VSROOT exit /b 1
call "%VSROOT%\Common7\Tools\VsDevCmd.bat" -arch=x64 -host_arch=x64 || exit /b 1
:build
cl /nologo /std:c++20 /EHsc /MT /O2 /Fo"%TEMP%\hanni-wpd.obj" /Fe"%~f1\hanni-mtp.exe" "%~dp0src\kindle_windows.cpp" /link portabledeviceguids.lib ole32.lib cfgmgr32.lib normaliz.lib bcrypt.lib uuid.lib
exit /b %errorlevel%
