@echo off
setlocal
cargo build --release --workspace --bins --locked --target x86_64-pc-windows-msvc || exit /b 1
mkdir build\win || exit /b 1
call apps\desktop\build-wpd.cmd build\win || exit /b 1
rem The worker may finish before the next step can read its exit code.
echo success > "%RUNNER_TEMP%\msvc.ok"
