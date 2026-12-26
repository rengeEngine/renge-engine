@echo off
rem Builds Renge Engine on Windows x64 and puts everything it needs to run in
rem   dist\renge-engine-windows-x64
rem Double-click it, or run: build.bat [nopause]
rem
rem Needs Rust and Visual Studio's C++ build tools. The DLLs come with the
rem build: steam_api64.dll out of the steamworks crate, and phonon.dll (Steam
rem Audio), which the first build downloads and checks. Microsoft's C runtime
rem is linked in, so there is no vcruntime140.dll to find.
setlocal
pushd "%~dp0" || exit /b 1
set "result=1"
set "target=x86_64-pc-windows-msvc"
set "CARGO_TARGET_DIR=%CD%\target"
set "RUSTFLAGS=-C target-feature=+crt-static"
set "from=target\%target%\release"
set "out=dist\renge-engine-windows-x64"

rem (a Rust installed just now isn't on the PATH of windows already open)
where cargo >nul 2>nul || set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul || goto no_rust
where rustup >nul 2>nul || goto build
rustup target add %target% || goto done

:build
echo Building. The first time takes a while.
cargo build --release --locked --target %target% -p renge -p renge-player || goto build_failed
if not exist "%from%\steam_api64.dll" goto no_steam

echo Copying to %out%
if not exist "%out%" mkdir "%out%" || goto copy_failed
for %%f in (renge-engine.exe renge-player.exe steam_api64.dll) do (
    copy /y "%from%\%%f" "%out%\" >nul || goto copy_failed
)
if exist "%from%\phonon.dll" (
    copy /y "%from%\phonon.dll" "%out%\" >nul || goto copy_failed
)
for %%f in (api-dump.json LICENSE crates\renge-steam-audio\STEAM-AUDIO-LICENSE.txt) do (
    copy /y "%%f" "%out%\" >nul || goto copy_failed
)
for %%d in (plugins materials) do (
    xcopy "%%d" "%out%\%%d" /e /i /y /q >nul || goto copy_failed
)

echo.
echo Done: %CD%\%out%\renge-engine.exe
if not exist "%out%\phonon.dll" (
    echo.
    echo WARNING: phonon.dll could not be downloaded. The engine runs without it, but
    echo sounds are only panned left and right. Run build.bat again to retry.
)
set "result=0"
goto done

:no_rust
echo Rust is not installed. Get it from https://rustup.rs and run this again.
goto done

:build_failed
echo.
echo The build failed: the error is above.
echo If it says link.exe or cl.exe was not found, install "Desktop development
echo with C++" from the Build Tools for Visual Studio, and run this again:
echo   https://visualstudio.microsoft.com/visual-cpp-build-tools/
goto done

:no_steam
echo steam_api64.dll is missing from %from%.
echo Run this, then build.bat again:
echo   cargo clean --release --target %target% -p renge-steam
goto done

:copy_failed
echo Could not copy to %out%. Close Renge Engine if it is open, and run this again.

:done
popd
if /i not "%~1"=="nopause" pause
exit /b %result%
